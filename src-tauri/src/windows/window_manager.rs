//! Native Window Manager — Fase 07 (itens 8, 17–21).
//!
//! Orquestrador Rust: é o proprietário das operações nativas (Win32/DWM/
//! DPI). O Python não consulta o Windows; o frontend consome apenas os
//! comandos IPC tipados e os eventos `windows://*`.
//!
//! Integração com o Resource Management Engine (item 19): o manager é um
//! consumidor de recursos — o intervalo de reconciliação segue o perfil
//! operacional efetivo (Minimal 5s, Low 3s, Balanced 2s, High 1s,
//! Extreme 500ms) e, em estado crítico, as descobertas opcionais são
//! suspensas, preservando a validação essencial da janela selecionada.

use super::monitor_manager::{MonitorManager, MonitorProvider};
use super::window_discovery::{discover_windows, WindowProvider};
use super::window_errors::{WindowError, WindowResult};
use super::window_events::{event_name, EventCoalescer};
use super::window_geometry::dpi_scale_factor;
use super::window_registry::WindowRegistry;
use super::window_tracker::{drain_hook_events, HookEvent, NativeHook, NativeWindowEvent, NoopHook, WindowTracker};
use super::window_types::{
    format_rfc3339, MonitorInfo, SelectedWindowInfo, StateTransition, WindowDiagnostics,
    WindowEventKind, WindowEventPayload, WindowFilter, WindowGeometryResponse, WindowInfo,
    WindowListResponse, WindowManagerStatus, WindowSelection, WindowTrackingState, WINDOW_CONTRACT_VERSION,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter};

/// Intervalos iniciais de reconciliação por perfil (item 19, em ms).
pub fn reconciliation_interval_for_profile(profile: &str) -> u64 {
    match profile {
        "Minimal" => 5_000,
        "Low" => 3_000,
        "Balanced" => 2_000,
        "High" => 1_000,
        "Extreme" => 500,
        _ => 2_000,
    }
}

/// Limite de janelas devolvidas por listagem (item 25: até 100 medidas).
pub const MAX_LISTED_WINDOWS: usize = 500;

/// Erros recentes retidos no diagnóstico.
pub const MAX_RECENT_ERRORS: usize = 20;

fn now_iso() -> String {
    format_rfc3339(SystemTime::now())
}

fn own_exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

