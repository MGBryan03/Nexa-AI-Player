//! Native Window Manager — Fase 07 (itens 8, 17–21), revisão Fase 07.1
//! (itens 5–13), revisão Fase 07.2 (itens 5–11).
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
//!
//! Fase 07.2:
//! - Item 5: `select` valida a identidade com o horário de criação da
//!   releitura nativa fresca, antes de associar a identidade registrada.
//! - Item 6: gerações do registro vêm de um contador monotônico global
//!   (nunca reutilizado na sessão).
//! - Item 7: descoberta + monitores + inventário aplicados numa única
//!   seção crítica; resultado obsoleto descartado integralmente.
//! - Item 8: geração de seleção invalida releituras em curso quando a
//!   seleção muda durante a leitura nativa.
//! - Item 9: `list_windows` respeita a suspensão e o evento global
//!   `InventoryChanged` carrega o inventário canônico completo.
//! - Item 10: o status expõe o estado de encerramento do hook.
//! - Item 11: classificação do estado operacional centralizada
//!   (`classify_operational_state`) e reclassificação na releitura.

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
    classify_operational_state, format_rfc3339, AuthorizedSourceSnapshot, MonitorInfo, SelectedWindowInfo,
    StateTransition, WindowDiagnostics, WindowEventKind, WindowEventPayload, WindowFilter,
    WindowGeometryResponse, WindowIdentity, WindowInfo, WindowListResponse, WindowManagerStatus,
    WindowSelection, WindowTrackingState, WINDOW_CONTRACT_VERSION,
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
    /// Geração da operação de seleção (item 8, Fase 07.2): independente da
    /// geração de identidade (HWND), é incrementada em `select()` e em
    /// `deselect()`. `refresh_selected_from_native` captura (identidade,
    /// geração) no início e descarta o resultado quando a seleção mudou
    /// durante a leitura nativa.
    selection_generation: AtomicU64,
    /// Proteção da seleção (item 4.1, Fase 08 — correção crítica): serializa
    /// a confirmação de uma seleção (`select`/`deselect`), a validação
    /// final + aplicação de uma releitura (`refresh_selected_from_native`)
    /// e a invalidação (`mark_selected_lost`). É o bloqueio MAIS EXTERNO
    /// da seleção: quem o detém pode travar tracker e registro; nenhum
    /// caminho trava tracker/registro antes de adquiri-lo — sem inversão
    /// de ordem de locks. A leitura nativa (lenta) acontece SEMPRE fora
    /// dele; só a verificação final e a aplicação ocorrem sob ele.
    selection_guard: Mutex<()>,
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
            selection_generation: AtomicU64::new(0),
            selection_guard: Mutex::new(()),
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
    ///
    /// Fase 07.2 (item 7): a validação da sequência e a aplicação do
    /// resultado (replace do inventário + atualização dos monitores +
    /// revisão) ocorrem numa MESMA seção crítica. As leituras nativas
    /// (enumeração de janelas e de monitores) acontecem SEM bloqueios —
    /// nenhum lock é retido durante consultas nativas demoradas. Um
    /// resultado obsoleto é descartado integralmente, inclusive os
    /// monitores lidos por ele: dados recentes nunca são sobrescritos por
    /// dados antigos. Ordem dos bloqueios na seção crítica: gate →
    /// monitores → registro (a mesma ordem relativa monitores → registro
    /// usada por `select`; nenhum outro caminho trava o gate, então não
    /// há inversão de ordem de locks).
    fn discover_and_update(&self) -> WindowResult<(Vec<WindowInfo>, bool, u64)> {
        let seq = self
            .discovery_gate
            .lock()
            .map(|mut gate| gate.begin())
            .unwrap_or(0);
        // Leituras nativas SEM bloqueios: enumeração de monitores e de
        // janelas pode demorar — nenhum lock é retido durante elas. Se a
        // leitura de monitores falhar, a descoberta usa o cache atual e
        // os monitores não são tocados na aplicação.
        let (fresh_monitors, monitors_fresh) = {
            let guard = self.monitors.lock().map_err(|_| {
                WindowError::api_failed("MonitorManager", "estado de monitores indisponível")
            })?;
            match guard.read() {
                Ok(list) => (list, true),
                Err(_) => (guard.monitors().to_vec(), false),
            }
        };
        let discovered = discover_windows(
            self.provider.as_ref(),
            &WindowFilter::default(),
            &fresh_monitors,
            self.own_pid(),
            &own_exe_name(),
        )?;
        // Seção crítica ÚNICA: gate + monitores + registro. Um resultado
        // obsoleto é descartado integralmente — inventário e monitores
        // antigos são preservados; só o mais recente aplica.
        //
        // Item 4.1/4.2 (Fase 08): a seção crítica também detém a proteção
        // da seleção — a aplicação de uma descoberta nunca se intercala
        // entre a revalidação do registro e a confirmação de um `select`.
        // Nenhuma leitura nativa acontece aqui dentro (só a aplicação),
        // então o custo é só a serialização breve com a confirmação.
        let _selection_guard = self.selection_guard.lock().map_err(|_| {
            WindowError::api_failed("WindowManager", "proteção de seleção indisponível")
        })?;
        let mut gate = self.discovery_gate.lock().map_err(|_| {
            WindowError::api_failed("WindowManager", "controle de descoberta indisponível")
        })?;
        if !gate.try_apply(seq) {
            drop(gate);
            // Item 4.3 (Fase 08): snapshot e revisão lidos sob o MESMO
            // bloqueio do registro — nenhum `replace_all`/`update_one`
            // pode se intercalar entre as duas leituras e deixar a
            // revisão mais nova (ou mais velha) que o snapshot devolvido.
            // A revisão do manager só é incrementada sob o bloqueio do
            // registro quando o inventário muda (ver `select` e
            // `refresh_selected_from_native`), então o par é consistente.
            let (snapshot, revision) = self
                .registry
                .lock()
                .map(|r| (r.snapshot(), self.revision()))
                .unwrap_or_default();
            return Ok((snapshot, false, revision));
        }
        let mut monitors = self.monitors.lock().map_err(|_| {
            WindowError::api_failed("MonitorManager", "estado de monitores indisponível")
        })?;
        let monitors_changed = if monitors_fresh { monitors.apply(fresh_monitors) } else { false };
        drop(monitors);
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
    /// quando as descobertas opcionais estão suspensas, item 10). A
    /// projeção filtrada vale só para a resposta — o cache central não é
    /// tocado.
    ///
    /// Item 4.3 (Fase 08): snapshot e revisão são lidos sob o MESMO
    /// bloqueio do registro (ver `discover_and_update`): a resposta nunca
    /// carrega uma revisão de um inventário diferente do snapshot.
    fn cached_list_response(&self, filter: &WindowFilter) -> WindowListResponse {
        let (snapshot, revision) = self
            .registry
            .lock()
            .map(|r| (r.snapshot(), self.revision()))
            .unwrap_or_default();
        let windows = apply_window_filter(snapshot, filter);
        let total = windows.len() as u32;
        let truncated = windows.len() > MAX_LISTED_WINDOWS;
        let windows: Vec<WindowInfo> = windows.into_iter().take(MAX_LISTED_WINDOWS).collect();
        WindowListResponse {
            contract_version: WINDOW_CONTRACT_VERSION.to_string(),
            revision,
            timestamp: now_iso(),
            windows,
            total,
            truncated,
        }
    }

    // -- Comandos IPC (item 20) -------------------------------------------------

    pub fn list_windows(&self, filter: WindowFilter) -> WindowResult<WindowListResponse> {
        // Item 9 (Fase 07.2): sob suspensão, nenhuma descoberta opcional —
        // como `refresh`, devolve o cache (com a projeção filtrada na
        // resposta) após revalidar a seleção.
        if self.optional_discovery_suspended.load(Ordering::SeqCst) {
            self.reconcile_selected();
            return Ok(self.cached_list_response(&filter));
        }
        let (snapshot, changed, revision) = self.discover_and_update()?;
        // Filtros atuam sobre uma projeção do inventário central (item 7):
        // uma pesquisa nunca remove janelas do registro.
        let windows = apply_window_filter(snapshot.clone(), &filter);
        let total = windows.len() as u32;
        let truncated = windows.len() > MAX_LISTED_WINDOWS;
        let windows: Vec<WindowInfo> = windows.into_iter().take(MAX_LISTED_WINDOWS).collect();
        if changed {
            // O evento global carrega o inventário CANÔNICO completo (item
            // 9, Fase 07.2): outros consumidores nunca recebem visão
            // parcial. Só a resposta IPC carrega a projeção filtrada.
            self.emit(WindowEventPayload {
                event: WindowEventKind::InventoryChanged,
                revision,
                window_id: None,
                state: None,
                window: None,
                windows: Some(snapshot),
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
            return Ok(self.cached_list_response(&WindowFilter::default()));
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
        // Identidade atual a partir da leitura nativa FRESCA (item 5, Fase
        // 07.2): o horário de criação do processo vem de `fresh`, ANTES de
        // qualquer sobrescrita — construir a identidade depois de associar
        // a identidade registrada usava o horário ANTIGO e tornava vazia a
        // validação do processo recriado. A geração vem do registro.
        let current_identity = WindowIdentity {
            hwnd: fresh.hwnd,
            pid: fresh.pid,
            process_start_time: fresh.identity.process_start_time,
            generation: info.identity.generation,
        };
        super::window_validator::validate_identity(&info.identity, &current_identity)?;
        // Somente após a validação bem-sucedida a identidade registrada é
        // associada ao objeto atualizado (a releitura traz geração 0).
        fresh.identity = info.identity.clone();
        fresh.window_id = info.window_id.clone();
        // Estado inicial pela classificação central (item 11, Fase 07.2),
        // a partir da leitura nativa mais recente.
        let bounds_usable = fresh.window_bounds.has_area() || fresh.client_bounds.has_area();
        let initial_state = classify_operational_state(
            fresh.minimized,
            fresh.visible,
            fresh.cloaked,
            fresh.availability,
            bounds_usable,
        );
        let now = SystemTime::now();
        // Confirmação da seleção sob a proteção da seleção (item 4.1,
        // Fase 08): seleção e confirmação no tracker, incremento da
        // geração e atualização do inventário acontecem sob o MESMO
        // bloqueio — nenhuma releitura em curso pode se intercalar entre
        // a validação acima e a aplicação. A leitura nativa já aconteceu
        // (fora do bloqueio); só a aplicação é serializada aqui.
        {
            let _selection_guard = self.selection_guard.lock().map_err(|_| {
                WindowError::api_failed("WindowManager", "proteção de seleção indisponível")
            })?;
            // Item 4.2 (Fase 08, alta): revalidação do registro IMEDIATAMENTE
            // antes de confirmar a seleção, SOB a proteção da seleção. Entre
            // a leitura inicial do registro e a leitura nativa, uma descoberta
            // concorrente pode ter removido ou substituído a janela (HWND
            // reutilizado): confirmar com a entrada antiga associaria a
            // seleção à identidade errada. Como a aplicação de descobertas
            // também detém esta proteção (`discover_and_update`), nenhuma
            // descoberta pode se intercalar entre esta revalidação e a
            // confirmação abaixo.
            {
                let registry = self.registry.lock().map_err(|_| {
                    WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
                })?;
                match registry.get(&info.window_id) {
                    Some(current) if current.identity == info.identity => {}
                    Some(_) => {
                        return Err(WindowError::identity_mismatch(&info.window_id));
                    }
                    None => return Err(WindowError::not_found(&info.window_id)),
                }
            }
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
            // Nova seleção invalida releituras em curso da seleção anterior
            // (item 8, Fase 07.2): a geração de seleção é incrementada a cada
            // troca — uma releitura que capturou a geração antiga é descartada.
            self.selection_generation.fetch_add(1, Ordering::SeqCst);
            // Atualiza o inventário com a leitura fresca (item 5): a geometria
            // confirmada é a nativa, não a do inventário antigo.
            {
                let mut registry = self.registry.lock().map_err(|_| {
                    WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
                })?;
                registry.update_one(fresh.clone());
                // Item 4.3 (Fase 08): a revisão é incrementada sob o MESMO
                // bloqueio do registro que aplicou a atualização — o par
                // (snapshot, revisão) nunca se desalinha em caminhos de cache.
                self.bump_revision();
            }
        }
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
            // Item 4.1 (Fase 08): a deseleção detém a proteção da seleção —
            // uma releitura em curso da seleção anterior é descartada pela
            // geração incrementada aqui, sem intercalação com a aplicação.
            let _selection_guard = self.selection_guard.lock().map_err(|_| {
                WindowError::api_failed("WindowManager", "proteção de seleção indisponível")
            })?;
            let mut tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            if tracker.selected().is_none() {
                false
            } else {
                let _ = tracker.deselect(SystemTime::now());
                // Deseleção invalida releituras em curso (item 8, Fase 07.2).
                self.selection_generation.fetch_add(1, Ordering::SeqCst);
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
                        self.mark_selected_lost(
                            &identity,
                            self.selection_generation.load(Ordering::SeqCst),
                            "Janela encerrada ou fora do inventário.",
                        );
                        Ok(None)
                    }
                }
            }
        }
    }

    /// Snapshot ATÔMICO da origem autorizada (Fase 08.3, item 8).
    ///
    /// Devolve identidade, geração da seleção, estado, geometria,
    /// revisão e dados nativos da janela selecionada — TODOS lidos sob
    /// a MESMA proteção da seleção (`selection_guard`), na mesma ordem
    /// de bloqueios de `select()` (proteção → tracker → registro):
    /// nenhuma troca de seleção pode se intercalar entre a leitura da
    /// janela e a leitura da geração (o defeito da Fase 08.1, que lia
    /// `get_selected` e `selection_generation` em duas consultas
    /// separadas). A leitura nativa (lenta) NUNCA acontece aqui: se a
    /// janela não está no inventário, usa-se o último dado conhecido da
    /// seleção (mesmo `window_id`); sem ele, não há snapshot
    /// consistente (`None`).
    pub fn selected_source_snapshot(&self) -> WindowResult<Option<AuthorizedSourceSnapshot>> {
        let _selection_guard = self.selection_guard.lock().map_err(|_| {
            WindowError::api_failed("WindowManager", "proteção de seleção indisponível")
        })?;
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
        let window = {
            let registry = self.registry.lock().map_err(|_| {
                WindowError::api_failed("WindowRegistry", "registro de janelas indisponível")
            })?;
            registry.get(&window_id).cloned()
        };
        let window = match window {
            Some(window) => window,
            None => {
                // Fora do inventário: último dado conhecido da seleção,
                // só se for a mesma janela (sem releitura nativa sob a
                // proteção — a leitura nativa é lenta e proibida aqui).
                match self.last_known_selected.lock().ok().and_then(|g| g.clone()) {
                    Some(known) if known.window_id == window_id => known,
                    _ => return Ok(None),
                }
            }
        };
        Ok(Some(AuthorizedSourceSnapshot {
            window_id: window.window_id.clone(),
            hwnd: window.hwnd,
            pid: window.pid,
            process_start_time: window.identity.process_start_time,
            title: window.title.clone(),
            class_name: window.class_name.clone(),
            process_name: window.process_name.clone(),
            x: window.window_bounds.x,
            y: window.window_bounds.y,
            client_x: window.client_bounds.x,
            client_y: window.client_bounds.y,
            width: window.window_bounds.width,
            height: window.window_bounds.height,
            client_width: window.client_bounds.width,
            client_height: window.client_bounds.height,
            focused: window.focused,
            state,
            revision: self.revision(),
            identity_generation: window.identity.generation,
            selection_generation: self.selection_generation.load(Ordering::SeqCst),
            monitor_id: window.monitor_id.clone(),
            dpi: window.dpi,
        }))
    }

    /// Revalidação NATIVA da origem selecionada (Fase 08.5, item 9).
    ///
    /// Relê a janela selecionada no Windows (`read_window` por HWND —
    /// a mesma releitura nativa de `select()`) e atualiza o inventário
    /// ANTES de devolver o snapshot atômico: uma janela encerrada ou
    /// um processo recriado (HWND reutilizado) depois da última
    /// descoberta é detectado AQUI, não só na próxima reconciliação do
    /// `tick`. Sem seleção → `Ok(None)`; janela encerrada ou identidade
    /// alterada → a seleção é marcada como perdida e o snapshot é
    /// `None`. A leitura nativa acontece SEM bloqueios (dentro de
    /// `refresh_selected_from_native`); só a aplicação é serializada
    /// sob a proteção da seleção.
    pub fn revalidate_selected_native(&self) -> WindowResult<Option<AuthorizedSourceSnapshot>> {
        let hwnd = {
            let tracker = self.tracker.lock().map_err(|_| {
                WindowError::api_failed("WindowTracker", "rastreador indisponível")
            })?;
            match tracker.selected() {
                Some(identity) => identity.hwnd,
                None => return Ok(None),
            }
        };
        self.refresh_selected_from_native(hwnd);
        self.selected_source_snapshot()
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
            hook_shutdown_state: self
                .hook
                .lock()
                .map(|h| h.shutdown_state().to_string())
                .unwrap_or_else(|_| "unknown".to_string()),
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
    ///
    /// Item 4.1 (Fase 08, crítica): a verificação final e a aplicação do
    /// resultado acontecem sob a MESMA proteção de concorrência
    /// (`selection_guard`). Antes, `selection_still_current` era verificado
    /// e as atualizações do tracker/registro aconteciam em operações
    /// separadas — um `select`/`deselect` podia se intercalar entre a
    /// validação e a atualização. Agora a leitura nativa (lenta) continua
    /// fora de qualquer bloqueio, mas tudo o que vem depois dela —
    /// revalidação da seleção, validação da identidade, reclassificação,
    /// atualização do inventário e incremento da revisão — ocorre sob um
    /// único bloqueio. Os eventos são apenas coletados sob a proteção e
    /// emitidos depois dela; a invalidação (`mark_selected_lost`, que
    /// detém a mesma proteção) acontece fora, após a liberação.
    fn refresh_selected_from_native(&self, hwnd: u64) {
        // Captura (identidade, geração) no início (item 8, Fase 07.2): a
        // geração de seleção é incrementada em `select()`/`deselect()`.
        let (identity, generation) = {
            let tracker = match self.tracker.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match tracker.selected() {
                Some(id) => (id.clone(), self.selection_generation.load(Ordering::SeqCst)),
                None => return,
            }
        };
        if identity.hwnd != hwnd {
            return; // Evento de outra janela: nunca afeta a seleção atual.
        }
        // Leitura nativa SEM bloqueios: nenhuma proteção é retida durante
        // a consulta nativa (que pode demorar).
        let read = self.provider.read_window(hwnd);
        enum Outcome {
            /// Eventos a emitir (aplicação concluída sob a proteção).
            Applied(Vec<WindowEventPayload>),
            /// Seleção a invalidar (fora da proteção, via `mark_selected_lost`).
            Lost(String),
            /// Nada a fazer (resultado descartado ou erro já registrado).
            Done,
        }
        // A verificação final e a aplicação vivem num closure que devolve
        // o resultado: os caminhos de invalidação usam `return` normal do
        // closure (o `mark_selected_lost` detém a mesma proteção e só pode
        // rodar depois que ela é liberada — ver o `match outcome` abaixo).
        let outcome = (|| -> Outcome {
            let _selection_guard = match self.selection_guard.lock() {
                Ok(g) => g,
                Err(_) => return Outcome::Done,
            };
            // Verificação final SOB a proteção (item 4.1): outra operação
            // não pode ter trocado a seleção entre esta verificação e a
            // aplicação abaixo — o resultado antigo é descartado
            // silenciosamente, sem atualizar o cache, emitir eventos,
            // registrar transições ou marcar como perdida.
            if !self.selection_still_current(&identity, generation) {
                return Outcome::Done;
            }
            match read {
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
                        return Outcome::Lost("Janela fora do inventário.".to_string());
                    };
                    let current = WindowIdentity {
                        hwnd: fresh.hwnd,
                        pid: fresh.pid,
                        process_start_time: fresh.identity.process_start_time,
                        generation,
                    };
                    if super::window_validator::validate_identity(&identity, &current).is_err() {
                        return Outcome::Lost(
                            "Identidade da janela não pôde ser validada (HWND reutilizado ou processo reiniciado)."
                                .to_string(),
                        );
                    }
                    // A releitura traz geração 0; a identidade válida é a
                    // registrada (a mesma validada acima).
                    fresh.identity = identity.clone();
                    fresh.window_id = identity.window_id();
                    // Reclassificação central (item 11, Fase 07.2): o estado
                    // operacional é derivado da releitura — se diferir do
                    // atual, aplica a transição (sem evento redundante quando
                    // igual).
                    let bounds_usable =
                        fresh.window_bounds.has_area() || fresh.client_bounds.has_area();
                    let classified = classify_operational_state(
                        fresh.minimized,
                        fresh.visible,
                        fresh.cloaked,
                        fresh.availability,
                        bounds_usable,
                    );
                    let reclassified = {
                        let mut tracker = match self.tracker.lock() {
                            Ok(g) => g,
                            Err(_) => return Outcome::Done,
                        };
                        match tracker.reclassify(classified, SystemTime::now()) {
                            Ok(t) => t,
                            Err(err) => {
                                self.record_error(err.to_string());
                                None
                            }
                        }
                    };
                    // Leitura do estado anterior e atualização do inventário
                    // sob o MESMO bloqueio do registro (item 4.3): a revisão
                    // é incrementada dentro dele quando há mudança — o par
                    // (snapshot, revisão) nunca se desalinha em caminhos
                    // de cache.
                    let (prev, changed) = match self.registry.lock() {
                        Ok(mut registry) => {
                            let prev = registry.get(&identity.window_id()).map(|w| {
                                (w.monitor_id.clone(), w.dpi, w.title.clone())
                            });
                            let changed =
                                registry.update_one(fresh.clone()).unwrap_or(false);
                            if changed {
                                self.bump_revision();
                            }
                            (prev, changed)
                        }
                        Err(_) => (None, false),
                    };
                    if !changed && reclassified.is_none() {
                        Outcome::Done
                    } else {
                        if let Ok(mut last) = self.last_known_selected.lock() {
                            *last = Some(fresh.clone());
                        }
                        // Revisão da aplicação: incrementada acima (quando o
                        // inventário mudou) ou aqui (só reclassificação).
                        let revision = if changed {
                            self.revision()
                        } else {
                            self.bump_revision()
                        };
                        let mut events = Vec::new();
                        if changed {
                            if let Some((prev_monitor, prev_dpi, _)) = prev {
                                if fresh.monitor_id != prev_monitor || fresh.dpi != prev_dpi {
                                    events.push(WindowEventPayload {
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
                            events.push(WindowEventPayload {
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
                        if let Some(transition) = reclassified {
                            events.push(WindowEventPayload {
                                event: WindowEventKind::StateChanged,
                                revision,
                                window_id: transition.window_id.clone(),
                                state: Some(transition.to),
                                window: None,
                                windows: None,
                                monitors: None,
                                at: now_iso(),
                            });
                        }
                        Outcome::Applied(events)
                    }
                }
                Ok(None) => Outcome::Lost("Janela encerrada.".to_string()),
                Err(err) => {
                    self.record_error(err.to_string());
                    Outcome::Done
                }
            }
        })();
        match outcome {
            Outcome::Applied(events) => {
                for event in events {
                    self.emit(event);
                }
            }
            Outcome::Lost(reason) => {
                self.mark_selected_lost(&identity, generation, &reason);
            }
            Outcome::Done => {}
        }
    }

    /// Geração atual da seleção (Fase 08.1, item 10): incrementada em
    /// cada `select()`/`deselect()`. O Capture Manager vincula a
    /// autorização a esta geração — remover a seleção e selecionar
    /// novamente a mesma janela invalida a autorização anterior.
    pub fn selection_generation(&self) -> u64 {
        self.selection_generation.load(Ordering::SeqCst)
    }

    /// Verifica se a seleção capturada no início de uma releitura continua
    /// atual (item 8, Fase 07.2): mesma identidade E mesma geração de
    /// seleção.
    fn selection_still_current(&self, identity: &WindowIdentity, generation: u64) -> bool {
        if self.selection_generation.load(Ordering::SeqCst) != generation {
            return false;
        }
        self.tracker
            .lock()
            .map(|t| t.selected().map(|id| id == identity).unwrap_or(false))
            .unwrap_or(false)
    }

    /// Marca a seleção como perdida — SÓ se a identidade esperada ainda
    /// for a selecionada E a geração de seleção for a mesma (item 8,
    /// Fase 07.2; Fase 08.1, item 10): uma validação que começou antes
    /// de uma troca de seleção nunca invalida a seleção atual — nem
    /// mesmo quando a seleção foi refeita na mesma janela.
    ///
    /// Item 4.1 (Fase 08): a checagem da identidade e a marcação ocorrem
    /// sob a proteção da seleção — nenhuma troca de seleção pode se
    /// intercalar entre as duas.
    fn mark_selected_lost(&self, identity: &WindowIdentity, generation: u64, reason: &str) {
        let _selection_guard = match self.selection_guard.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        // A geração também é verificada aqui (não só a identidade): se a
        // seleção foi refeita desde a captura, a invalidação é descartada.
        if !self.selection_still_current(identity, generation) {
            return;
        }
        let transition = {
            let mut tracker = match self.tracker.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match tracker.selected() {
                Some(current) if current == identity => {}
                _ => return,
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
    use super::super::window_errors::WindowErrorKind;
    use super::super::window_tracker::NoopHook;
    use crate::windows::monitor_manager::MockMonitorProvider;
    use crate::windows::window_discovery::{MockWindowProvider, RawWindow};
    use std::sync::mpsc::SyncSender;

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
        assert_eq!(list.contract_version, "0.8.1");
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
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = mgr.registry.lock().unwrap().snapshot().into_iter().next().unwrap().window_id;
        mgr.select(&id).expect("select");
        let mut minimized = RawWindow::test_window(100, 111, "App");
        minimized.minimized = true;
        provider.set_windows(vec![minimized]);
        mgr.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Minimized, at_ms: 1 });
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Minimized);
        provider.set_windows(vec![RawWindow::test_window(100, 111, "App")]);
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

    // -- Fase 07.2 ----------------------------------------------------------

    #[test]
    fn select_rejects_recreated_process_with_same_hwnd_and_pid() {
        // Fase 07.2 (item 5): mesmo HWND e PID, horário de criação do
        // processo diferente na releitura → `select` rejeitado. Sem a
        // correção, a validação usava o horário ANTIGO (sobrescrito antes
        // de construir a identidade atual) e aceitava o processo recriado.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        let mut recreated = RawWindow::test_window(100, 111, "App");
        recreated.process_start_time = 2_000_000;
        provider.set_windows(vec![recreated]);
        let err = mgr.select(&id).expect_err("select deve rejeitar o processo recriado");
        assert_eq!(err.kind, WindowErrorKind::IdentityMismatch);
        assert!(mgr.tracker.lock().unwrap().selected().is_none());
    }

    #[test]
    fn concurrent_discoveries_discard_stale_snapshot_and_monitors() {
        // Fase 07.2 (item 7): duas descobertas concorrentes — o snapshot
        // antigo é descartado integralmente, inclusive os monitores: os
        // dados recentes são preservados e a revisão aumenta uma só vez.
        let provider = Arc::new(MockWindowProvider::new(vec![]));
        provider.set_enumerate_script(vec![
            (vec![RawWindow::test_window(100, 111, "Antiga")], Duration::from_millis(2500)),
            (vec![RawWindow::test_window(200, 222, "Nova")], Duration::from_millis(0)),
        ]);
        let monitor_provider = MockMonitorProvider::dual_different_dpi();
        let dual = monitor_provider.monitors.clone();
        let single = vec![dual[0].clone()];
        monitor_provider.set_script(vec![single, dual.clone()]);
        let mgr = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(monitor_provider),
            Box::new(NoopHook),
        ));
        std::thread::scope(|s| {
            let first = Arc::clone(&mgr);
            let t1 = s.spawn(move || first.list_windows(WindowFilter::default()));
            // Espera a primeira descoberta entrar na enumeração (lenta)
            // antes de iniciar a segunda — a ordem de início é
            // determinística: a primeira é a antiga (seq menor).
            let deadline = Instant::now() + Duration::from_secs(5);
            while provider.enumerate_calls() < 1 {
                if Instant::now() > deadline {
                    panic!("a primeira descoberta não iniciou a enumeração");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let second = Arc::clone(&mgr);
            let t2 = s.spawn(move || second.list_windows(WindowFilter::default()));
            t1.join().expect("primeira descoberta").expect("list");
            t2.join().expect("segunda descoberta").expect("list");
        });
        // Só a descoberta mais recente aplicou: inventário e monitores
        // são os dela, e a revisão aumentou uma única vez.
        let snapshot = mgr.registry.lock().unwrap().snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].title, "Nova");
        let monitors = mgr.monitors.lock().unwrap().monitors().to_vec();
        assert_eq!(monitors, dual);
        assert_eq!(mgr.revision(), 1);
    }

    #[test]
    fn deselect_during_native_read_discards_stale_result() {
        // Fase 07.2 (item 8): deseleção durante a leitura nativa — o
        // resultado antigo é descartado: o cache não é atualizado.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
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
        provider.set_read_delay(Duration::from_millis(300));
        let mgr_clone = Arc::clone(&mgr);
        let handle = std::thread::spawn(move || {
            mgr_clone.apply_hook_event(NativeWindowEvent {
                hwnd: 100,
                kind: HookEvent::LocationChanged,
                at_ms: 1,
            });
        });
        std::thread::sleep(Duration::from_millis(100));
        mgr.deselect().expect("deselect");
        handle.join().expect("thread de refresh");
        let geo = mgr.get_geometry(&id).expect("geometry");
        assert_eq!((geo.window_bounds.x, geo.window_bounds.y), (100, 100));
        assert!(mgr.tracker.lock().unwrap().selected().is_none());
    }

    #[test]
    fn new_selection_during_native_read_is_preserved() {
        // Fase 07.2 (item 8): nova seleção durante a leitura anterior — a
        // seleção atual é preservada, mesmo com a janela antiga encerrada
        // (sem a correção, a releitura marcaria a nova seleção como LOST).
        let provider = Arc::new(MockWindowProvider::new(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let ids: Vec<String> =
            mgr.registry.lock().unwrap().snapshot().into_iter().map(|w| w.window_id).collect();
        let (id_a, id_b) = (ids[0].clone(), ids[1].clone());
        mgr.select(&id_a).expect("select A");
        provider.set_read_delay(Duration::from_millis(300));
        let mgr_clone = Arc::clone(&mgr);
        let handle = std::thread::spawn(move || {
            mgr_clone.apply_hook_event(NativeWindowEvent {
                hwnd: 100,
                kind: HookEvent::LocationChanged,
                at_ms: 1,
            });
        });
        std::thread::sleep(Duration::from_millis(100));
        // Durante a leitura, a janela A é encerrada e outra seleção é feita.
        provider.set_windows(vec![RawWindow::test_window(200, 222, "App B")]);
        provider.set_read_delay(Duration::ZERO);
        mgr.deselect().expect("deselect");
        mgr.select(&id_b).expect("select B");
        handle.join().expect("thread de refresh");
        let current = mgr.get_selected().expect("get_selected").expect("selecionada");
        assert_eq!(current.window.hwnd, 200);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn filtered_list_emits_canonical_inventory_event() {
        // Fase 07.2 (item 9): o evento global `InventoryChanged` carrega o
        // inventário canônico completo; só a resposta IPC carrega a
        // projeção filtrada.
        let mgr = manager_with(vec![
            RawWindow::test_window(100, 111, "Visual Studio Code"),
            RawWindow::test_window(200, 222, "Bloco de Notas"),
        ]);
        let filtered = mgr
            .list_windows(WindowFilter { query: Some("code".to_string()), ..Default::default() })
            .expect("list");
        assert_eq!(filtered.total, 1);
        let emitted = mgr.coalescer.lock().unwrap().emitted();
        let inventory = emitted
            .iter()
            .find(|p| p.event == WindowEventKind::InventoryChanged)
            .expect("evento de inventário");
        let windows = inventory.windows.as_ref().expect("payload com inventário");
        assert_eq!(windows.len(), 2);
        assert!(windows.iter().any(|w| w.title == "Visual Studio Code"));
        assert!(windows.iter().any(|w| w.title == "Bloco de Notas"));
    }

    #[test]
    fn list_windows_suspended_does_no_discovery() {
        // Fase 07.2 (item 9): sob suspensão, `list_windows` devolve o
        // cache — nenhuma descoberta opcional, como `refresh` já fazia.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(provider.enumerate_calls(), 1);
        mgr.apply_operational_profile("Balanced", true);
        let listed = mgr
            .list_windows(WindowFilter { query: Some("app".to_string()), ..Default::default() })
            .expect("list");
        assert_eq!(provider.enumerate_calls(), 1);
        assert_eq!(listed.total, 1);
        // Uma janela nova no provedor NÃO aparece: nenhuma enumeração ocorreu.
        provider.set_windows(vec![
            RawWindow::test_window(100, 111, "App"),
            RawWindow::test_window(200, 222, "Outra"),
        ]);
        let listed = mgr.list_windows(WindowFilter::default()).expect("list");
        assert_eq!(provider.enumerate_calls(), 1);
        assert_eq!(listed.total, 1);
    }

    #[test]
    fn hook_start_failure_leaves_no_receiver() {
        // Fase 07.2 (item 10): falha de inicialização do hook não deixa
        // `hook_rx` setado — recursos parcialmente criados são liberados
        // (o erro é registrado, sem receptor órfão).
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        assert!(mgr.hook_rx.lock().unwrap().is_none());
        assert!(!mgr.recent_errors.lock().unwrap().is_empty());
    }

    /// Hook de teste com encerramento solicitado, não confirmado (item 10).
    struct StoppingHook;

    impl NativeHook for StoppingHook {
        fn start(&mut self, _sender: SyncSender<NativeWindowEvent>) -> WindowResult<()> {
            Ok(())
        }

        fn stop(&mut self) -> WindowResult<()> {
            Err(WindowError::hook_failed("encerramento não confirmado (simulado)."))
        }

        fn is_active(&self) -> bool {
            false
        }

        fn shutdown_state(&self) -> &'static str {
            "stopping"
        }
    }

    #[test]
    fn status_reports_hook_shutdown_state() {
        // Fase 07.2 (item 10): o status diferencia encerramento solicitado
        // ("stopping") de encerramento confirmado ("idle").
        let idle = manager_with(vec![]);
        assert_eq!(idle.status().hook_shutdown_state, "idle");
        let stopping = Arc::new(WindowManager::with_providers(
            Arc::new(MockWindowProvider::new(vec![])),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(StoppingHook),
        ));
        assert_eq!(stopping.status().hook_shutdown_state, "stopping");
    }

    #[test]
    fn select_visible_window_without_usable_geometry_is_unavailable() {
        // Fase 07.2 (item 11): janela visível, mas sem área utilizável →
        // UNAVAILABLE já na seleção inicial.
        let mut raw = RawWindow::test_window(100, 111, "App");
        raw.outer_right = 100;
        raw.outer_bottom = 100;
        raw.client_right = 100;
        raw.client_bottom = 100;
        let mgr = manager_with(vec![raw]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        let sel = mgr.select(&id).expect("select");
        assert_eq!(sel.state, WindowTrackingState::Unavailable);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Unavailable);
    }

    #[test]
    fn reconciliation_reclassifies_to_unavailable() {
        // Fase 07.2 (item 11): na reconciliação, a janela que perde a área
        // utilizável é reclassificada para UNAVAILABLE (com transição).
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
        let mut zero = RawWindow::test_window(100, 111, "App");
        zero.outer_right = 100;
        zero.outer_bottom = 100;
        zero.client_right = 100;
        zero.client_bottom = 100;
        provider.set_windows(vec![zero]);
        mgr.tick();
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Unavailable);
        assert!(mgr
            .tracker
            .lock()
            .unwrap()
            .history()
            .iter()
            .any(|t| t.to == WindowTrackingState::Unavailable));
    }

    #[test]
    fn reconciliation_without_changes_emits_no_redundant_transition() {
        // Fase 07.2 (item 11): reconciliação sem alterações não gera
        // transição nem evento redundante.
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let history_len = mgr.tracker.lock().unwrap().history().len();
        let revision = mgr.revision();
        mgr.tick();
        assert_eq!(mgr.tracker.lock().unwrap().history().len(), history_len);
        assert_eq!(mgr.revision(), revision);
    }

    // -- Fase 08 (item 4: ressalvas da 07.2) ---------------------------------

    #[test]
    fn stale_refresh_applies_nothing_after_new_selection() {
        // Item 4.1 (crítica): a verificação final e a aplicação de uma
        // releitura ocorrem sob a MESMA proteção. Uma releitura lenta da
        // janela A, com geometria alterada no nativo, NÃO pode aplicar
        // nada depois que a seleção mudou para B — nem atualizar o
        // inventário de A, nem reclassificar o tracker (que agora é de B).
        let provider = Arc::new(MockWindowProvider::new(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let ids: Vec<String> =
            mgr.registry.lock().unwrap().snapshot().into_iter().map(|w| w.window_id).collect();
        let (id_a, id_b) = (ids[0].clone(), ids[1].clone());
        mgr.select(&id_a).expect("select A");
        // A se move no nativo durante a releitura lenta.
        let mut moved = RawWindow::test_window(100, 111, "App A");
        moved.outer_left = 300;
        moved.outer_top = 200;
        moved.outer_right = 1100;
        moved.outer_bottom = 800;
        moved.client_left = 300;
        moved.client_top = 230;
        moved.client_right = 1100;
        moved.client_bottom = 800;
        provider.set_windows(vec![moved, RawWindow::test_window(200, 222, "App B")]);
        provider.set_read_delay(Duration::from_millis(300));
        let mgr_clone = Arc::clone(&mgr);
        let handle = std::thread::spawn(move || {
            mgr_clone.apply_hook_event(NativeWindowEvent {
                hwnd: 100,
                kind: HookEvent::LocationChanged,
                at_ms: 1,
            });
        });
        std::thread::sleep(Duration::from_millis(100));
        // Nova seleção durante a leitura: a releitura lenta de A termina
        // depois e precisa ser descartada INTEGRALMENTE.
        provider.set_read_delay(Duration::ZERO);
        mgr.select(&id_b).expect("select B");
        handle.join().expect("thread de refresh");
        let current = mgr.get_selected().expect("get_selected").expect("selecionada");
        assert_eq!(current.window.hwnd, 200);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
        // A geometria antiga de A não foi aplicada (o inventário de A
        // continua com a geometria anterior à releitura descartada).
        let geo_a = mgr.get_geometry(&id_a).expect("geometry A");
        assert_eq!((geo_a.window_bounds.x, geo_a.window_bounds.y), (100, 100));
        // B não foi tocado pela releitura de A.
        let geo_b = mgr.get_geometry(&id_b).expect("geometry B");
        assert_eq!((geo_b.window_bounds.x, geo_b.window_bounds.y), (100, 100));
    }

    #[test]
    fn select_rejects_when_registry_changes_during_native_read() {
        // Item 4.2 (alta): revalidação do registro imediatamente antes de
        // confirmar a seleção. Se o registro muda durante a leitura nativa
        // (a janela some do inventário), a seleção é rejeitada — nunca
        // confirmada com a entrada antiga.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        provider.set_read_delay(Duration::from_millis(300));
        let mgr_clone = Arc::clone(&mgr);
        let id_clone = id.clone();
        let handle =
            std::thread::spawn(move || mgr_clone.select(&id_clone));
        std::thread::sleep(Duration::from_millis(100));
        // O inventário muda durante a leitura nativa do `select`.
        mgr.registry.lock().unwrap().clear();
        let result = handle.join().expect("thread de select");
        assert!(result.is_err(), "select confirmado com registro alterado: {result:?}");
        assert!(mgr.tracker.lock().unwrap().selected().is_none());
    }

    #[test]
    fn cached_list_revision_matches_snapshot() {
        // Item 4.3 (alta): em caminhos de cache, snapshot e revisão são
        // lidos sob o mesmo bloqueio do registro — a resposta nunca carrega
        // uma revisão de um inventário diferente do snapshot. A seleção
        // (que incrementa a revisão do manager sem mudar o inventário) não
        // desalinha o par.
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        mgr.apply_operational_profile("Balanced", true);
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let listed = mgr.list_windows(WindowFilter::default()).expect("cached list");
        let snapshot = mgr.registry.lock().unwrap().snapshot();
        assert_eq!(listed.revision, mgr.revision());
        assert_eq!(
            listed.windows.iter().map(|w| w.window_id.clone()).collect::<Vec<_>>(),
            snapshot.iter().map(|w| w.window_id.clone()).collect::<Vec<_>>()
        );
        // Segunda leitura de cache: revisão nunca regride.
        let listed2 = mgr.list_windows(WindowFilter::default()).expect("cached list 2");
        assert!(listed2.revision >= listed.revision);
    }

    #[test]
    fn selected_source_snapshot_is_atomic_across_selection_change() {
        // Fase 08.3 (item 8/15): o snapshot da origem autorizada é
        // CONSISTENTE — janela e geração da seleção lidas sob a mesma
        // proteção. Uma troca de seleção muda AMBOS juntos: nunca uma
        // janela antiga associada à geração da seleção nova.
        let mgr = manager_with(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]);
        mgr.list_windows(WindowFilter::default()).expect("list");
        // Sem seleção: sem snapshot.
        assert!(mgr.selected_source_snapshot().expect("snapshot").is_none());
        let id_a = first_window_id(&mgr);
        mgr.select(&id_a).expect("select A");
        let snap_a = mgr.selected_source_snapshot().expect("snapshot").expect("snapshot A");
        assert_eq!(snap_a.window_id, id_a);
        assert_eq!(snap_a.hwnd, 100);
        assert_eq!(snap_a.pid, 111);
        assert_eq!((snap_a.width, snap_a.height), (800, 600));
        assert_eq!(snap_a.state, WindowTrackingState::Tracking);
        assert_eq!(snap_a.process_name.as_deref(), Some("test-app.exe"));
        let gen_a = snap_a.selection_generation;
        // Troca de seleção: janela E geração mudam juntas no snapshot.
        let ids: Vec<String> = mgr
            .registry
            .lock()
            .unwrap()
            .snapshot()
            .into_iter()
            .map(|w| w.window_id)
            .collect();
        let id_b = ids.into_iter().find(|id| *id != id_a).expect("id B");
        mgr.select(&id_b).expect("select B");
        let snap_b = mgr.selected_source_snapshot().expect("snapshot").expect("snapshot B");
        assert_eq!(snap_b.window_id, id_b);
        assert_eq!(snap_b.hwnd, 200);
        assert_ne!(snap_b.selection_generation, gen_a);
        assert_eq!(snap_b.selection_generation, mgr.selection_generation());
        // Deseleção: sem snapshot.
        mgr.deselect().expect("deselect");
        assert!(mgr.selected_source_snapshot().expect("snapshot").is_none());
    }

    #[test]
    fn revalidate_selected_native_detects_closed_window() {
        // Fase 08.5 (item 9): a janela some no Windows depois da
        // seleção, sem nova descoberta — o snapshot interno ainda a
        // conhece, mas a releitura nativa detecta o encerramento e
        // invalida a seleção.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        assert!(mgr.selected_source_snapshot().expect("snapshot").is_some());
        provider.set_windows(vec![]);
        // Sem descoberta, o snapshot interno ainda conhece a janela.
        assert!(mgr.selected_source_snapshot().expect("snapshot").is_some());
        // A revalidação nativa relê o Windows: janela encerrada.
        assert!(mgr.revalidate_selected_native().expect("revalidação").is_none());
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Lost);
    }

    #[test]
    fn revalidate_selected_native_detects_recreated_process() {
        // Fase 08.5 (item 9): processo recriado com o mesmo HWND (PID
        // diferente) depois da seleção — a releitura nativa detecta a
        // identidade alterada e invalida a seleção.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let mut recreated = RawWindow::test_window(100, 222, "App");
        recreated.process_start_time = 2_000_000;
        provider.set_windows(vec![recreated]);
        assert!(mgr.revalidate_selected_native().expect("revalidação").is_none());
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Lost);
    }

    #[test]
    fn revalidate_selected_native_keeps_valid_selection() {
        // Fase 08.5 (item 9): janela válida e inalterada — a releitura
        // nativa confirma a seleção e o snapshot continua consistente.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = manager_with_provider(provider.clone());
        mgr.list_windows(WindowFilter::default()).expect("list");
        let id = first_window_id(&mgr);
        mgr.select(&id).expect("select");
        let snapshot = mgr.revalidate_selected_native().expect("revalidação").expect("snapshot");
        assert_eq!(snapshot.window_id, id);
        assert_eq!(snapshot.hwnd, 100);
        assert_eq!(snapshot.pid, 111);
        assert_eq!(mgr.tracker.lock().unwrap().state(), WindowTrackingState::Tracking);
    }
}
