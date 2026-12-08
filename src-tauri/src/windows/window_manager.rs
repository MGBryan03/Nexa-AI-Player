//! Native Window Manager — Fase 07 (itens 8, 17–21), revisão Fase 07.1
//! (itens 5–13).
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
//!
//! Fase 07.1:
//! - A geometria da janela selecionada é atualizada por releitura nativa
//!   no evento (item 5), sem enumeração completa.
//! - A identidade usa a geração do registro, com tombstones de remoções
//!   (item 6); horário de criação desconhecido não confirma identidade.
//! - Filtros atuam sobre uma projeção do inventário central (item 7).
//! - Descobertas concorrentes são serializadas por sequência (item 11) e
//!   a revisão corresponde exatamente ao snapshot devolvido.

use super::monitor_manager::{MonitorManager, MonitorProvider};
use super::window_discovery::{apply_window_filter, discover_windows, raw_to_info_for_refresh, WindowProvider};
use super::window_errors::{WindowError, WindowResult};
use super::window_events::{event_name, EventCoalescer};
use super::window_geometry::dpi_scale_factor;
use super::window_registry::WindowRegistry;
use super::window_tracker::{
    drain_hook_events, hook_events_dropped, take_hook_events_dropped, HookEvent, NativeHook,
    NativeWindowEvent, WindowTracker, HOOK_EVENT_QUEUE_CAPACITY,
};
use super::window_types::{
    format_rfc3339, MonitorInfo, SelectedWindowInfo, StateTransition, WindowDiagnostics,
    WindowEventKind, WindowEventPayload, WindowFilter, WindowGeometryResponse, WindowIdentity,
    WindowInfo, WindowListResponse, WindowManagerStatus, WindowSelection, WindowTrackingState,
    WINDOW_CONTRACT_VERSION,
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

/// Controle de obsolescência de descobertas concorrentes (item 11).
///
/// Cada descoberta recebe um número de sequência ao iniciar; só a mais
/// recente pode aplicar seu resultado. Uma descoberta antiga que termina
/// depois de uma mais recente é descartada, nunca sobrescrevendo o
/// inventário com dados antigos.
#[derive(Debug, Default)]
struct DiscoveryGate {
    next_seq: u64,
    applied_seq: u64,
}

impl DiscoveryGate {
    fn begin(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    fn try_apply(&mut self, seq: u64) -> bool {
        if seq <= self.applied_seq {
            return false;
        }
        self.applied_seq = seq;
        true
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
    discovery_gate: Mutex<DiscoveryGate>,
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
            use super::monitor_manager::UnsupportedMonitorProvider;
            use super::window_discovery::UnsupportedWindowProvider;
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
            discovery_gate: Mutex::new(DiscoveryGate::default()),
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

    /// Descoberta + atualização atômica do inventário central.
    ///
    /// A descoberta é sempre **sem filtro** (item 7): o inventário central
    /// representa as janelas elegíveis descobertas, independente dos
    /// filtros — os filtros são aplicados depois, sobre uma projeção, em
    /// `list_windows`. A revisão devolvida corresponde exatamente ao
    /// snapshot produzido (item 11).
    ///
    /// Descobertas concorrentes (thread de fundo e comandos IPC) são
    /// serializadas por sequência: um resultado antigo que termina depois
    /// de um mais recente é descartado (item 11).
    fn discover_and_update(&self) -> WindowResult<(Vec<WindowInfo>, bool, u64)> {
        let seq = self
            .discovery_gate
            .lock()
            .map(|mut gate| gate.begin())
            .unwrap_or(0);
        let monitors_changed = self.refresh_monitors().unwrap_or(false);
        let monitors: Vec<MonitorInfo> = self
            .monitors
            .lock()
            .map(|m| m.monitors().to_vec())
            .unwrap_or_default();
        let discovered = discover_windows(
            self.provider.as_ref(),
            &WindowFilter::default(),
            &monitors,
            self.own_pid(),
            &own_exe_name(),
        )?;
        // Descarta resultados obsoletos (item 11): devolve o inventário
        // atual, sem mudança e com a revisão corrente.
        let fresh = {
            let mut gate = self.discovery_gate.lock().map_err(|_| {
                WindowError::api_failed("WindowManager", "controle de descoberta indisponível")
            })?;
            gate.try_apply(seq)
        };
        if !fresh {
            let snapshot = self
                .registry
                .lock()
                .map(|r| r.snapshot())
                .unwrap_or_default();
            return Ok((snapshot, false, self.revision()));
        }
        let mut registry = self.registry.lock().map_err(|_| {
            WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
        })?;
        let diff = registry.replace_all(discovered);
        let changed = diff.changed || monitors_changed;
        let revision = if changed { self.bump_revision() } else { self.revision() };
        *self.last_refresh.lock().map_err(|_| {
            WindowError::api_failed("WindowManager", "estado de reconciliação indisponível")
        })? = Some(Instant::now());
        Ok((registry.snapshot(), changed, revision))
    }

    /// Resposta de inventário a partir do cache, sem descoberta (usado
    /// quando as descobertas opcionais estão suspensas, item 10).
    fn cached_list_response(&self) -> WindowListResponse {
        let windows = self.registry.lock().map(|r| r.snapshot()).unwrap_or_default();
        let total = windows.len() as u32;
        let truncated = windows.len() > MAX_LISTED_WINDOWS;
        let windows: Vec<WindowInfo> = windows.into_iter().take(MAX_LISTED_WINDOWS).collect();
        WindowListResponse {
            contract_version: WINDOW_CONTRACT_VERSION.to_string(),
            revision: self.revision(),
            timestamp: now_iso(),
            windows,
            total,
            truncated,
        }
    }

    // -- Comandos IPC (item 20) -------------------------------------------------

    pub fn list_windows(&self, filter: WindowFilter) -> WindowResult<WindowListResponse> {
        let (snapshot, changed, revision) = self.discover_and_update()?;
        // Filtros atuam sobre uma projeção do inventário central (item 7):
        // uma pesquisa nunca remove janelas do registro.
        let windows = apply_window_filter(snapshot, &filter);
        let total = windows.len() as u32;
        let truncated = windows.len() > MAX_LISTED_WINDOWS;
        let windows: Vec<WindowInfo> = windows.into_iter().take(MAX_LISTED_WINDOWS).collect();
        if changed {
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
            revision,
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
        // Item 10: com descobertas opcionais suspensas (estado crítico),
        // nenhuma enumeração desnecessária — revalida a seleção (validação
        // essencial) e devolve o inventário em cache.
        if self.optional_discovery_suspended.load(Ordering::SeqCst) {
            self.reconcile_selected();
            return Ok(self.cached_list_response());
        }
        self.list_windows(WindowFilter::default())
    }

    pub fn select(&self, window_id: &str) -> WindowResult<SelectedWindowInfo> {
        if window_id.trim().is_empty() {
            return Err(WindowError::invalid_argument("window_id não pode ser vazio."));
        }
        let info = {
            let registry = self.registry.lock().map_err(|_| {
                WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
            })?;
            registry.get(window_id).cloned().ok_or_else(|| WindowError::not_found(window_id))?
        };
        // Releitura nativa fresca (item 9): a geometria inicial vem da
        // leitura atual, nunca do inventário antigo.
        let fresh_raw = self
            .provider
            .read_window(info.hwnd)?
            .ok_or_else(|| WindowError::invalid_hwnd(info.hwnd))?;
        let monitors: Vec<MonitorInfo> = self
            .monitors
            .lock()
            .map(|m| m.monitors().to_vec())
            .unwrap_or_default();
        let mut fresh = raw_to_info_for_refresh(&fresh_raw, &monitors);
        // A releitura traz geração 0; a identidade válida é a registrada.
        fresh.identity = info.identity.clone();
        fresh.window_id = info.window_id.clone();
        // Identidade atual com a geração do registro (item 6): a geração
        // vem do registro, nunca é copiada da identidade anterior do
        // tracker — copiar a geração tornava a comparação vazia.
        let current_identity = WindowIdentity {
            hwnd: fresh.hwnd,
            pid: fresh.pid,
            process_start_time: fresh.identity.process_start_time,
            generation: info.identity.generation,
        };
        super::window_validator::validate_identity(&info.identity, &current_identity)?;
        // Estado inicial a partir da leitura nativa mais recente (item 9):
        // válida e disponível → TRACKING; minimizada → MINIMIZED; oculta →
        // HIDDEN. Identidade inválida rejeita a seleção (erro acima).
        let initial_state = if fresh.minimized {
            WindowTrackingState::Minimized
        } else if !fresh.visible || fresh.cloaked {
            WindowTrackingState::Hidden
        } else {
            WindowTrackingState::Tracking
        };
        let now = SystemTime::now();
        // Transição atômica de seleção (item 11): seleção e confirmação
        // sob um único bloqueio do tracker.
        {
            let mut tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            // Nova seleção substitui a anterior (o frontend confirma a troca).
            if tracker.selected().is_some() {
                let _ = tracker.deselect(now);
            }
            tracker.select(info.identity.clone(), now)?;
            tracker.confirm_with_state(initial_state, now)?;
        }
        // Atualiza o inventário com a leitura fresca (item 5): a geometria
        // confirmada é a nativa, não a do inventário antigo.
        {
            let mut registry = self.registry.lock().map_err(|_| {
                WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
            })?;
            registry.update_one(fresh.clone());
        }
        self.bump_revision();
        if let Ok(mut last) = self.last_known_selected.lock() {
            *last = Some(fresh.clone());
        }
        self.ensure_hook_started();
        let revision = self.revision();
        let selection = WindowSelection {
            window_id: fresh.window_id.clone(),
            state: initial_state,
            validated_at: now_iso(),
            revision,
        };
        self.emit(WindowEventPayload {
            event: WindowEventKind::SelectionChanged,
            revision,
            window_id: Some(fresh.window_id.clone()),
            state: Some(initial_state),
            window: Some(fresh.clone()),
            windows: None,
            monitors: None,
            at: now_iso(),
        });
        Ok(SelectedWindowInfo { selection, window: fresh, state: initial_state })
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
            dpi_awareness: self.provider.dpi_awareness().to_string(),
            hook_events_dropped: hook_events_dropped(),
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
        // Fila limitada (item 8): o callback nunca bloqueia e a memória
        // fica limitada; descartes são contados e reconciliados no tick.
        let (tx, rx) = std::sync::mpsc::sync_channel::<NativeWindowEvent>(HOOK_EVENT_QUEUE_CAPACITY);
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
            // Encerramento verificável (item 8): falha é registrada, não
            // presumida como sucesso.
            if let Err(err) = hook.stop() {
                self.record_error(err.to_string());
            }
        }
        if let Ok(mut slot) = self.hook_rx.lock() {
            *slot = None;
        }
    }

    /// Aplica um evento nativo do hook (também usado diretamente nos testes).
    ///
    /// Fase 07.1 (item 5): quando o evento é da janela selecionada e pode
    /// afetar geometria, título ou monitor, o manager relê o estado nativo
    /// da janela, valida a identidade, atualiza o cache e emite os eventos
    /// correspondentes — sem enumeração completa. Eventos de outras
    /// janelas são ignorados (a seleção anterior nunca é afetada).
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
        // Eventos que podem mudar geometria, título ou monitor da janela
        // selecionada: releitura nativa imediata (item 5). Destruição não
        // relê (a janela acabou) — a transição para LOST já foi aplicada.
        let geometry_relevant = matches!(
            event.kind,
            HookEvent::LocationChanged
                | HookEvent::Moved
                | HookEvent::Resized
                | HookEvent::TitleChanged
                | HookEvent::Minimized
                | HookEvent::Restored
                | HookEvent::Maximized
                | HookEvent::Shown
                | HookEvent::Hidden
                | HookEvent::ForegroundChanged
        );
        if geometry_relevant {
            self.refresh_selected_from_native(event.hwnd);
        }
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

    /// Relê a janela selecionada no nativo e atualiza o cache (item 5).
    ///
    /// Usado por eventos do hook e pela reconciliação: valida a identidade
    /// com a geração do registro (item 6), atualiza geometria/título/
    /// monitor/DPI no inventário e emite `geometry-changed` (e
    /// `monitor-changed` quando o monitor ou o DPI mudam). Sem enumeração
    /// completa. Se a janela sumiu ou a identidade não confere, a seleção
    /// é invalidada (LOST) e o usuário precisa autorizar novamente.
    fn refresh_selected_from_native(&self, hwnd: u64) {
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
        if identity.hwnd != hwnd {
            return; // Evento de outra janela: nunca afeta a seleção atual.
        }
        match self.provider.read_window(hwnd) {
            Ok(Some(raw)) => {
                let monitors: Vec<MonitorInfo> = self
                    .monitors
                    .lock()
                    .map(|m| m.monitors().to_vec())
                    .unwrap_or_default();
                let mut fresh = raw_to_info_for_refresh(&raw, &monitors);
                let generation = self
                    .registry
                    .lock()
                    .ok()
                    .and_then(|r| r.get_by_hwnd(hwnd).map(|w| w.identity.generation));
                let Some(generation) = generation else {
                    self.mark_selected_lost("Janela fora do inventário.");
                    return;
                };
                let current = WindowIdentity {
                    hwnd: fresh.hwnd,
                    pid: fresh.pid,
                    process_start_time: fresh.identity.process_start_time,
                    generation,
                };
                if super::window_validator::validate_identity(&identity, &current).is_err() {
                    self.mark_selected_lost(
                        "Identidade da janela não pôde ser validada (HWND reutilizado ou processo reiniciado).",
                    );
                    return;
                }
                // A releitura traz geração 0; a identidade válida é a
                // registrada (a mesma validada acima).
                fresh.identity = identity.clone();
                fresh.window_id = identity.window_id();
                let prev = self.registry.lock().ok().and_then(|r| {
                    r.get(&identity.window_id())
                        .map(|w| (w.monitor_id.clone(), w.dpi, w.title.clone()))
                });
                let changed = self
                    .registry
                    .lock()
                    .map(|mut r| r.update_one(fresh.clone()))
                    .unwrap_or(None)
                    == Some(true);
                if !changed {
                    return;
                }
                if let Ok(mut last) = self.last_known_selected.lock() {
                    *last = Some(fresh.clone());
                }
                let revision = self.bump_revision();
                if let Some((prev_monitor, prev_dpi, _)) = prev {
                    if fresh.monitor_id != prev_monitor || fresh.dpi != prev_dpi {
                        self.emit(WindowEventPayload {
                            event: WindowEventKind::MonitorChanged,
                            revision,
                            window_id: Some(fresh.window_id.clone()),
                            state: None,
                            window: Some(fresh.clone()),
                            windows: None,
                            monitors: Some(monitors),
                            at: now_iso(),
                        });
                    }
                }
                let state = self
                    .tracker
                    .lock()
                    .map(|t| t.state())
                    .unwrap_or(WindowTrackingState::Tracking);
                self.emit(WindowEventPayload {
                    event: WindowEventKind::GeometryChanged,
                    revision,
                    window_id: Some(fresh.window_id.clone()),
                    state: Some(state),
                    window: Some(fresh),
                    windows: None,
                    monitors: None,
                    at: now_iso(),
                });
            }
            Ok(None) => {
                self.mark_selected_lost("Janela encerrada.");
            }
            Err(err) => {
                self.record_error(err.to_string());
            }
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
        // 0. Eventos descartados por saturação da fila (item 8): nunca
        // descartar silenciosamente — reconciliação segura imediata.
        if take_hook_events_dropped() > 0 {
            self.record_error(
                "Eventos nativos descartados por saturação da fila do hook; executando reconciliação segura."
                    .to_string(),
            );
            self.reconcile_selected();
        }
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
            if let Err(err) = self.discover_and_update() {
                self.record_error(err.to_string());
            }
        }
    }

    /// Revalida a janela selecionada contra o estado nativo atual.
    ///
    /// Delega para `refresh_selected_from_native` (item 5): além de
    /// validar a identidade com a geração do registro (item 6), atualiza
    /// a geometria no inventário — a reconciliação não depende mais da
    /// descoberta periódica para manter a geometria atual.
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
        self.refresh_selected_from_native(identity.hwnd);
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
            // Encerramento verificável (item 8): falha é registrada.
            if let Err(err) = hook.stop() {
                self.record_error(err.to_string());
            }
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
    use super::super::window_tracker::NoopHook;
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
        assert_eq!(list.contract_version, "0.7.1");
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

    // -- Fase 07.1 ----------------------------------------------------------

    fn manager_with_provider(provider: Arc<MockWindowProvider>) -> Arc<WindowManager> {
        Arc::new(WindowManager::with_providers(
            provider,
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ))
    }

    fn first_window_id(mgr: &WindowManager) -> String {
        mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id
    }

    #[test]
    fn select_returns_selected_window_info() {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        let sel = mgr.select(&id).expect("select");
        assert_eq!(sel.selection.window_id, id);
        assert_eq!(sel.window.title, "App");
        assert_eq!(sel.state, WindowTrackingState::Tracking);
    }

    #[test]
    fn move_event_updates_geometry_without_full_discovery() {
        // Fase 07.1 (item 5): a geometria é atualizada pela releitura
        // nativa no evento — sem nova enumeração.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let calls_before = provider.enumerate_calls();
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let mut moved = RawWindow::test_window(100, 111, "App");
        moved.outer_left = 300;
        moved.outer_top = 200;
        moved.outer_right = 1100;
        moved.outer_bottom = 800;
        moved.client_left = 300;
        moved.client_top = 230;
        moved.client_right = 1100;
        moved.client_bottom = 800;
        provider.set_windows(vec![moved]);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::LocationChanged, at_ms: 1 });
        assert_eq!(provider.enumerate_calls(), calls_before);
        let geo = mgr.get_geometry(&id).expect("geometry");
        assert_eq!((geo.window_bounds.x, geo.window_bounds.y), (300, 200));
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn title_change_event_updates_title() {
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let renamed = RawWindow::test_window(100, 111, "App Renomeado");
        provider.set_windows(vec![renamed]);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::TitleChanged, at_ms: 1 });
        let current = mgr.get_selected().expect("get_selected").expect("selecionada");
        assert_eq!(current.window.title, "App Renomeado");
    }

    #[test]
    fn hwnd_reused_by_same_process_invalidates_selection() {
        // Fase 07.1 (item 6): a janela é encerrada e recriada pelo MESMO
        // processo (mesmo HWND, PID e início). O tombstone garante uma
        // geração nova — a seleção anterior é invalidada.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        provider.set_windows(vec![]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        assert!(mgr.registry.lock().unwrap().get(&id).is_none());
        provider.set_windows(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let new_id = first_window_id(&mgr);
        assert_ne!(new_id, id);
        assert!(new_id.ends_with("-1"));
        mgr.tick();
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Lost);
        assert!(mgr.get_selected().expect("get_selected").is_none());
    }

    #[test]
    fn search_filter_keeps_central_inventory() {
        // Fase 07.1 (item 7): o filtro é uma projeção — o inventário
        // central continua com todas as janelas.
        let mgr = manager_with(vec![
            RawWindow::test_window(100, 111, "Visual Studio Code"),
            RawWindow::test_window(200, 222, "Bloco de Notas"),
        ]);
        let filtered = mgr
            .list_windows(WindowFilter { query: Some("code".to_string()), ..Default::default() })
            .expect("list");
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.windows[0].title, "Visual Studio Code");
        assert_eq!(mgr.registry.lock().unwrap().len(), 2);
        let all = mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(all.total, 2);
    }

    #[test]
    fn select_minimized_window_reports_minimized() {
        // Fase 07.1 (item 9): estado inicial da leitura nativa.
        let mut raw = RawWindow::test_window(100, 111, "App");
        raw.minimized = true;
        let mgr = manager_with(vec![raw]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        let sel = mgr.select(&id).expect("select");
        assert_eq!(sel.state, WindowTrackingState::Minimized);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Minimized);
    }

    #[test]
    fn select_hidden_window_reports_hidden() {
        let mut raw = RawWindow::test_window(100, 111, "App");
        raw.visible = false;
        let mgr = manager_with(vec![raw]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        let sel = mgr.select(&id).expect("select");
        assert_eq!(sel.state, WindowTrackingState::Hidden);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Hidden);
    }

    #[test]
    fn refresh_suspended_does_no_discovery() {
        // Fase 07.1 (item 10): com descobertas opcionais suspensas,
        // nenhuma enumeração desnecessária.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(provider.enumerate_calls(), 1);
        let refreshed = mgr.refresh(Some("Balanced".to_string()), Some(true)).expect("refresh");
        assert_eq!(provider.enumerate_calls(), 1);
        assert_eq!(refreshed.total, 1);
        assert_eq!(refreshed.windows[0].title, "App");
        let resumed = mgr.refresh(Some("Balanced".to_string()), Some(false)).expect("refresh");
        assert_eq!(provider.enumerate_calls(), 2);
        assert_eq!(resumed.total, 1);
    }

    #[test]
    fn inventory_without_changes_keeps_revision() {
        // Fase 07.1 (item 12): sem mudança efetiva, a revisão não aumenta.
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let first = mgr.list_windows(WindowFilter::default()).expect("list");
        let second = mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(first.revision, second.revision);
    }

    #[test]
    fn discovery_gate_discards_stale_results() {
        // Fase 07.1 (item 11): só a descoberta mais recente aplica — um
        // resultado antigo que termina depois é descartado.
        let mut gate = DiscoveryGate::default();
        let first = gate.begin();
        let second = gate.begin();
        assert!(gate.try_apply(second));
        assert!(!gate.try_apply(first));
        assert!(!gate.try_apply(second));
    }

    #[test]
    fn previous_selection_event_is_discarded() {
        // Fase 07.1 (item 11): eventos da seleção anterior não afetam a
        // seleção atual.
        let mgr = manager_with(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let ids: Vec<String> =
            mgr.registry.lock().unwrap().snapshot().into_iter().map(|w| w.window_id).collect();
        mgr.select(&ids[0]).expect("select A");
        mgr.deselect().expect("deselect");
        mgr.select(&ids[1]).expect("select B");
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Minimized, at_ms: 1 });
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
        let current = mgr.get_selected().expect("get_selected").expect("selecionada");
        assert_eq!(current.window.hwnd, 200);
    }

    #[test]
    fn monitor_change_updates_dpi_and_geometry() {
        // Fase 07.1 (item 13): janela movida para o DISPLAY2 (DPI 144).
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let mut moved = RawWindow::test_window(100, 111, "App");
        moved.outer_left = -1200;
        moved.outer_top = 100;
        moved.outer_right = -400;
        moved.outer_bottom = 700;
        moved.client_left = -1200;
        moved.client_top = 130;
        moved.client_right = -400;
        moved.client_bottom = 700;
        moved.dpi = 144;
        provider.set_windows(vec![moved]);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::LocationChanged, at_ms: 1 });
        let geo = mgr.get_geometry(&id).expect("geometry");
        assert_eq!(geo.monitor_id.as_deref(), Some("DISPLAY2"));
        assert_eq!(geo.dpi, 144);
        assert!((geo.scale_factor - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn shutdown_releases_background_tasks() {
        // Fase 07.1 (item 8/15): encerramento libera threads e hooks.
        let mgr = manager_with(vec![]);
        mgr.start_background_tasks();
        mgr.shutdown();
        mgr.shutdown();
        assert!(mgr.background_thread.lock().unwrap().is_none());
    }
}