pub struct WindowManager {
    provider: Arc<dyn WindowProvider>,
    monitors: Mutex<MonitorManager>,
    registry: Mutex<WindowRegistry>,
    tracker: Mutex<WindowTracker>,
    hook: Mutex<Box<dyn NativeHook>>,
    hook_rx: Mutex<Option<std::sync::mpsc::Receiver<NativeWindowEvent>>>,
    revision: AtomicU64,
    reconciliation_interval_ms: AtomicU64,
    optional_discovery_suspended: AtomicBool,
    resource_profile: Mutex<String>,
    app: Mutex<Option<AppHandle>>,
    coalescer: Mutex<EventCoalescer>,
    last_refresh: Mutex<Option<Instant>>,
    last_reconcile: Mutex<Option<Instant>>,
    last_known_selected: Mutex<Option<WindowInfo>>,
    recent_errors: Mutex<VecDeque<String>>,
    stopping: AtomicBool,
    background_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl WindowManager {
    /// Construtor de produção: provedores Win32 no Windows, indisponíveis
    /// fora dele (o frontend mostra "operações nativas indisponíveis").
    pub fn new() -> Self {
        #[cfg(target_os = "windows")]
        {
            use super::monitor_manager::Win32MonitorProvider;
            use super::window_discovery::Win32WindowProvider;
            use super::window_tracker::Win32EventHook;
            Self::with_providers(
                Arc::new(Win32WindowProvider::new()),
                Box::new(Win32MonitorProvider),
                Box::new(Win32EventHook::new()),
            )
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self::with_providers(
                Arc::new(UnsupportedWindowProvider),
                Box::new(UnsupportedMonitorProvider),
                Box::new(NoopHook),
            )
        }
    }

    pub fn with_providers(
        provider: Arc<dyn WindowProvider>,
        monitor_provider: Box<dyn MonitorProvider>,
        hook: Box<dyn NativeHook>,
    ) -> Self {
        Self {
            provider,
            monitors: Mutex::new(MonitorManager::new(monitor_provider)),
            registry: Mutex::new(WindowRegistry::new()),
            tracker: Mutex::new(WindowTracker::new()),
            hook: Mutex::new(hook),
            hook_rx: Mutex::new(None),
            revision: AtomicU64::new(0),
            reconciliation_interval_ms: AtomicU64::new(reconciliation_interval_for_profile("Balanced")),
            optional_discovery_suspended: AtomicBool::new(false),
            resource_profile: Mutex::new("Balanced".to_string()),
            app: Mutex::new(None),
            coalescer: Mutex::new(EventCoalescer::new()),
            last_refresh: Mutex::new(None),
            last_reconcile: Mutex::new(None),
            last_known_selected: Mutex::new(None),
            recent_errors: Mutex::new(VecDeque::new()),
            stopping: AtomicBool::new(false),
            background_thread: Mutex::new(None),
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(app);
        }
    }

    fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    fn record_error(&self, message: String) {
        if let Ok(mut errors) = self.recent_errors.lock() {
            errors.push_back(message);
            while errors.len() > MAX_RECENT_ERRORS {
                errors.pop_front();
            }
        }
    }

    fn emit(&self, payload: WindowEventPayload) {
        let to_emit = {
            let mut coalescer = match self.coalescer.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            coalescer.push(payload)
        };
        if let Some(payload) = to_emit {
            self.emit_now(payload);
        }
    }

    fn emit_now(&self, payload: WindowEventPayload) {
        let app = match self.app.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        if let Some(app) = app {
            let _ = app.emit(event_name(payload.event), payload);
        }
    }

    fn emit_flushed(&self) {
        let flushed = match self.coalescer.lock() {
            Ok(mut c) => c.flush(),
            Err(_) => return,
        };
        for payload in flushed {
            self.emit_now(payload);
        }
    }

    /// Aplica o perfil operacional efetivo e a pressão de recursos (item 19).
    pub fn apply_operational_profile(&self, profile: &str, critical: bool) {
        self.reconciliation_interval_ms
            .store(reconciliation_interval_for_profile(profile), Ordering::SeqCst);
        self.optional_discovery_suspended.store(critical, Ordering::SeqCst);
        if let Ok(mut p) = self.resource_profile.lock() {
            *p = profile.to_string();
        }
    }

    fn own_pid(&self) -> u32 {
        std::process::id()
    }

    fn refresh_monitors(&self) -> WindowResult<bool> {
        let mut monitors = self.monitors.lock().map_err(|_| {
            WindowError::api_failed("MonitorManager", "estado de monitores indisponível")
        })?;
        monitors.refresh()
    }

    /// Descoberta + atualização atômica do inventário.
    fn discover_and_update(&self, filter: &WindowFilter) -> WindowResult<(Vec<WindowInfo>, bool)> {
        let monitors_changed = self.refresh_monitors().unwrap_or(false);
        let monitors: Vec<MonitorInfo> = self
            .monitors
            .lock()
            .map(|m| m.monitors().to_vec())
            .unwrap_or_default();
        let discovered = discover_windows(
            self.provider.as_ref(),
            filter,
            &monitors,
            self.own_pid(),
            &own_exe_name(),
        )?;
        let mut registry = self.registry.lock().map_err(|_| {
            WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
        })?;
        let diff = registry.replace_all(discovered);
        let changed = diff.changed || monitors_changed;
        if changed {
            self.bump_revision();
        }
        *self.last_refresh.lock().map_err(|_| {
            WindowError::api_failed("WindowManager", "estado de reconciliação indisponível")
        })? = Some(Instant::now());
        Ok((registry.snapshot(), changed))
    }

    // -- Comandos IPC (item 20) -------------------------------------------------

    pub fn list_windows(&self, filter: WindowFilter) -> WindowResult<WindowListResponse> {
        let (windows, changed) = self.discover_and_update(&filter)?;
        let total = windows.len() as u32;
        let truncated = windows.len() > MAX_LISTED_WINDOWS;
        let windows: Vec<WindowInfo> = windows.into_iter().take(MAX_LISTED_WINDOWS).collect();
        if changed {
            let revision = self.revision();
            self.emit(WindowEventPayload {
                event: WindowEventKind::InventoryChanged,
                revision,
                window_id: None,
                state: None,
                window: None,
                windows: Some(windows.clone()),
                monitors: None,
                at: now_iso(),
            });
        }
        Ok(WindowListResponse {
            contract_version: WINDOW_CONTRACT_VERSION.to_string(),
            revision: self.revision(),
            timestamp: now_iso(),
            windows,
            total,
            truncated,
        })
    }

    pub fn refresh(
        &self,
        profile: Option<String>,
        suspend_optional_discovery: Option<bool>,
    ) -> WindowResult<WindowListResponse> {
        if let Some(profile) = profile.as_deref() {
            let critical = suspend_optional_discovery.unwrap_or(false);
            self.apply_operational_profile(profile, critical);
        } else if let Some(suspend) = suspend_optional_discovery {
            self.optional_discovery_suspended.store(suspend, Ordering::SeqCst);
        }
        self.list_windows(WindowFilter::default())
    }

    pub fn select(&self, window_id: &str) -> WindowResult<WindowSelection> {
        if window_id.trim().is_empty() {
            return Err(WindowError::invalid_argument("window_id não pode ser vazio."));
        }
        let info = {
            let registry = self.registry.lock().map_err(|_| {
                WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
            })?;
            registry.get(window_id).cloned().ok_or_else(|| WindowError::not_found(window_id))?
        };
        // Revalidação de identidade contra o estado nativo atual (item 12).
        let fresh = self
            .provider
            .read_window(info.hwnd)?
            .ok_or_else(|| WindowError::invalid_hwnd(info.hwnd))?;
        let current_identity = super::window_types::WindowIdentity {
            hwnd: fresh.hwnd,
            pid: fresh.pid,
            process_start_time: fresh.process_start_time,
            generation: info.identity.generation,
        };
        super::window_validator::validate_identity(&info.identity, &current_identity)?;
        let now = SystemTime::now();
        {
            let mut tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            // Nova seleção substitui a anterior (o frontend confirma a troca).
            if tracker.selected().is_some() {
                let _ = tracker.deselect(now);
            }
            tracker.select(info.identity.clone(), now)?;
        }
        {
            let mut tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            tracker.confirm_validated(now)?;
        }
        self.bump_revision();
        if let Ok(mut last) = self.last_known_selected.lock() {
            *last = Some(info.clone());
        }
        self.ensure_hook_started();
        let revision = self.revision();
        let selection = WindowSelection {
            window_id: info.window_id.clone(),
            state: WindowTrackingState::Tracking,
            validated_at: now_iso(),
            revision,
        };
        self.emit(WindowEventPayload {
            event: WindowEventKind::SelectionChanged,
            revision,
            window_id: Some(info.window_id.clone()),
            state: Some(WindowTrackingState::Tracking),
            window: Some(info),
            windows: None,
            monitors: None,
            at: now_iso(),
        });
        Ok(selection)
    }

    pub fn deselect(&self) -> WindowResult<()> {
        let had_selection = {
            let mut tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            if tracker.selected().is_none() {
                false
            } else {
                let _ = tracker.deselect(SystemTime::now());
                true
            }
        };
        if had_selection {
            self.bump_revision();
            if let Ok(mut last) = self.last_known_selected.lock() {
                *last = None;
            }
            self.emit(WindowEventPayload {
                event: WindowEventKind::SelectionChanged,
                revision: self.revision(),
                window_id: None,
                state: Some(WindowTrackingState::Unselected),
                window: None,
                windows: None,
                monitors: None,
                at: now_iso(),
            });
        }
        self.stop_hook_if_idle();
        Ok(())
    }

    pub fn get_selected(&self) -> WindowResult<Option<SelectedWindowInfo>> {
        let (identity, state) = {
            let tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            match tracker.selected() {
                Some(id) => {
                    let st = tracker.state();
                    if matches!(st, WindowTrackingState::Lost | WindowTrackingState::Unselected) {
                        return Ok(None);
                    }
                    (id.clone(), st)
                }
                None => return Ok(None),
            }
        };
        let window_id = identity.window_id();
        let current = {
            let registry = self.registry.lock().map_err(|_| {
                WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
            })?;
            registry.get(&window_id).cloned()
        };
        match current {
            Some(window) => Ok(Some(SelectedWindowInfo {
                selection: WindowSelection {
                    window_id: window.window_id.clone(),
                    state,
                    validated_at: window.last_updated.clone(),
                    revision: self.revision(),
                },
                window,
                state,
            })),
            None => {
                // Janela fora do inventário: revalida no nativo; se sumiu, LOST.
                match self.provider.read_window(identity.hwnd)? {
                    Some(_) => {
                        let last = self.last_known_selected.lock().ok().and_then(|g| g.clone());
                        Ok(last.map(|window| SelectedWindowInfo {
                            selection: WindowSelection {
                                window_id: window.window_id.clone(),
                                state,
                                validated_at: window.last_updated.clone(),
                                revision: self.revision(),
                            },
                            window,
                            state,
                        }))
                    }
                    None => {
                        self.mark_selected_lost("Janela encerrada ou fora do inventário.");
                        Ok(None)
                    }
                }
            }
        }
    }

    pub fn get_geometry(&self, window_id: &str) -> WindowResult<WindowGeometryResponse> {
        if window_id.trim().is_empty() {
            return Err(WindowError::invalid_argument("window_id não pode ser vazio."));
        }
        let registry = self.registry.lock().map_err(|_| {
            WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
        })?;
        let info = registry.get(window_id).cloned().ok_or_else(|| WindowError::not_found(window_id))?;
        Ok(WindowGeometryResponse {
            window_id: info.window_id,
            window_bounds: info.window_bounds,
            client_bounds: info.client_bounds,
            monitor_id: info.monitor_id,
            dpi: info.dpi,
            scale_factor: info.scale_factor,
        })
    }

    pub fn get_monitors(&self) -> WindowResult<Vec<MonitorInfo>> {
        self.refresh_monitors()?;
        Ok(self.monitors.lock().map(|m| m.monitors().to_vec()).unwrap_or_default())
    }

    pub fn status(&self) -> WindowManagerStatus {
        let (tracked_window_id, state) = {
            let tracker = self.tracker.lock().ok();
            match tracker {
                Some(t) => (
                    t.selected().map(|i| i.window_id()),
                    // Debug do enum é CamelCase ("Tracking"); o contrato
                    // usa SCREAMING_SNAKE_CASE ("TRACKING").
                    format!("{:?}", t.state()).to_uppercase(),
                ),
                None => (None, "ERROR".to_string()),
            }
        };
        let inventory_count = self.registry.lock().map(|r| r.len() as u32).unwrap_or(0);
        let monitors_count = self.monitors.lock().map(|m| m.monitors().len() as u32).unwrap_or(0);
        let last_error = self.recent_errors.lock().ok().and_then(|e| e.back().cloned());
        WindowManagerStatus {
            contract_version: WINDOW_CONTRACT_VERSION.to_string(),
            state,
            revision: self.revision(),
            tracked_window_id,
            inventory_count,
            monitors_count,
            reconciliation_interval_ms: self.reconciliation_interval_ms.load(Ordering::SeqCst),
            optional_discovery_suspended: self.optional_discovery_suspended.load(Ordering::SeqCst),
            hook_active: self.hook.lock().map(|h| h.is_active()).unwrap_or(false),
            provider: self.provider.provider_name().to_string(),
            last_error,
        }
    }

    pub fn diagnostics(&self) -> WindowDiagnostics {
        let history: Vec<StateTransition> = self
            .tracker
            .lock()
            .map(|t| t.history().iter().cloned().collect())
            .unwrap_or_default();
        let recent_errors: Vec<String> = self
            .recent_errors
            .lock()
            .map(|e| e.iter().cloned().collect())
            .unwrap_or_default();
        let profile = self.resource_profile.lock().map(|p| p.clone()).unwrap_or_default();
        WindowDiagnostics {
            contract_version: WINDOW_CONTRACT_VERSION.to_string(),
            status: self.status(),
            event_history: history,
            recent_errors,
            resource_profile: profile,
        }
    }

    // -- Acompanhamento ---------------------------------------------------------

    fn ensure_hook_started(&self) {
        let already = self.hook.lock().map(|h| h.is_active()).unwrap_or(false);
        if already {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel::<NativeWindowEvent>();
        let started = {
            let mut hook = match self.hook.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            hook.start(tx)
        };
        match started {
            Ok(()) => {
                if let Ok(mut slot) = self.hook_rx.lock() {
                    *slot = Some(rx);
                }
            }
            Err(err) => self.record_error(err.to_string()),
        }
    }

    fn stop_hook_if_idle(&self) {
        let tracking = self
            .tracker
            .lock()
            .map(|t| t.selected().is_some() && t.state() == WindowTrackingState::Tracking)
            .unwrap_or(false);
        if tracking {
            return;
        }
        if let Ok(mut hook) = self.hook.lock() {
            hook.stop();
        }
        if let Ok(mut slot) = self.hook_rx.lock() {
            *slot = None;
        }
    }

    /// Aplica um evento nativo do hook (também usado diretamente nos testes).
    pub fn apply_hook_event(&self, event: NativeWindowEvent) {
        let transition = {
            let mut tracker = match self.tracker.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match tracker.apply_native_event(event, SystemTime::now()) {
                Ok(t) => t,
                Err(err) => {
                    self.record_error(err.to_string());
                    return;
                }
            }
        };
        if let Some(transition) = transition {
            self.bump_revision();
            let revision = self.revision();
            let state = transition.to;
            let window_id = transition.window_id.clone();
            if state == WindowTrackingState::Lost {
                self.emit(WindowEventPayload {
                    event: WindowEventKind::TargetLost,
                    revision,
                    window_id: window_id.clone(),
                    state: Some(state),
                    window: None,
                    windows: None,
                    monitors: None,
                    at: now_iso(),
                });
                self.stop_hook_if_idle();
            }
            self.emit(WindowEventPayload {
                event: WindowEventKind::StateChanged,
                revision,
                window_id,
                state: Some(state),
                window: None,
                windows: None,
                monitors: None,
                at: now_iso(),
            });
        }
    }

    fn mark_selected_lost(&self, reason: &str) {
        let transition = {
            let mut tracker = match self.tracker.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if tracker.selected().is_none() {
                return;
            }
            match tracker.mark_lost(reason, SystemTime::now()) {
                Ok(t) => t,
                Err(_) => return,
            }
        };
        self.bump_revision();
        let revision = self.revision();
        self.emit(WindowEventPayload {
            event: WindowEventKind::TargetLost,
            revision,
            window_id: transition.window_id.clone(),
            state: Some(WindowTrackingState::Lost),
            window: None,
            windows: None,
            monitors: None,
            at: now_iso(),
        });
        self.emit(WindowEventPayload {
            event: WindowEventKind::StateChanged,
            revision,
            window_id: transition.window_id,
            state: Some(WindowTrackingState::Lost),
            window: None,
            windows: None,
            monitors: None,
            at: now_iso(),
        });
        self.stop_hook_if_idle();
    }

    /// Ciclo de reconciliação (item 17): drena eventos do hook, revalida a
    /// seleção e atualiza o inventário quando o intervalo expirou. Com
    /// descobertas opcionais suspensas (estado crítico), só a validação
    /// essencial da janela selecionada é preservada.
    pub fn tick(&self) {
        // 1. Eventos nativos pendentes.
        let pending: Vec<NativeWindowEvent> = {
            let guard = match self.hook_rx.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match guard.as_ref() {
                Some(rx) => drain_hook_events(rx),
                None => Vec::new(),
            }
        };
        for event in pending {
            self.apply_hook_event(event);
        }
        self.emit_flushed();
        // 2. Reconciliação periódica.
        let interval = self.reconciliation_interval_ms.load(Ordering::SeqCst);
        let due = {
            let mut last = match self.last_reconcile.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let due = match *last {
                Some(t) => t.elapsed() >= Duration::from_millis(interval),
                None => true,
            };
            if due {
                *last = Some(Instant::now());
            }
            due
        };
        if !due {
            return;
        }
        self.reconcile_selected();
        if !self.optional_discovery_suspended.load(Ordering::SeqCst) {
            if let Err(err) = self.discover_and_update(&WindowFilter::default()) {
                self.record_error(err.to_string());
            }
        }
    }

    /// Revalida a janela selecionada contra o estado nativo atual.
    fn reconcile_selected(&self) {
        let identity = {
            let tracker = match self.tracker.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match tracker.selected() {
                Some(id) => id.clone(),
                None => return,
            }
        };
        match self.provider.read_window(identity.hwnd) {
            Ok(Some(fresh)) => {
                let current = super::window_types::WindowIdentity {
                    hwnd: fresh.hwnd,
                    pid: fresh.pid,
                    process_start_time: fresh.process_start_time,
                    generation: identity.generation,
                };
                if super::window_validator::validate_identity(&identity, &current).is_err() {
                    self.mark_selected_lost(
                        "Identidade da janela não pôde ser validada (HWND reutilizado ou processo reiniciado).",
                    );
                }
                // A geometria é atualizada pela descoberta do tick
                // (`discover_and_update`), logo após esta revalidação.
            }
            Ok(None) => {
                self.mark_selected_lost("Janela encerrada.");
            }
            Err(err) => {
                self.record_error(err.to_string());
            }
        }
    }

    // -- Ciclo de vida ------------------------------------------------------------

    /// Inicia a thread de reconciliação (250 ms por ciclo).
    pub fn start_background_tasks(self: &Arc<Self>) {
        if self.background_started() {
            return;
        }
        let this = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("nexa-window-manager".to_string())
            .spawn(move || {
                while !this.stopping.load(Ordering::SeqCst) {
                    this.tick();
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
        match handle {
            Ok(h) => {
                if let Ok(mut slot) = self.background_thread.lock() {
                    *slot = Some(h);
                }
            }
            Err(err) => self.record_error(format!("Falha ao iniciar thread do Window Manager: {err}")),
        }
    }

    fn background_started(&self) -> bool {
        self.background_thread.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Encerra hooks e tarefas (item 26: liberação no encerramento do Nexa).
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Ok(mut hook) = self.hook.lock() {
            hook.stop();
        }
        if let Ok(mut slot) = self.hook_rx.lock() {
            *slot = None;
        }
        if let Some(handle) = self.background_thread.lock().ok().and_then(|mut g| g.take()) {
            let _ = handle.join();
        }
    }
}

/// Escala DPI a partir do DPI bruto (reexportado para os testes).
pub fn scale_for_dpi(dpi: u32) -> f64 {
    dpi_scale_factor(dpi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::monitor_manager::MockMonitorProvider;
    use crate::windows::window_discovery::{MockWindowProvider, RawWindow};

    fn manager_with(windows: Vec<RawWindow>) -> Arc<WindowManager> {
        Arc::new(WindowManager::with_providers(
            Arc::new(MockWindowProvider::new(windows)),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ))
    }

    fn bounds_of(w: &WindowInfo) -> (i32, i32, u32, u32) {
        (w.window_bounds.x, w.window_bounds.y, w.window_bounds.width, w.window_bounds.height)
    }

    #[test]
    fn list_returns_inventory_with_monitors() {
        let mgr = manager_with(vec![
            RawWindow::test_window(100, 111, "BlueStacks App Player"),
            RawWindow::test_window(200, 222, "Visual Studio Code"),
        ]);
        let list = mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(list.total, 2);
        assert_eq!(list.contract_version, "0.7.0");
        // Monitor associado pelo centro da janela (100..900 x 100..700 → DISPLAY1).
        assert_eq!(list.windows[0].monitor_id.as_deref(), Some("DISPLAY1"));
    }

    #[test]
    fn select_validates_identity_and_tracks() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "BlueStacks App Player")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr
            .registry
            .lock()
            .unwrap()
            .snapshot()
            .into_iter()
            .next()
            .unwrap()
            .window_id;
        let sel = mgr.select(&id).expect("select");
        assert_eq!(sel.state, WindowTrackingState::Tracking);
        let current = mgr.get_selected().expect("get_selected").expect("selecionada");
        assert_eq!(current.window.title, "BlueStacks App Player");
        assert_eq!(current.state, WindowTrackingState::Tracking);
    }

    #[test]
    fn select_unknown_window_is_rejected() {
        let mgr = manager_with(vec![]);
        assert!(mgr.select("w-999-1-0").is_err());
    }

    #[test]
    fn empty_window_id_is_rejected() {
        let mgr = manager_with(vec![]);
        assert!(mgr.select("   ").is_err());
        assert!(mgr.get_geometry("").is_err());
    }

    #[test]
    fn reused_hwnd_invalidates_selection() {
        // O mesmo HWND passa a pertencer a outro processo (reutilização).
        let provider = std::sync::Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(
            100, 111, "App",
        )]));
        let mgr = std::sync::Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id;
        mgr.select(&id).expect("select");
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
        // Outro processo reutiliza o HWND 100.
        let mut other = RawWindow::test_window(100, 999, "Outro App");
        other.process_start_time = 9_999_999;
        provider.set_windows(vec![other]);
        // A reconciliação do tick revalida e invalida a seleção.
        mgr.tick();
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Lost);
        // A seleção não volta a TRACKING: se houver última informação
        // conhecida, ela vem com estado LOST — nunca como válida.
        if let Some(sel) = mgr.get_selected().expect("get_selected") {
            assert_eq!(sel.state, WindowTrackingState::Lost);
        }
    }

    #[test]
    fn minimize_then_restore_flow() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id;
        mgr.select(&id).expect("select");
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Minimized, at_ms: 1 });
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Minimized);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Restored, at_ms: 2 });
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn closed_window_goes_to_lost() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id;
        mgr.select(&id).expect("select");
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Destroyed, at_ms: 1 });
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Lost);
        assert!(mgr.get_selected().expect("get_selected").is_none());
    }

    #[test]
    fn geometry_comes_from_cache() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id;
        let geo = mgr.get_geometry(&id).expect("geometry");
        assert_eq!((geo.window_bounds.x, geo.window_bounds.y), (100, 100));
        assert_eq!((geo.window_bounds.width, geo.window_bounds.height), (800, 600));
        assert_eq!(geo.dpi, 96);
    }

    #[test]
    fn reconciliation_intervals_follow_profile_table() {
        assert_eq!(reconciliation_interval_for_profile("Minimal"), 5_000);
        assert_eq!(reconciliation_interval_for_profile("Low"), 3_000);
        assert_eq!(reconciliation_interval_for_profile("Balanced"), 2_000);
        assert_eq!(reconciliation_interval_for_profile("High"), 1_000);
        assert_eq!(reconciliation_interval_for_profile("Extreme"), 500);
    }

    #[test]
    fn critical_state_suspends_optional_discovery() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.apply_operational_profile("Balanced", true);
        assert_eq!(mgr.status().optional_discovery_suspended, true);
        assert_eq!(mgr.status().reconciliation_interval_ms, 2_000);
        mgr.apply_operational_profile("Extreme", false);
        assert_eq!(mgr.status().reconciliation_interval_ms, 500);
        assert_eq!(mgr.status().optional_discovery_suspended, false);
    }

    #[test]
    fn shutdown_is_idempotent() {
        let mgr = manager_with(vec![]);
        mgr.shutdown();
        mgr.shutdown();
    }

    #[test]
    fn bounds_helper_reads_cache() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let w = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap();
        assert_eq!(bounds_of(&w), (100, 100, 800, 600));
    }
}
