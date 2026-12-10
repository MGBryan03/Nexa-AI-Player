//! Coordenação geral do Overlay — Fase 09 (§5, §9–§13, §16, §17, §19,
//! §20, §24).
//!
//! O `OverlayManager` coordena sessão, janela, posição, dados, scheduler,
//! recursos e eventos — e NÃO reconstrói os motores existentes: consome
//! snapshots e eventos autorizados do Window Manager, do Capture Manager
//! e do Backend Bridge. Sem acesso a pixels (`latest_frame_for_consumer`,
//! Frame Buffer e Vision Manager não são tocados — o Vision Manager
//! permanece desabilitado por padrão), sem controle de mouse/teclado
//! externo, sem automação, sem injeção e sem leitura de memória externa
//! (§23).
//!
//! Concorrência: todas as mutações passam por um único `Mutex`
//! (`OverlayInner`); eventos são coletados sob o bloqueio e emitidos
//! depois dele — mesmo padrão do Capture Manager. Dois `start`
//! simultâneos resultam em UMA única sessão (§24): o segundo devolve a
//! sessão vigente quando a origem é a mesma, e é rejeitado quando a
//! origem difere (sem transferência silenciosa, §10.1).

use super::overlay_config::OverlayConfigStore;
use super::overlay_data::{LiveOverlaySources, OverlayDataAggregator, OverlaySources};
use super::overlay_errors::{OverlayError, OverlayResult};
#[cfg(test)]
use super::overlay_errors::OverlayErrorKind;
use super::overlay_events::{OverlayEventSink, TauriOverlayEventSink};
#[cfg(test)]
use super::overlay_events::NullEventSink;
use super::overlay_layout::size_for_mode;
use super::overlay_position::{
    compute_position_physical, monitor_for_id, validate_applied_position, PhysicalRect, WorkArea,
};
use super::overlay_resource::{policy_for_pressure, OverlayResourceController, OverlayResourcePolicy};
use super::overlay_scheduler::OverlayScheduler;
use super::overlay_state::can_transition;
use super::overlay_types::{
    OverlayCapabilities, OverlayConfig, OverlayDiagnostics, OverlayEventKind,
    OverlayEventPayload, OverlayGeometry, OverlayMode, OverlayPosition, OverlaySession,
    OverlaySessionKind, OverlaySnapshot, OverlaySourceEvent, OverlayState, OverlayStatus,
    OverlayTransition, OVERLAY_CONTRACT_VERSION,
};
use super::overlay_validator::{
    capture_binding_matches, event_belongs_to_session, revalidate_session_source, validate_config,
    validate_start,
};
use super::overlay_window::{OverlayWindowBackend, OverlayWindowSpec, TauriOverlayWindowBackend};
use crate::backend_bridge::BackendBridge;
use crate::capture::capture_types::{CaptureProfile, CaptureState};
use crate::capture::{CaptureManager, ResourcePressure};
use super::overlay_types::OverlayAuthorizationIdentity;
use crate::windows::window_types::{format_rfc3339, AuthorizedSourceSnapshot, MonitorInfo};
use crate::windows::WindowManager;
use crate::windows::window_geometry::{logical_size_to_physical, physical_to_logical};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// Prazo do join da thread de fundo no encerramento (§19, Fase 09.1 —
/// mesmo padrão do Capture Manager, `SHUTDOWN_JOIN_TIMEOUT_SECS`).
const SHUTDOWN_JOIN_TIMEOUT_SECS: u64 = 5;

/// Prazo para adquirir o bloqueio interno durante o encerramento
/// (§19.1, Fase 09.1.1): o `shutdown()` nunca espera o bloqueio
/// indefinidamente — mesmo prazo do intervalo de nova tentativa do
/// `main.rs` (500 ms).
const SHUTDOWN_LOCK_TIMEOUT_MS: u64 = 500;

/// Estado do encerramento do overlay (§19.1). `StopTimeout` mantém o
/// handle da thread de fundo para nova tentativa — nunca é registrado
/// como limpo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayShutdownState {
    Running,
    Stopping,
    Stopped,
    StopTimeout,
    StopFailed,
}

impl OverlayShutdownState {
    pub fn as_str(self) -> &'static str {
        match self {
            OverlayShutdownState::Running => "running",
            OverlayShutdownState::Stopping => "stopping",
            OverlayShutdownState::Stopped => "stopped",
            OverlayShutdownState::StopTimeout => "stop_timeout",
            OverlayShutdownState::StopFailed => "stop_failed",
        }
    }
}

/// Contador global de sessões (identificadores únicos, mesmo padrão da
/// Fase 08: `ovl-<millis>-<contador>`).
static OVERLAY_SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Gera um identificador único de sessão de overlay.
pub fn new_overlay_session_id() -> String {
    let millis = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let counter = OVERLAY_SESSION_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("ovl-{millis}-{counter}")
}

/// Nome da pressão operacional como string SCREAMING (contrato §13).
pub fn pressure_name(pressure: ResourcePressure) -> &'static str {
    match pressure {
        ResourcePressure::Normal => "NORMAL",
        ResourcePressure::Constrained => "CONSTRAINED",
        ResourcePressure::Degraded => "DEGRADED",
        ResourcePressure::Critical => "CRITICAL",
        ResourcePressure::Recovering => "RECOVERING",
        ResourcePressure::Initializing => "INITIALIZING",
        ResourcePressure::Paused => "PAUSED",
        ResourcePressure::Error => "ERROR",
    }
}

fn now_str() -> String {
    format_rfc3339(SystemTime::now())
}

/// Estado interno do manager (protegido por um único `Mutex`).
#[derive(Debug)]
struct OverlayInner {
    state: OverlayState,
    session: Option<OverlaySession>,
    /// Geração da próxima sessão (monotônica; nunca reutilizada).
    next_generation: u64,
    config: OverlayConfigStore,
    geometry: OverlayGeometry,
    resource: OverlayResourceController,
    scheduler: OverlayScheduler,
    /// Último snapshot construído (para `overlay_get_snapshot` e idade).
    last_snapshot: Option<OverlaySnapshot>,
    last_snapshot_at: Option<Instant>,
    snapshot_sequence: u64,
    manual_hidden: bool,
    window_created: bool,
    /// Último estado conhecido da origem (para detectar mudanças no tick).
    last_source_state: Option<WindowTrackingStateAlias>,
    last_source_monitor_id: Option<String>,
    last_source_width: u32,
    last_source_height: u32,
    last_source_dpi: u32,
    /// Última origem conhecida: posição da janela e da área cliente em
    /// coordenadas físicas da tela (§10) e se a origem está em primeiro
    /// plano (§12 — `always_on_top` condicionado a ela).
    last_source_x: i32,
    last_source_y: i32,
    last_source_client_x: i32,
    last_source_client_y: i32,
    last_source_focused: bool,
    /// `true` quando a última posição aplicada foi confirmada pela
    /// leitura real da janela (§11); `false` quando a leitura não estava
    /// disponível ou divergiu do solicitado.
    geometry_validated: bool,
    last_capture_session_id: Option<String>,
    pressure: ResourcePressure,
    telemetry_unavailable: bool,
    backend_connected: bool,
    capture_paused: bool,
    revision: u64,
    transition_history: VecDeque<OverlayTransition>,
    recent_errors: Vec<String>,
    last_error: Option<String>,
    discarded_events: u64,
    restarts: u64,
    sessions_started: u64,
}

// Alias local para não importar o enum no cabeçalho do struct duas vezes.
type WindowTrackingStateAlias = crate::windows::window_types::WindowTrackingState;

impl OverlayInner {
    fn new() -> Self {
        Self {
            state: OverlayState::Idle,
            session: None,
            next_generation: 1,
            config: OverlayConfigStore::default(),
            geometry: OverlayGeometry::default(),
            resource: OverlayResourceController::new(),
            scheduler: OverlayScheduler::new(),
            last_snapshot: None,
            last_snapshot_at: None,
            snapshot_sequence: 0,
            manual_hidden: false,
            window_created: false,
            last_source_state: None,
            last_source_monitor_id: None,
            last_source_width: 0,
            last_source_height: 0,
            last_source_dpi: 0,
            last_source_x: 0,
            last_source_y: 0,
            last_source_client_x: 0,
            last_source_client_y: 0,
            last_source_focused: false,
            geometry_validated: false,
            last_capture_session_id: None,
            pressure: ResourcePressure::Normal,
            telemetry_unavailable: false,
            backend_connected: false,
            capture_paused: false,
            revision: 0,
            transition_history: VecDeque::new(),
            recent_errors: Vec::new(),
            last_error: None,
            discarded_events: 0,
            restarts: 0,
            sessions_started: 0,
        }
    }
}

/// Gerenciador do overlay (Fase 09).
#[derive(Debug)]
pub struct OverlayManager {
    inner: Mutex<OverlayInner>,
    sources: Arc<dyn OverlaySources>,
    window_backend: Arc<dyn OverlayWindowBackend>,
    events: Arc<dyn OverlayEventSink>,
    prefs_path: Mutex<Option<std::path::PathBuf>>,
    stopping: AtomicBool,
    background_thread: Mutex<Option<JoinHandle<()>>>,
    /// Estado do encerramento (§19.1, Fase 09.1): fora do `OverlayInner`
    /// para que o diagnóstico o leia mesmo com o bloqueio tomado — o
    /// mesmo padrão do `ShutdownState` do Capture Manager.
    shutdown_state: Mutex<OverlayShutdownState>,
    /// Quantas vezes o join da thread de fundo atingiu o timeout.
    shutdown_timeouts: AtomicU64,
}

impl OverlayManager {
    /// Construtor de produção: fontes vivas + backend Tauri + sink Tauri.
    pub fn new_live(
        windows: Arc<WindowManager>,
        capture: Arc<CaptureManager>,
        bridge: Option<Arc<BackendBridge>>,
        app: tauri::AppHandle,
    ) -> Self {
        let sources: Arc<dyn OverlaySources> =
            Arc::new(LiveOverlaySources::new(windows, capture, bridge));
        Self {
            inner: Mutex::new(OverlayInner::new()),
            sources,
            window_backend: Arc::new(TauriOverlayWindowBackend::new(app.clone())),
            events: Arc::new(TauriOverlayEventSink::new(app)),
            prefs_path: Mutex::new(None),
            stopping: AtomicBool::new(false),
            background_thread: Mutex::new(None),
            shutdown_state: Mutex::new(OverlayShutdownState::Running),
            shutdown_timeouts: AtomicU64::new(0),
        }
    }

    /// Construtor com backends injetados (testes com provedores
    /// simulados, §26.3).
    pub fn with_backends(
        sources: Arc<dyn OverlaySources>,
        window_backend: Arc<dyn OverlayWindowBackend>,
        events: Arc<dyn OverlayEventSink>,
    ) -> Self {
        Self {
            inner: Mutex::new(OverlayInner::new()),
            sources,
            window_backend,
            events,
            prefs_path: Mutex::new(None),
            stopping: AtomicBool::new(false),
            background_thread: Mutex::new(None),
            shutdown_state: Mutex::new(OverlayShutdownState::Running),
            shutdown_timeouts: AtomicU64::new(0),
        }
    }

    /// Construtor mínimo para testes que não precisam de janela/eventos.
    #[cfg(test)]
    pub fn with_mock_sources(sources: Arc<dyn OverlaySources>) -> Self {
        Self::with_backends(
            sources,
            Arc::new(super::overlay_window::MockOverlayWindowBackend::new()),
            Arc::new(NullEventSink),
        )
    }

    /// Caminho do arquivo de preferências (`configurations/overlay.json`).
    /// Sem caminho, a configuração vive só em memória.
    pub fn set_prefs_path(&self, path: std::path::PathBuf) {
        if let Ok(mut slot) = self.prefs_path.lock() {
            *slot = Some(path);
        }
    }

    /// Carrega as preferências persistidas (só visuais) no store.
    pub fn load_prefs(&self) {
        let path = match self.prefs_path.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        if let Some(path) = path {
            let (store, warning) = OverlayConfigStore::load_from(&path);
            if let Ok(mut inner) = self.inner.lock() {
                inner.config = store;
                if let Some(warning) = warning {
                    Self::record_error_locked(&mut inner, warning);
                }
            }
        }
    }

    fn lock_inner(&self) -> OverlayResult<MutexGuard<'_, OverlayInner>> {
        self.inner.lock().map_err(|_| OverlayError::internal("Estado do overlay indisponível."))
    }

    /// Aquisição do bloqueio interno com prazo (§19.1, Fase 09.1.1):
    /// o encerramento nunca pode travar esperando o bloqueio. O
    /// `Mutex` padrão não é reentrante — um `lock()` bloqueante aqui
    /// travaria para sempre se o chamador já segurasse o bloqueio,
    /// que é exatamente o que o teste
    /// `shutdown_with_blocked_thread_is_bounded` faz (segura o
    /// bloqueio e chama `shutdown()` na mesma thread). Se o prazo
    /// vencer, a limpeza fica para a próxima chamada de `shutdown()`.
    fn lock_inner_timeout(&self, timeout: Duration) -> OverlayResult<MutexGuard<'_, OverlayInner>> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.inner.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    return Err(OverlayError::internal("Estado do overlay indisponível."))
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return Err(OverlayError::internal(
                            "Estado do overlay ocupado durante o encerramento.",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn record_error_locked(inner: &mut OverlayInner, message: String) {
        inner.last_error = Some(message.clone());
        inner.recent_errors.push(message);
        if inner.recent_errors.len() > super::overlay_types::MAX_OVERLAY_RECENT_ERRORS {
            inner.recent_errors.remove(0);
        }
    }

    /// Registra um erro de operação de janela sem inundar
    /// `recent_errors`: erros repetidos (ex.: todo tick de 50 ms)
    /// só entram quando a mensagem muda (§19 — não ignorar
    /// silenciosamente, mas também não registrar em loop).
    fn note_window_error_locked(inner: &mut OverlayInner, context: &str, err: &OverlayError) {
        let message = format!("{context}: {}", err.message);
        if inner.last_error.as_deref() == Some(message.as_str()) {
            return;
        }
        Self::record_error_locked(inner, message);
    }

    /// Avança a revisão oficial do Rust (§18): UM contador monotônico
    /// (`inner.revision`) para transições de estado e mudanças de
    /// configuração/posição — o frontend nunca incrementa revisão
    /// localmente; ele só descarta payloads com revisão menor que a
    /// vigente.
    fn bump_revision_locked(inner: &mut OverlayInner) {
        inner.revision += 1;
    }

    /// Destrói a janela e libera a reserva, preservando a referência em
    /// caso de falha (§19): o handle NÃO é descartado antes de confirmar
    /// o sucesso — `window_created` continua `true` e a sessão é
    /// preservada, para nova tentativa.
    fn destroy_window_locked(
        &self,
        inner: &mut OverlayInner,
        context: &str,
    ) -> OverlayResult<()> {
        match self.window_backend.destroy() {
            Ok(()) => {
                inner.window_created = false;
                inner.resource.release();
                Ok(())
            }
            Err(err) => {
                Self::note_window_error_locked(inner, context, &err);
                Err(err)
            }
        }
    }

    /// Aplica modo + foco + click-through + `always_on_top` à janela
    /// (§12): informativo = `set_focusable(false)` +
    /// `set_ignore_cursor_events(true)`; interativo = o inverso.
    /// `always_on_top` é condicionado à origem em primeiro plano
    /// (`last_source_focused`) — nunca incondicional.
    fn apply_mode_to_window_locked(&self, inner: &mut OverlayInner) {
        let interactive = inner.config.effective.mode == OverlayMode::Interactive;
        if let Err(err) = self.window_backend.set_focusable(interactive) {
            Self::note_window_error_locked(inner, "foco da janela", &err);
        }
        if let Err(err) = self.window_backend.set_ignore_cursor_events(!interactive) {
            Self::note_window_error_locked(inner, "click-through da janela", &err);
        }
        if let Err(err) = self.window_backend.set_always_on_top(inner.last_source_focused) {
            Self::note_window_error_locked(inner, "always-on-top da janela", &err);
        }
    }

    /// A restauração automática (tick/evento) está bloqueada quando há
    /// ocultação manual, pressão crítica/erro ou atualizações pausadas
    /// (§14, §17.1). A exibição EXPLÍCITA (`show()`) só é bloqueada por
    /// pressão crítica/erro — a pausa não impede um `show()` manual.
    fn restore_blocked_locked(inner: &OverlayInner) -> Option<&'static str> {
        if inner.manual_hidden {
            return Some("ocultação manual");
        }
        match inner.pressure {
            ResourcePressure::Critical => Some("pressão crítica"),
            ResourcePressure::Error => Some("pressão de erro"),
            ResourcePressure::Paused => Some("atualizações pausadas"),
            _ => None,
        }
    }

    /// Valida a posição real da janela contra a posição solicitada
    /// (§11): lê a posição física real do backend e compara com a
    /// posição física derivada de `inner.geometry`. Em divergência,
    /// corrige a geometria armazenada para a posição real e marca
    /// `geometry_validated = false`; sem leitura disponível, não
    /// afirma validação.
    fn validate_position_locked(&self, inner: &mut OverlayInner) {
        let Some((real_x, real_y)) = self.window_backend.real_position_physical() else {
            inner.geometry_validated = false;
            return;
        };
        let (req_x, req_y, _, _) = super::overlay_position::geometry_to_physical(&inner.geometry);
        if validate_applied_position((req_x, req_y), (real_x, real_y), 1) {
            inner.geometry_validated = true;
        } else {
            inner.geometry_validated = false;
            let dpi = inner.geometry.dpi;
            inner.geometry.x = physical_to_logical(real_x, dpi);
            inner.geometry.y = physical_to_logical(real_y, dpi);
            Self::record_error_locked(
                inner,
                format!(
                    "Posição aplicada divergiu do solicitado (solicitado {req_x},{req_y}; real {real_x},{real_y}): geometria corrigida para a posição real."
                ),
            );
        }
    }

    /// Geometria vigente (para `overlay_get_status` em `main.rs`):
    /// a geometria REAL do manager, nunca fabricada (§19).
    pub fn get_geometry(&self) -> OverlayGeometry {
        self.lock_inner().map(|inner| inner.geometry.clone()).unwrap_or_default()
    }

    /// Estado do encerramento (§19.1).
    pub fn shutdown_state(&self) -> OverlayShutdownState {
        self.shutdown_state.lock().map(|g| *g).unwrap_or(OverlayShutdownState::Running)
    }

    /// Quantas vezes o join da thread de fundo atingiu o timeout (§19.1).
    pub fn shutdown_timeout_count(&self) -> u64 {
        self.shutdown_timeouts.load(Ordering::SeqCst)
    }

    fn set_shutdown_state(&self, state: OverlayShutdownState) {
        if let Ok(mut guard) = self.shutdown_state.lock() {
            *guard = state;
        }
    }

    /// Espera a thread de fundo terminar, com timeout explícito (§19,
    /// mesmo padrão do Capture Manager): verifica `is_finished()` a
    /// cada 10 ms e MANTÉM o handle em caso de timeout, para nova
    /// tentativa — nunca bloqueia indefinidamente.
    fn wait_background_thread(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let finished = self
                .background_thread
                .lock()
                .map(|slot| slot.as_ref().is_none_or(|h| h.is_finished()))
                .unwrap_or(true);
            if finished {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Entrada de eventos do Window Manager no fluxo de produção
    /// (§14): filtra pelo `window_id` da sessão vigente — eventos de
    /// outra janela não tocam esta sessão. `SelectionRemoved` é a
    /// exceção: ele diz que a seleção SE AFASTOU da nossa janela, por
    /// isso não precisa nomear a nossa origem.
    pub fn on_window_event(&self, event: OverlaySourceEvent, window_id: &str) {
        if event != OverlaySourceEvent::SelectionRemoved {
            let ours = self
                .lock_inner()
                .ok()
                .and_then(|inner| inner.session.as_ref().map(|s| s.window_id.clone()));
            match ours {
                Some(id) if id == window_id => {}
                _ => return,
            }
        }
        self.on_source_event(event);
    }

    /// Aplica uma transição validada, registra no histórico e coleta o
    /// evento `state-changed` (emitido fora do bloqueio).
    fn transition_locked(
        inner: &mut OverlayInner,
        to: OverlayState,
        reason: &str,
        events: &mut Vec<OverlayEventPayload>,
    ) -> OverlayResult<()> {
        let from = inner.state;
        if from == to {
            return Ok(());
        }
        if !can_transition(from, to) {
            return Err(OverlayError::invalid_state(format!(
                "Transição de overlay inválida: {from:?} -> {to:?}."
            )));
        }
        inner.revision += 1;
        inner.state = to;
        if let Some(session) = inner.session.as_mut() {
            session.state = to;
        }
        inner.transition_history.push_back(OverlayTransition {
            from: Some(from),
            to,
            reason: reason.to_string(),
            at: now_str(),
            session_id: inner.session.as_ref().map(|s| s.session_id.clone()),
            revision: inner.revision,
        });
        if inner.transition_history.len() > super::overlay_types::MAX_OVERLAY_EVENT_HISTORY {
            inner.transition_history.pop_front();
        }
        events.push(Self::event_locked(inner, OverlayEventKind::StateChanged, json!({"from": format!("{from:?}"), "to": format!("{to:?}"), "reason": reason})));
        Ok(())
    }

    fn event_locked(
        inner: &OverlayInner,
        kind: OverlayEventKind,
        detail: serde_json::Value,
    ) -> OverlayEventPayload {
        OverlayEventPayload {
            event: kind,
            session_id: inner.session.as_ref().map(|s| s.session_id.clone()),
            generation: inner.session.as_ref().map(|s| s.generation),
            revision: inner.revision,
            state: Some(inner.state),
            at: now_str(),
            detail,
        }
    }

    fn emit_all(&self, events: Vec<OverlayEventPayload>) {
        for event in events {
            self.events.emit(event);
        }
    }

    /// Status consultável (§19).
    pub fn get_status(&self) -> OverlayStatus {
        match self.lock_inner() {
            Ok(inner) => Self::status_locked(&inner),
            Err(_) => OverlayStatus {
                contract_version: OVERLAY_CONTRACT_VERSION.to_string(),
                state: OverlayState::Error,
                session: None,
                config_requested: OverlayConfig::default(),
                config_effective: OverlayConfig::default(),
                resource_pressure: "ERROR".to_string(),
                telemetry_unavailable: true,
                manual_hidden: false,
                revision: 0,
            },
        }
    }

    fn status_locked(inner: &OverlayInner) -> OverlayStatus {
        OverlayStatus {
            contract_version: OVERLAY_CONTRACT_VERSION.to_string(),
            state: inner.state,
            session: inner.session.clone(),
            config_requested: inner.config.requested.clone(),
            config_effective: inner.config.effective.clone(),
            resource_pressure: pressure_name(inner.pressure).to_string(),
            telemetry_unavailable: inner.telemetry_unavailable || !inner.backend_connected,
            manual_hidden: inner.manual_hidden,
            revision: inner.revision,
        }
    }

    /// Identidade de autorização VIGENTE (integração da Fase 09): o
    /// snapshot leve da sessão ativa, sem pixels. `None` sem sessão ativa
    /// (nunca iniciada, encerrada ou revogada); a ausência já significa
    /// "não autorizado". Só leitura: nunca cria sessão nem ativa nada.
    ///
    /// Fase 09.1 (§13.1): a identidade é REVALIDADA contra a origem no
    /// momento da chamada — não basta existir sessão interna. A origem
    /// tem de ser a mesma janela, com a mesma geração de seleção e o
    /// mesmo `process_start_time`, em estado disponível (`Tracking` ou
    /// `Minimized` — minimizada continua autorizada, só não é exibível;
    /// `Hidden`/`Lost`/`Unavailable`/`Error` revogam). Captura associada
    /// só é exposta quando a sessão é `CaptureBound`.
    pub fn current_authorization_identity(&self) -> Option<OverlayAuthorizationIdentity> {
        let inner = self.lock_inner().ok()?;
        let session = inner.session.clone()?;
        let source = self.sources.selected_source();
        let authorized = match &source {
            Some(snapshot) => {
                snapshot.window_id == session.window_id
                    && snapshot.selection_generation == session.selection_generation
                    && snapshot.process_start_time == session.process_start_time
                    && matches!(
                        snapshot.state,
                        crate::windows::window_types::WindowTrackingState::Tracking
                            | crate::windows::window_types::WindowTrackingState::Minimized
                    )
            }
            None => false,
        };
        Some(OverlayAuthorizationIdentity {
            overlay_session_id: session.session_id.clone(),
            generation: session.generation,
            window_id: session.window_id.clone(),
            selection_generation: session.selection_generation,
            kind: session.kind,
            capture_session_id: session.capture_session_id.clone(),
            capture_session_generation: session.capture_session_generation,
            authorized,
        })
    }

    /// Capacidades (§19).
    pub fn capabilities(&self) -> OverlayCapabilities {
        let supported = cfg!(target_os = "windows");
        OverlayCapabilities {
            supported,
            platform: std::env::consts::OS.to_string(),
            reason: if supported {
                None
            } else {
                Some("Overlay exige o aplicativo desktop no Windows.".to_string())
            },
            modes: vec![OverlayMode::Informative, OverlayMode::Interactive, OverlayMode::Compact],
            max_windows: super::overlay_types::MAX_OVERLAY_WINDOWS,
            max_update_hz: super::overlay_types::MAX_UPDATE_HZ_EXTREME,
        }
    }

    /// Frequência efetiva de atualização (Hz) para a sessão vigente.
    fn effective_hz_locked(&self, inner: &OverlayInner) -> f64 {
        let capture_status = self.sources.capture_status();
        let profile: CaptureProfile = capture_status.config_effective.profile;
        let policy = policy_for_pressure(inner.pressure, inner.telemetry_unavailable, inner.backend_connected);
        OverlayScheduler::effective_hz(profile, inner.config.effective.max_update_hz, policy.max_update_hz)
    }

    /// Resolve o monitor da origem (§11): o monitor da origem, o
    /// principal, ou o primeiro do inventário. `None` quando não há
    /// monitor confiável — nunca inventar geometria (§10.2).
    fn monitor_for_source(&self, source: &AuthorizedSourceSnapshot) -> Option<MonitorInfo> {
        let monitors = self.sources.monitors();
        if let Some(monitor_id) = &source.monitor_id {
            if let Some(monitor) = monitor_for_id(&monitors, monitor_id) {
                return Some(monitor.clone());
            }
        }
        // Monitor da origem desconectado: usa o principal, se houver.
        if let Some(primary) = monitors.iter().find(|m| m.is_primary) {
            return Some(primary.clone());
        }
        monitors.first().cloned()
    }

    /// Resolve a área útil do monitor da origem (§11, §12). `None`
    /// quando não há monitor confiável — o chamador recusa a criação
    /// ou mantém a janela oculta, nunca usa o 1920×1080 inventado.
    fn work_area_for(&self, source: &AuthorizedSourceSnapshot) -> Option<WorkArea> {
        self.monitor_for_source(source).map(|m| WorkArea::from_monitor(&m))
    }

    /// Calcula a geometria a partir da posição configurada e do tamanho
    /// do modo. Incrementa a revisão só quando algo muda (§10).
    ///
    /// Fase 09.1 (§10, §11): sistema único de coordenadas FÍSICO — a
    /// posição é ancorada na área cliente da origem (origem física +
    /// tamanho lógico→físico do modo), contida na área útil do monitor
    /// da origem, e convertida para lógica UMA vez (DPI da origem)
    /// para o contrato com o Tauri/frontend. `None` sem geometria
    /// confiável (sem monitor).
    fn compute_geometry_locked(&self, inner: &OverlayInner, source: &AuthorizedSourceSnapshot) -> Option<OverlayGeometry> {
        let size = size_for_mode(inner.config.effective.mode);
        let monitor = self.monitor_for_source(source)?;
        let area = WorkArea::from_monitor(&monitor);
        let origin = PhysicalRect {
            x: source.client_x,
            y: source.client_y,
            width: source.client_width as i32,
            height: source.client_height as i32,
        };
        let limit = PhysicalRect::work_area_of(&monitor);
        let phys_w = logical_size_to_physical(size.width, source.dpi);
        let phys_h = logical_size_to_physical(size.height, source.dpi);
        let (phys_x, phys_y) = compute_position_physical(
            &inner.config.effective.position,
            phys_w,
            phys_h,
            &origin,
            &limit,
            source.dpi,
        );
        let mut geometry = OverlayGeometry {
            x: physical_to_logical(phys_x, source.dpi),
            y: physical_to_logical(phys_y, source.dpi),
            width: size.width,
            height: size.height,
            monitor_id: area.monitor_id,
            dpi: area.dpi,
            scale_factor: area.scale_factor,
            geometry_revision: inner.geometry.geometry_revision,
        };
        if geometry.x != inner.geometry.x
            || geometry.y != inner.geometry.y
            || geometry.width != inner.geometry.width
            || geometry.height != inner.geometry.height
            || geometry.monitor_id != inner.geometry.monitor_id
            || geometry.dpi != inner.geometry.dpi
        {
            geometry.geometry_revision += 1;
        }
        Some(geometry)
    }

    fn window_spec_locked(inner: &OverlayInner, geometry: &OverlayGeometry) -> OverlayWindowSpec {
        OverlayWindowSpec {
            title: "Nexa AI Player — Overlay".to_string(),
            width: geometry.width,
            height: geometry.height,
            x: geometry.x,
            y: geometry.y,
            // Always-on-top condicionado à origem em primeiro plano
            // (§12, Fase 09.1): quando a origem deixa de estar em
            // primeiro plano, o overlay não permanece sobre outros
            // aplicativos sem relação com a sessão. `last_source_focused`
            // é atualizado no `start` (antes da criação) e no tick.
            always_on_top: inner.last_source_focused,
            // Foco só no modo interativo (§7.1, §8).
            focusable: inner.config.effective.mode == OverlayMode::Interactive,
        }
    }

    /// Limpeza completa após falha de criação da janela (§24, §26):
    /// destrói o que existir, libera a reserva, invalida a sessão. A
    /// falha de destruição é registrada (não ignorada), mas não impede
    /// o estado Error — a janela nunca chegou a ser criada aqui.
    fn cleanup_after_window_failure_locked(
        &self,
        inner: &mut OverlayInner,
        events: &mut Vec<OverlayEventPayload>,
        message: String,
    ) {
        let _ = self.destroy_window_locked(inner, "destruição após falha de criação");
        inner.session = None;
        inner.scheduler.reset();
        Self::record_error_locked(inner, message);
        let _ = Self::transition_locked(inner, OverlayState::Error, "falha de criação da janela", events);
        events.push(Self::event_locked(inner, OverlayEventKind::Error, json!({"reason": "window_creation_failed"})));
    }

    /// Encerra a sessão vigente com limpeza total (§10.1, §24). Assume o
    /// bloqueio já tomado. `revoked` emite `authorization-revoked` antes
    /// de `session-ended`. Falha na destruição (§19): a referência é
    /// preservada, o erro é registrado, o estado vai a Error e a sessão
    /// é MANTIDA — sem `session-ended`, sem descartar dados como se o
    /// encerramento tivesse ocorrido.
    fn end_session_locked(
        &self,
        inner: &mut OverlayInner,
        events: &mut Vec<OverlayEventPayload>,
        reason: &str,
        revoked: bool,
    ) {
        if inner.session.is_none() {
            return;
        }
        if revoked {
            events.push(Self::event_locked(inner, OverlayEventKind::AuthorizationRevoked, json!({"reason": reason})));
        }
        // Encerramento passa por STOPPING quando o estado permite; a
        // partir de VALIDATING/INITIALIZING vai direto a IDLE (nunca
        // houve janela para destruir).
        match inner.state {
            OverlayState::Validating | OverlayState::Initializing => {
                let _ = Self::transition_locked(inner, OverlayState::Idle, reason, events);
            }
            _ => {
                if Self::transition_locked(inner, OverlayState::Stopping, reason, events).is_ok() {
                    match self.destroy_window_locked(inner, "encerramento") {
                        Ok(()) => {
                            let _ = Self::transition_locked(inner, OverlayState::Stopped, reason, events);
                        }
                        Err(_) => {
                            // Destruição falhou: preserva a janela e a
                            // sessão para nova tentativa (§19.1).
                            let _ = Self::transition_locked(inner, OverlayState::Error, "falha ao destruir a janela", events);
                            return;
                        }
                    }
                }
            }
        }
        if inner.state != OverlayState::Stopped && inner.state != OverlayState::Idle {
            match self.destroy_window_locked(inner, "encerramento") {
                Ok(()) => {
                    inner.session = None;
                    inner.scheduler.reset();
                    inner.manual_hidden = false;
                    inner.last_snapshot = None;
                    inner.last_snapshot_at = None;
                    return;
                }
                Err(_) => {
                    let _ = Self::transition_locked(inner, OverlayState::Error, "falha ao destruir a janela", events);
                    return;
                }
            }
        }
        inner.session = None;
        inner.scheduler.reset();
        inner.manual_hidden = false;
        // Dados antigos descartados: o último snapshot não sobrevive ao
        // encerramento (§20 — revogação durante publicação).
        inner.last_snapshot = None;
        inner.last_snapshot_at = None;
        events.push(Self::event_locked(inner, OverlayEventKind::SessionEnded, json!({"reason": reason})));
    }

    /// Inicia uma sessão autorizada (§10, §19: `overlay_start`).
    pub fn start(
        &self,
        window_id: &str,
        authorized: bool,
        config: Option<OverlayConfig>,
    ) -> OverlayResult<OverlaySession> {
        if self.stopping.load(Ordering::SeqCst) {
            return Err(OverlayError::invalid_state("Aplicação em encerramento."));
        }
        let mut inner = self.lock_inner()?;
        // Dois starts simultâneos → uma única sessão (§24): mesma origem
        // devolve a sessão vigente; origem diferente é rejeitada (sem
        // transferência silenciosa, §10.1).
        if let Some(session) = &inner.session {
            if session.window_id == window_id {
                return Ok(session.clone());
            }
            return Err(OverlayError::already_active(&session.session_id));
        }
        if !matches!(inner.state, OverlayState::Idle | OverlayState::Stopped | OverlayState::Error) {
            return Err(OverlayError::invalid_state(format!(
                "Overlay em estado {:?}: encerre a sessão antes de iniciar outra.",
                inner.state
            )));
        }
        // Validação da configuração ANTES de qualquer transição: uma
        // config inválida não pode deixar o manager preso em VALIDATING.
        if let Some(requested) = &config {
            validate_config(requested)?;
        }
        let mut events = Vec::new();
        Self::transition_locked(&mut inner, OverlayState::Validating, "solicitação explícita", &mut events)?;
        // Validação da origem e da autorização (§10.1).
        let source = self.sources.selected_source();
        let selection_generation = self.sources.selection_generation();
        let validated = match validate_start(window_id, authorized, source, selection_generation) {
            Ok(validated) => validated,
            Err(err) => {
                Self::record_error_locked(&mut inner, err.message.clone());
                let _ = Self::transition_locked(&mut inner, OverlayState::Idle, "origem/autorização inválida", &mut events);
                events.push(Self::event_locked(&inner, OverlayEventKind::Error, json!({"reason": err.message})));
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        };
        let source = validated.snapshot;
        if let Some(requested) = config {
            inner.config.requested = requested;
            inner.config.revision += 1;
            { let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); inner.config.recompute_effective(pr, tu); }
        }
        // Registra a origem conhecida ANTES da criação: o spec da janela
        // (`always_on_top` condicionado ao primeiro plano) e o
        // acompanhamento do tick dependem dela.
        inner.last_source_state = Some(source.state);
        inner.last_source_monitor_id = source.monitor_id.clone();
        inner.last_source_width = source.width;
        inner.last_source_height = source.height;
        inner.last_source_dpi = source.dpi;
        inner.last_source_x = source.x;
        inner.last_source_y = source.y;
        inner.last_source_client_x = source.client_x;
        inner.last_source_client_y = source.client_y;
        inner.last_source_focused = source.focused;
        // Geometria confiável (§10.2): sem monitor, não criar — nunca
        // inventar 1920×1080.
        let geometry = match self.compute_geometry_locked(&inner, &source) {
            Some(geometry) => geometry,
            None => {
                let err = OverlayError::invalid_source("Sem geometria confiável para a origem (nenhum monitor disponível).");
                Self::record_error_locked(&mut inner, err.message.clone());
                let _ = Self::transition_locked(&mut inner, OverlayState::Idle, "sem geometria confiável", &mut events);
                events.push(Self::event_locked(&inner, OverlayEventKind::Error, json!({"reason": err.message})));
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        };
        // Política aplicada DURANTE o start (§8): pressão crítica/erro
        // impede a criação — a janela não pode nascer antes das
        // restrições vigentes.
        if matches!(inner.pressure, ResourcePressure::Critical | ResourcePressure::Error) {
            let err = OverlayError::invalid_state("Pressão operacional impede o início do overlay.");
            Self::record_error_locked(&mut inner, err.message.clone());
            let _ = Self::transition_locked(&mut inner, OverlayState::Idle, "pressão impede o início", &mut events);
            events.push(Self::event_locked(&inner, OverlayEventKind::Error, json!({"reason": err.message})));
            drop(inner);
            self.emit_all(events);
            return Err(err);
        }
        // Admissão pela concessão real (§9): orçamento conhecido
        // insuficiente recusa a criação; desconhecido usa o teto de
        // referência (100 MiB) — a ausência nunca vira zero.
        if let Err(err) = inner.resource.try_reserve() {
            let message = err.message.clone();
            Self::record_error_locked(&mut inner, message);
            let _ = Self::transition_locked(&mut inner, OverlayState::Idle, "orçamento insuficiente", &mut events);
            events.push(Self::event_locked(&inner, OverlayEventKind::Error, json!({"reason": err.message})));
            drop(inner);
            self.emit_all(events);
            return Err(err);
        }
        Self::transition_locked(&mut inner, OverlayState::Initializing, "criando janela flutuante", &mut events)?;
        let capture_status = self.sources.capture_status();
        let spec = Self::window_spec_locked(&inner, &geometry);
        if let Err(err) = self.window_backend.create(&spec) {
            let message = err.message.clone();
            self.cleanup_after_window_failure_locked(&mut inner, &mut events, message);
            drop(inner);
            self.emit_all(events);
            return Err(err);
        }
        inner.window_created = true;
        inner.geometry = geometry.clone();
        let generation = inner.next_generation;
        inner.next_generation += 1;
        // Tipo de sessão (§13.2): vinculada só quando existe captura
        // ativa DA MESMA janela; senão, diagnóstico — que nunca adota
        // capturas posteriores.
        let bound_capture = capture_status
            .session
            .as_ref()
            .filter(|capture| capture.window_id == source.window_id);
        let kind = if bound_capture.is_some() {
            OverlaySessionKind::CaptureBound
        } else {
            OverlaySessionKind::Diagnostic
        };
        let session = OverlaySession {
            session_id: new_overlay_session_id(),
            generation,
            window_id: source.window_id.clone(),
            window_title: Some(source.title.clone()),
            selection_generation: source.selection_generation,
            kind,
            process_start_time: source.process_start_time,
            capture_session_id: bound_capture.map(|s| s.session_id.clone()),
            capture_session_generation: bound_capture.map(|s| s.generation),
            geometry_revision: geometry.geometry_revision,
            configuration_revision: inner.config.revision,
            created_at: now_str(),
            state: OverlayState::Initializing,
        };
        inner.session = Some(session.clone());
        inner.last_capture_session_id = session.capture_session_id.clone();
        inner.sessions_started += 1;
        inner.restarts = inner.sessions_started.saturating_sub(1);
        if let Err(err) = self.window_backend.show() {
            let message = err.message.clone();
            self.cleanup_after_window_failure_locked(&mut inner, &mut events, message);
            drop(inner);
            self.emit_all(events);
            return Err(err);
        }
        // Modo, foco e click-through (§12) + validação da posição
        // real (§11).
        self.apply_mode_to_window_locked(&mut inner);
        self.validate_position_locked(&mut inner);
        Self::transition_locked(&mut inner, OverlayState::Visible, "janela criada e exibida", &mut events)?;
        if inner.config.effective.mode == OverlayMode::Interactive {
            let _ = Self::transition_locked(&mut inner, OverlayState::Interactive, "modo interativo solicitado", &mut events);
        }
        events.push(Self::event_locked(&inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "monitor_id": geometry.monitor_id, "dpi": geometry.dpi, "geometry_revision": geometry.geometry_revision})));
        drop(inner);
        self.emit_all(events);
        Ok(session)
    }

    /// Encerra o overlay (§19: `overlay_stop`; §24).
    pub fn stop(&self) -> OverlayResult<OverlayStatus> {
        let mut inner = self.lock_inner()?;
        if inner.session.is_none() {
            return Ok(Self::status_locked(&inner));
        }
        let mut events = Vec::new();
        self.end_session_locked(&mut inner, &mut events, "encerramento solicitado", false);
        let status = Self::status_locked(&inner);
        drop(inner);
        self.emit_all(events);
        Ok(status)
    }

    /// Mostra o overlay (§19: `overlay_show`). Revalida a origem antes
    /// de mostrar (§10.1: janela restaurada → revalidar antes de mostrar).
    pub fn show(&self) -> OverlayResult<OverlayStatus> {
        let mut inner = self.lock_inner()?;
        let session = inner.session.clone().ok_or_else(OverlayError::session_not_found)?;
        let _ = session;
        // Revalidação antes de mostrar: origem inválida encerra a sessão;
        // minimizada mantém oculto.
        let source = self.sources.selected_source();
        let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
        let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
        let session_process_start_time = inner.session.as_ref().map(|s| s.process_start_time).unwrap_or(0);
        match revalidate_session_source(&session_window_id, session_generation, session_process_start_time, source) {
            Ok(validated) => {
                if validated.snapshot.state == crate::windows::window_types::WindowTrackingState::Minimized {
                    return Err(OverlayError::invalid_source("Janela de origem minimizada."));
                }
            }
            Err(err) => {
                let mut events = Vec::new();
                let message = err.message.clone();
                Self::record_error_locked(&mut inner, message);
                self.end_session_locked(&mut inner, &mut events, "origem inválida ao mostrar", false);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        }
        // Pressão crítica/erro impede a exibição (§17.1, §8): vale para
        // QUALQUER provedor — a isenção do provedor live foi removida na
        // Fase 09.1; o caminho de produção é o mesmo do simulado.
        if matches!(inner.pressure, ResourcePressure::Critical | ResourcePressure::Error) {
            return Err(OverlayError::invalid_state("Pressão operacional impede a exibição do overlay."));
        }
        // Recria a janela se ela foi liberada sob pressão crítica (§17.1).
        if !inner.window_created {
            let geometry = inner.geometry.clone();
            let spec = Self::window_spec_locked(&inner, &geometry);
            if let Err(err) = self.window_backend.create(&spec) {
                let message = err.message.clone();
                let mut events = Vec::new();
                self.cleanup_after_window_failure_locked(&mut inner, &mut events, message);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
            inner.window_created = true;
        }
        let mut events = Vec::new();
        let target = if inner.config.effective.mode == OverlayMode::Interactive {
            OverlayState::Interactive
        } else {
            OverlayState::Visible
        };
        if let Err(err) = self.window_backend.show() {
            Self::note_window_error_locked(&mut inner, "exibição da janela", &err);
            return Err(OverlayError::window_failed(err.message.clone()));
        }
        Self::transition_locked(&mut inner, target, "exibição solicitada", &mut events)?;
        inner.manual_hidden = false;
        inner.resource.resume();
        self.apply_mode_to_window_locked(&mut inner);
        self.validate_position_locked(&mut inner);
        let status = Self::status_locked(&inner);
        drop(inner);
        self.emit_all(events);
        Ok(status)
    }

    /// Oculta o overlay (§19: `overlay_hide`). Ocultação manual: a
    /// recuperação de recursos NÃO a restaura sozinha (§17.1).
    pub fn hide(&self) -> OverlayResult<OverlayStatus> {
        let mut inner = self.lock_inner()?;
        if inner.session.is_none() {
            return Err(OverlayError::session_not_found());
        }
        if inner.state == OverlayState::Hidden {
            return Ok(Self::status_locked(&inner));
        }
        let mut events = Vec::new();
        if let Err(err) = self.window_backend.hide() {
            Self::note_window_error_locked(&mut inner, "ocultação da janela", &err);
        }
        Self::transition_locked(&mut inner, OverlayState::Hidden, "ocultação solicitada", &mut events)?;
        inner.manual_hidden = true;
        inner.scheduler.reset();
        let status = Self::status_locked(&inner);
        drop(inner);
        self.emit_all(events);
        Ok(status)
    }

    /// Altera o modo (§8, §19: `overlay_set_mode`). O modo interativo é
    /// desativado quando a origem deixa de estar disponível.
    pub fn set_mode(&self, mode: OverlayMode) -> OverlayResult<OverlayStatus> {
        let mut inner = self.lock_inner()?;
        if inner.session.is_none() {
            return Err(OverlayError::session_not_found());
        }
        if mode == OverlayMode::Interactive {
            let source = self.sources.selected_source();
            let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
            let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
            let session_process_start_time = inner.session.as_ref().map(|s| s.process_start_time).unwrap_or(0);
            if let Err(err) = revalidate_session_source(&session_window_id, session_generation, session_process_start_time, source) {
                let mut events = Vec::new();
                let message = err.message.clone();
                Self::record_error_locked(&mut inner, message);
                self.end_session_locked(&mut inner, &mut events, "origem indisponível para modo interativo", false);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        }
        let mut events = Vec::new();
        inner.config.requested.mode = mode;
        inner.config.revision += 1;
        Self::bump_revision_locked(&mut inner);
        { let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); inner.config.recompute_effective(pr, tu); }
        let target_state = match (inner.state, inner.config.effective.mode) {
            (OverlayState::Visible, OverlayMode::Interactive) => Some(OverlayState::Interactive),
            (OverlayState::Interactive, OverlayMode::Informative)
            | (OverlayState::Interactive, OverlayMode::Compact) => Some(OverlayState::Visible),
            _ => None,
        };
        if let Some(target) = target_state {
            Self::transition_locked(&mut inner, target, "modo alterado", &mut events)?;
        }
        // Redimensiona a janela para o tamanho do modo (§8, §14) e
        // aplica foco/click-through/always-on-top do modo (§12).
        let size = size_for_mode(inner.config.effective.mode);
        if let Err(err) = self.window_backend.set_size(size.width, size.height) {
            Self::note_window_error_locked(&mut inner, "redimensionamento da janela", &err);
        }
        self.apply_mode_to_window_locked(&mut inner);
        inner.geometry.width = size.width;
        inner.geometry.height = size.height;
        // A flutuante recebe a configuração EFETIVA aplicada (§18) — o
        // adaptador nunca recebe `OverlayConfig::default()` aqui.
        let effective = inner.config.effective.clone();
        events.push(Self::event_locked(&inner, OverlayEventKind::ConfigurationChanged, json!({"mode": format!("{mode:?}"), "effective": effective})));
        let status = Self::status_locked(&inner);
        drop(inner);
        self.emit_all(events);
        Ok(status)
    }

    /// Configuração solicitada vs. efetiva (§19).
    pub fn get_config(&self) -> (OverlayConfig, OverlayConfig) {
        match self.lock_inner() {
            Ok(inner) => (inner.config.requested.clone(), inner.config.effective.clone()),
            Err(_) => (OverlayConfig::default(), OverlayConfig::default()),
        }
    }

    /// Atualiza a configuração (§19: `overlay_update_config`).
    pub fn update_config(&self, config: OverlayConfig) -> OverlayResult<OverlayConfig> {
        validate_config(&config)?;
        let mut inner = self.lock_inner()?;
        let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); let effective = inner.config.update(config, pr, tu)
            .map_err(|e| e)?;
        Self::bump_revision_locked(&mut inner);
        // Reposiciona/redimensiona a janela ativa, se houver.
        let mut events = Vec::new();
        if let Some(session) = inner.session.clone() {
            let _ = session;
            let source = self.sources.selected_source();
            if let Some(source) = source {
                // Sem geometria confiável, mantém a posição vigente —
                // nunca inventar geometria numa atualização de config.
                if let Some(geometry) = self.compute_geometry_locked(&inner, &source) {
                    if geometry.geometry_revision != inner.geometry.geometry_revision {
                        inner.geometry = geometry.clone();
                        if let Err(err) = self.window_backend.set_position(geometry.x, geometry.y) {
                            Self::note_window_error_locked(&mut inner, "posicionamento da janela", &err);
                        }
                        if let Err(err) = self.window_backend.set_size(geometry.width, geometry.height) {
                            Self::note_window_error_locked(&mut inner, "redimensionamento da janela", &err);
                        }
                        self.validate_position_locked(&mut inner);
                        events.push(Self::event_locked(&inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "geometry_revision": geometry.geometry_revision})));
                    }
                }
            }
        }
        events.push(Self::event_locked(&inner, OverlayEventKind::ConfigurationChanged, json!({"configuration_revision": inner.config.revision, "effective": effective})));
        // Persistência de preferências (só visuais, §15).
        let prefs_path = self.prefs_path.lock().ok().and_then(|g| g.clone());
        if let Some(path) = prefs_path {
            if let Err(err) = inner.config.save_to(&path) {
                let message = err.message.clone();
                Self::record_error_locked(&mut inner, message);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        }
        drop(inner);
        self.emit_all(events);
        Ok(effective)
    }

    /// Altera o posicionamento (§11.2, §19: `overlay_set_position`).
    pub fn set_position(&self, position: OverlayPosition) -> OverlayResult<OverlayGeometry> {
        position.validate().map_err(OverlayError::invalid_argument)?;
        let mut inner = self.lock_inner()?;
        if inner.session.is_none() {
            return Err(OverlayError::session_not_found());
        }
        inner.config.requested.position = position;
        inner.config.revision += 1;
        Self::bump_revision_locked(&mut inner);
        { let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); inner.config.recompute_effective(pr, tu); }
        let source = self.sources.selected_source().ok_or_else(|| {
            OverlayError::invalid_source("Origem indisponível para reposicionar o overlay.")
        })?;
        let mut geometry = self.compute_geometry_locked(&inner, &source).ok_or_else(|| {
            OverlayError::invalid_source("Sem geometria confiável para reposicionar o overlay (nenhum monitor disponível).")
        })?;
        // `set_position` é uma ação explícita: a revisão avança pelo
        // menos uma vez (se a geometria calculada já mudou, ela já
        // avançou — não avançar duas vezes).
        if geometry.geometry_revision == inner.geometry.geometry_revision {
            geometry.geometry_revision += 1;
        }
        inner.geometry = geometry.clone();
        if let Some(session) = inner.session.as_mut() {
            session.geometry_revision = geometry.geometry_revision;
        }
        if let Err(err) = self.window_backend.set_position(geometry.x, geometry.y) {
            Self::note_window_error_locked(&mut inner, "posicionamento da janela", &err);
        }
        self.validate_position_locked(&mut inner);
        let mut events = Vec::new();
        events.push(Self::event_locked(&inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "monitor_id": geometry.monitor_id, "dpi": geometry.dpi, "geometry_revision": geometry.geometry_revision})));
        drop(inner);
        self.emit_all(events);
        Ok(geometry)
    }

    /// Snapshot atual (§13, §19: `overlay_get_snapshot`). `None` sem sessão.
    pub fn get_snapshot(&self) -> Option<OverlaySnapshot> {
        let mut inner = match self.lock_inner() {
            Ok(inner) => inner,
            Err(_) => return None,
        };
        let session = inner.session.clone()?;
        let hz = self.effective_hz_locked(&inner);
        let snapshot = OverlayDataAggregator::build_snapshot(
            self.sources.as_ref(),
            &session,
            inner.snapshot_sequence + 1,
            now_str(),
            hz,
        );
        inner.snapshot_sequence += 1;
        inner.last_snapshot = Some(snapshot.clone());
        inner.last_snapshot_at = Some(Instant::now());
        Some(snapshot)
    }

    /// Diagnóstico (§14.4, §19: `overlay_get_diagnostics`).
    pub fn get_diagnostics(&self) -> OverlayDiagnostics {
        let inner = match self.lock_inner() {
            Ok(inner) => inner,
            Err(_) => return OverlayDiagnostics {
                contract_version: OVERLAY_CONTRACT_VERSION.to_string(),
                status: self.get_status(),
                snapshot_age_ms: None,
                snapshots_emitted: 0,
                snapshots_coalesced: 0,
                events_discarded: 0,
                restarts: 0,
                window_created: false,
                backend_connected: false,
                telemetry_unavailable: true,
                current_monitor_id: None,
                dpi: 96,
                scale_factor: 1.0,
                effective_update_hz: 0.0,
                consumer: OverlayResourceController::new().registration,
                geometry_validated: false,
                shutdown_state: self.shutdown_state().as_str().to_string(),
                shutdown_timeouts: self.shutdown_timeout_count(),
                last_error: Some("Estado do overlay indisponível.".to_string()),
                event_history: vec![],
                recent_errors: vec![],
            },
        };
        let status = Self::status_locked(&inner);
        let hz = self.effective_hz_locked(&inner);
        OverlayDiagnostics {
            contract_version: OVERLAY_CONTRACT_VERSION.to_string(),
            snapshot_age_ms: inner.last_snapshot_at.map(|t| t.elapsed().as_millis() as u64),
            snapshots_emitted: inner.scheduler.emitted,
            snapshots_coalesced: inner.scheduler.coalesced,
            events_discarded: inner.discarded_events,
            restarts: inner.restarts,
            window_created: inner.window_created,
            backend_connected: inner.backend_connected,
            telemetry_unavailable: inner.telemetry_unavailable || !inner.backend_connected,
            current_monitor_id: inner.geometry.monitor_id.clone(),
            dpi: inner.geometry.dpi,
            scale_factor: inner.geometry.scale_factor,
            effective_update_hz: hz,
            consumer: inner.resource.registration.clone(),
            geometry_validated: inner.geometry_validated,
            shutdown_state: self.shutdown_state().as_str().to_string(),
            shutdown_timeouts: self.shutdown_timeout_count(),
            last_error: inner.last_error.clone(),
            event_history: inner.transition_history.iter().cloned().collect(),
            recent_errors: inner.recent_errors.clone(),
            status,
        }
    }

    /// Aplica a pressão operacional (§17.1). Chamado pelo canal de estado
    /// de recursos já usado pelo Capture Manager (o IPC
    /// `capture_apply_resource_state` notifica o overlay em `main.rs`).
    pub fn apply_resource_state(&self, pressure: ResourcePressure) -> OverlayResult<OverlayStatus> {
        let mut inner = self.lock_inner()?;
        inner.pressure = pressure;
        { let tu = inner.telemetry_unavailable; inner.config.recompute_effective(pressure, tu); }
        let mut events = Vec::new();
        self.apply_policy_locked(&mut inner, &mut events);
        events.push(Self::event_locked(&inner, OverlayEventKind::ResourceConstrained, json!({"pressure": pressure_name(pressure)})));
        let status = Self::status_locked(&inner);
        drop(inner);
        self.emit_all(events);
        Ok(status)
    }

    /// Aplica a política da pressão vigente ao estado/janela (§17.1).
    /// Assume o bloqueio tomado. Não restaura interface de ocultação
    /// manual.
    ///
    /// Fase 09.1 (§8): a política é IDÊNTICA para o provedor live e
    /// para o simulado — as isenções `!is_live` foram removidas. O
    /// caminho de produção é o mesmo exercitado pelos testes com mock.
    fn apply_policy_locked(&self, inner: &mut OverlayInner, events: &mut Vec<OverlayEventPayload>) {
        if inner.session.is_none() {
            return;
        }
        let policy: OverlayResourcePolicy =
            policy_for_pressure(inner.pressure, inner.telemetry_unavailable, inner.backend_connected);
        let visible_state = matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning);
        if policy.release_window && visible_state {
            // CRITICAL: ocultar e liberar a janela (§17.1). A sessão
            // continua — a janela é recriada na recuperação (tick/show).
            // Falha na destruição: a janela é preservada e o estado NÃO
            // vira Suspended — não se pode afirmar liberação sem ela.
            if self.destroy_window_locked(inner, "liberação sob pressão crítica").is_err() {
                return;
            }
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "pressão crítica: janela liberada", events);
            return;
        }
        if policy.hide_window && visible_state {
            if let Err(err) = self.window_backend.hide() {
                Self::note_window_error_locked(inner, "ocultação sob pressão operacional", &err);
            }
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "pressão operacional: overlay suspenso", events);
            return;
        }
        if policy.suspend_updates && visible_state {
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "atualizações suspensas", events);
            return;
        }
        // Recuperação: volta a exibir só se não houve ocultação manual.
        if inner.state == OverlayState::Suspended && !inner.manual_hidden && !policy.suspend_updates && !policy.hide_window {
            if !inner.window_created {
                let geometry = inner.geometry.clone();
                let spec = Self::window_spec_locked(inner, &geometry);
                // Re-admissão (§9): a concessão vigente pode ter
                // encolhido enquanto suspenso — orçamento insuficiente
                // mantém o overlay suspenso, sem criar janela.
                if inner.resource.try_reserve().is_ok() {
                    if self.window_backend.create(&spec).is_ok() {
                        inner.window_created = true;
                    } else {
                        inner.resource.release();
                    }
                } else {
                    Self::record_error_locked(inner, "Recuperação adiada: orçamento de recursos insuficiente.".to_string());
                }
            }
            if inner.window_created {
                if let Err(err) = self.window_backend.show() {
                    Self::note_window_error_locked(inner, "exibição na recuperação", &err);
                } else {
                    let target = if inner.config.effective.mode == OverlayMode::Interactive {
                        OverlayState::Interactive
                    } else {
                        OverlayState::Visible
                    };
                    // Hidden → Interactive não é transição válida: passa
                    // por Visible primeiro quando o modo é interativo.
                    if target == OverlayState::Interactive {
                        let _ = Self::transition_locked(inner, OverlayState::Visible, "recuperação de recursos", events);
                    }
                    let _ = Self::transition_locked(inner, target, "recuperação de recursos", events);
                    inner.resource.resume();
                    self.apply_mode_to_window_locked(inner);
                }
            }
        }
        // Se a política vigente pedir interface compacta, redimensiona a
        // janela para o tamanho compacto. Atualmente nenhuma pressão pede
        // compacto (DEGRADED mantém o modo solicitado desde c863ce7).
        if policy.compact && inner.window_created {
            let size = size_for_mode(OverlayMode::Compact);
            if let Err(err) = self.window_backend.set_size(size.width, size.height) {
                Self::note_window_error_locked(inner, "redimensionamento compacto", &err);
            }
        }
    }

    /// Notifica indisponibilidade do backend (§17.1, §26): política
    /// conservadora, sem presumir normalidade. Operações de segurança não
    /// dependem disso.
    pub fn report_backend_unavailable(&self, unavailable: bool) -> OverlayResult<()> {
        let mut inner = self.lock_inner()?;
        inner.backend_connected = !unavailable;
        if unavailable {
            inner.telemetry_unavailable = true;
        }
        let mut events = Vec::new();
        self.apply_policy_locked(&mut inner, &mut events);
        drop(inner);
        self.emit_all(events);
        Ok(())
    }

    /// Concessão de recursos informada pelo canal de estado de recursos
    /// (§17): a RAM concedida vira limite operacional.
    pub fn set_granted_budget(&self, ram_bytes: Option<u64>, vram_bytes: Option<u64>) -> OverlayResult<()> {
        let mut inner = self.lock_inner()?;
        inner.resource.set_granted_budget(ram_bytes, vram_bytes);
        Ok(())
    }

    /// Evento de origem para a sessão vigente (§10.1). Eventos de sessão
    /// encerrada são descartados pelo `on_source_event_for_session`.
    pub fn on_source_event(&self, event: OverlaySourceEvent) {
        let (session_id, generation) = match self.lock_inner() {
            Ok(inner) => match &inner.session {
                Some(session) => (session.session_id.clone(), session.generation),
                None => return,
            },
            Err(_) => return,
        };
        self.on_source_event_for_session(event, Some(&session_id), Some(generation));
    }

    /// Evento de origem com identidade: descarta eventos atrasados de
    /// sessão anterior (§10.1, §26).
    pub fn on_source_event_for_session(
        &self,
        event: OverlaySourceEvent,
        session_id: Option<&str>,
        generation: Option<u64>,
    ) {
        let mut inner = match self.lock_inner() {
            Ok(inner) => inner,
            Err(_) => return,
        };
        let current = match &inner.session {
            Some(session) => (session.session_id.clone(), session.generation),
            None => return,
        };
        if !event_belongs_to_session(session_id, generation, &current.0, current.1) {
            inner.discarded_events += 1;
            return;
        }
        let mut events = Vec::new();
        match event {
            OverlaySourceEvent::SelectionRemoved
            | OverlaySourceEvent::SourceClosed
            | OverlaySourceEvent::SourceIdentityChanged => {
                self.end_session_locked(&mut inner, &mut events, "origem removida/encerrada/identidade alterada", false);
            }
            OverlaySourceEvent::AuthorizationRevoked => {
                self.end_session_locked(&mut inner, &mut events, "autorização revogada", true);
            }
            OverlaySourceEvent::SourceMinimized => {
                if matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning) {
                    if let Err(err) = self.window_backend.hide() {
                        Self::note_window_error_locked(&mut inner, "ocultação por minimização da origem", &err);
                    }
                    let _ = Self::transition_locked(&mut inner, OverlayState::Hidden, "janela de origem minimizada", &mut events);
                }
            }
            OverlaySourceEvent::SourceRestored => {
                if inner.state == OverlayState::Hidden && !inner.manual_hidden {
                    // Revalidar antes de mostrar (§10.1) + portas da
                    // restauração (§14): pressão crítica/erro, pausa ou
                    // ocultação manual impedem o reaparecimento.
                    if let Some(reason) = Self::restore_blocked_locked(&inner) {
                        Self::record_error_locked(
                            &mut inner,
                            format!("Restauração adiada: {reason}."),
                        );
                    } else {
                        let source = self.sources.selected_source();
                        let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
                        let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
                        let session_process_start_time = inner.session.as_ref().map(|s| s.process_start_time).unwrap_or(0);
                        if revalidate_session_source(&session_window_id, session_generation, session_process_start_time, source).is_ok() {
                            if let Err(err) = self.window_backend.show() {
                                Self::note_window_error_locked(&mut inner, "exibição após restauração", &err);
                            } else {
                                let target = if inner.config.effective.mode == OverlayMode::Interactive {
                                    OverlayState::Interactive
                                } else {
                                    OverlayState::Visible
                                };
                                // Hidden → Interactive não é transição
                                // válida: passa por Visible primeiro.
                                if target == OverlayState::Interactive {
                                    let _ = Self::transition_locked(&mut inner, OverlayState::Visible, "janela de origem restaurada", &mut events);
                                }
                                let _ = Self::transition_locked(&mut inner, target, "janela de origem restaurada", &mut events);
                                self.apply_mode_to_window_locked(&mut inner);
                            }
                        } else {
                            self.end_session_locked(&mut inner, &mut events, "revalidação falhou após restauração", false);
                        }
                    }
                }
            }
            OverlaySourceEvent::CapturePaused => {
                inner.capture_paused = true;
            }
            OverlaySourceEvent::CaptureResumed => {
                inner.capture_paused = false;
            }
            OverlaySourceEvent::CaptureEnded => {
                // Só sessões vinculadas terminam com a captura (§13.2):
                // uma sessão de diagnóstico nunca "perde" uma captura
                // que não era dela.
                if inner.session.as_ref().map(|s| s.kind) == Some(OverlaySessionKind::CaptureBound) {
                    self.end_session_locked(&mut inner, &mut events, "captura encerrada", false);
                }
            }
            OverlaySourceEvent::GeometryChanged | OverlaySourceEvent::MonitorChanged => {
                if !self.recompute_geometry_locked(&mut inner, &mut events) {
                    // Sem geometria confiável: mantém a janela oculta
                    // (§10.2) em vez de inventar posição.
                    self.hide_for_unreliable_geometry_locked(&mut inner, &mut events);
                }
            }
        }
        drop(inner);
        self.emit_all(events);
    }

    /// Recalcula a geometria a partir da origem vigente (§11.1, §12).
    /// Assume o bloqueio tomado. Devolve `false` quando não há
    /// geometria confiável — o chamador decide (ocultar, nunca inventar).
    fn recompute_geometry_locked(&self, inner: &mut OverlayInner, events: &mut Vec<OverlayEventPayload>) -> bool {
        let Some(source) = self.sources.selected_source() else { return false };
        let Some(session) = inner.session.clone() else { return false };
        if source.window_id != session.window_id {
            return false; // Nunca reposicionar para outra origem.
        }
        let Some(geometry) = self.compute_geometry_locked(inner, &source) else {
            return false;
        };
        if geometry.geometry_revision == inner.geometry.geometry_revision {
            return true;
        }
        let previous = inner.state;
        let _ = Self::transition_locked(inner, OverlayState::Repositioning, "atualizando geometria", events);
        inner.geometry = geometry.clone();
        if let Some(session) = inner.session.as_mut() {
            session.geometry_revision = geometry.geometry_revision;
        }
        if let Err(err) = self.window_backend.set_position(geometry.x, geometry.y) {
            Self::note_window_error_locked(inner, "posicionamento da janela", &err);
        }
        if let Err(err) = self.window_backend.set_size(geometry.width, geometry.height) {
            Self::note_window_error_locked(inner, "redimensionamento da janela", &err);
        }
        self.validate_position_locked(inner);
        events.push(Self::event_locked(inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "monitor_id": geometry.monitor_id, "dpi": geometry.dpi, "geometry_revision": geometry.geometry_revision})));
        let back = if previous == OverlayState::Interactive { OverlayState::Interactive } else { OverlayState::Visible };
        if matches!(previous, OverlayState::Visible | OverlayState::Interactive) {
            let _ = Self::transition_locked(inner, back, "geometria atualizada", events);
        }
        true
    }

    /// Oculta a janela quando a geometria não é confiável (§10.2):
    /// sem monitor, a janela não permanece visível numa posição
    /// inventada — fica oculta até a origem ser revalidada.
    fn hide_for_unreliable_geometry_locked(&self, inner: &mut OverlayInner, events: &mut Vec<OverlayEventPayload>) {
        if matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning) {
            if let Err(err) = self.window_backend.hide() {
                Self::note_window_error_locked(inner, "ocultação por geometria não confiável", &err);
            }
            Self::record_error_locked(inner, "Geometria da origem não confiável: overlay oculto até revalidação.".to_string());
            let _ = Self::transition_locked(inner, OverlayState::Hidden, "sem geometria confiável", events);
        }
    }

    /// Revalidação pública da origem (usada pelo tick e por `show`).
    pub fn revalidate_source(&self) -> OverlayResult<()> {
        let inner = self.lock_inner()?;
        let Some(session) = inner.session.clone() else {
            return Err(OverlayError::session_not_found());
        };
        let source = self.sources.selected_source();
        revalidate_session_source(&session.window_id, session.selection_generation, session.process_start_time, source).map(|_| ())
    }

    /// Ciclo de reconciliação + agendamento (§16, §24).
    ///
    /// Chamado pela thread de fundo a cada ~50 ms. Não é polling por
    /// componente: é UMA reconciliação da origem/autorização/geometria e
    /// UMA decisão de emissão de snapshot por ciclo. Autorização,
    /// ocultação, encerramento e geometria também chegam por eventos
    /// (`on_source_event`); o tick é a rede de segurança que detecta a
    /// mudança mesmo sem notificação explícita.
    pub fn tick(&self) {
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let mut inner = match self.lock_inner() {
            Ok(inner) => inner,
            Err(_) => return,
        };
        // O tick pode ter esperado pelo bloqueio enquanto o
        // encerramento começava: com `stopping` ligado, não executa
        // o corpo — senão a thread de fundo demoraria um ciclo
        // inteiro para sair e o segundo `shutdown()` esperaria à toa
        // (§19.1, Fase 09.1.1).
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let Some(session) = inner.session.clone() else {
            return; // Overlay inativo: sem atualizações contínuas (§26).
        };
        let mut events = Vec::new();
        // --- Revalidação da origem (§10.1, §13.1) ---
        let source = self.sources.selected_source();
        match revalidate_session_source(&session.window_id, session.selection_generation, session.process_start_time, source.clone()) {
            Ok(validated) => {
                let snapshot = validated.snapshot;
                let minimized = snapshot.state == crate::windows::window_types::WindowTrackingState::Minimized;
                let was_minimized = inner.last_source_state
                    == Some(crate::windows::window_types::WindowTrackingState::Minimized);
                if minimized && matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning) {
                    if let Err(err) = self.window_backend.hide() {
                        Self::note_window_error_locked(&mut inner, "ocultação por minimização da origem", &err);
                    }
                    let _ = Self::transition_locked(&mut inner, OverlayState::Hidden, "janela de origem minimizada", &mut events);
                } else if !minimized && was_minimized && inner.state == OverlayState::Hidden && !inner.manual_hidden {
                    // Portas da restauração (§14): sem reaparecimento
                    // sob pressão crítica/erro ou pausa.
                    if Self::restore_blocked_locked(&inner).is_none() {
                        if let Err(err) = self.window_backend.show() {
                            Self::note_window_error_locked(&mut inner, "exibição após restauração", &err);
                        } else {
                            let target = if inner.config.effective.mode == OverlayMode::Interactive {
                                OverlayState::Interactive
                            } else {
                                OverlayState::Visible
                            };
                            if target == OverlayState::Interactive {
                                let _ = Self::transition_locked(&mut inner, OverlayState::Visible, "janela de origem restaurada", &mut events);
                            }
                            let _ = Self::transition_locked(&mut inner, target, "janela de origem restaurada", &mut events);
                            self.apply_mode_to_window_locked(&mut inner);
                        }
                    }
                }
                // Mudança de geometria/DPI/monitor da origem (§10,
                // §11.1, §12): X/Y e foco também contam — uma janela
                // movida sem redimensionar mudava de lugar sem o
                // overlay perceber.
                let focus_changed = snapshot.focused != inner.last_source_focused;
                let geometry_changed = snapshot.x != inner.last_source_x
                    || snapshot.y != inner.last_source_y
                    || snapshot.client_x != inner.last_source_client_x
                    || snapshot.client_y != inner.last_source_client_y
                    || snapshot.width != inner.last_source_width
                    || snapshot.height != inner.last_source_height
                    || snapshot.monitor_id != inner.last_source_monitor_id
                    || snapshot.dpi != inner.last_source_dpi;
                if geometry_changed && matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Hidden | OverlayState::Suspended) {
                    if !self.recompute_geometry_locked(&mut inner, &mut events) {
                        self.hide_for_unreliable_geometry_locked(&mut inner, &mut events);
                    }
                }
                // Primeiro plano mudou (§12): `always_on_top` acompanha
                // a origem — sem inventar foco.
                if focus_changed && inner.window_created {
                    if let Err(err) = self.window_backend.set_always_on_top(snapshot.focused) {
                        Self::note_window_error_locked(&mut inner, "always-on-top da janela", &err);
                    }
                }
                inner.last_source_state = Some(snapshot.state);
                inner.last_source_monitor_id = snapshot.monitor_id.clone();
                inner.last_source_width = snapshot.width;
                inner.last_source_height = snapshot.height;
                inner.last_source_dpi = snapshot.dpi;
                inner.last_source_x = snapshot.x;
                inner.last_source_y = snapshot.y;
                inner.last_source_client_x = snapshot.client_x;
                inner.last_source_client_y = snapshot.client_y;
                inner.last_source_focused = snapshot.focused;
                // Captura pausada/encerrada (§10.1, §13.2): só sessões
                // vinculadas seguem a captura — e só a captura vinculada
                // (mesmo id E geração, da mesma janela).
                let capture_status = self.sources.capture_status();
                let capture_session_id = capture_status.session.as_ref().map(|s| s.session_id.clone());
                inner.capture_paused = capture_status.manual_paused
                    || matches!(capture_status.state, CaptureState::Paused);
                if session.kind == OverlaySessionKind::CaptureBound {
                    let still_bound = capture_binding_matches(
                        session.capture_session_id.as_deref(),
                        session.capture_session_generation,
                        capture_status.session.as_ref().map(|s| s.session_id.as_str()),
                        capture_status.session.as_ref().map(|s| s.generation),
                    ) && capture_status.session.as_ref().map(|s| s.window_id.as_str()) == Some(session.window_id.as_str());
                    if !still_bound {
                        self.end_session_locked(&mut inner, &mut events, "captura encerrada", false);
                        drop(inner);
                        self.emit_all(events);
                        return;
                    }
                }
                inner.last_capture_session_id = capture_session_id;
                // Pressão/telemetria/backend (§17.1).
                let pressure_changed = capture_status.resource_state != inner.pressure;
                let telemetry_changed = capture_status.telemetry_unavailable != inner.telemetry_unavailable;
                let backend_connected = self.sources.backend_connected();
                let backend_changed = backend_connected != inner.backend_connected;
                if pressure_changed || telemetry_changed || backend_changed {
                    inner.pressure = capture_status.resource_state;
                    inner.telemetry_unavailable = capture_status.telemetry_unavailable;
                    inner.backend_connected = backend_connected;
                    { let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); inner.config.recompute_effective(pr, tu); }
                    self.apply_policy_locked(&mut inner, &mut events);
                    if pressure_changed {
                        events.push(Self::event_locked(&inner, OverlayEventKind::ResourceConstrained, json!({"pressure": pressure_name(inner.pressure)})));
                    }
                }
            }
            Err(err) => {
                // Seleção removida / janela encerrada / identidade alterada
                // → encerrar; minimizada → ocultar (o validador não
                // distingue: o estado da origem decide).
                let minimized = matches!(
                    source.as_ref().map(|s| s.state),
                    Some(crate::windows::window_types::WindowTrackingState::Minimized)
                );
                if minimized {
                    if matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning) {
                        if let Err(err) = self.window_backend.hide() {
                            Self::note_window_error_locked(&mut inner, "ocultação por minimização da origem", &err);
                        }
                        let _ = Self::transition_locked(&mut inner, OverlayState::Hidden, "janela de origem minimizada", &mut events);
                    }
                    inner.last_source_state = Some(crate::windows::window_types::WindowTrackingState::Minimized);
                } else {
                    let message = err.message.clone();
                    Self::record_error_locked(&mut inner, message);
                    self.end_session_locked(&mut inner, &mut events, "origem inválida na revalidação", false);
                    drop(inner);
                    self.emit_all(events);
                    return;
                }
            }
        }
        // --- Agendamento de snapshots (§16) ---
        // Construir só quando a emissão está prevista (§16.1): o tick
        // de 50 ms não constrói snapshot a cada ciclo — a 2 Hz, ~2
        // construções/s em vez de ~20.
        if inner.state.emits_snapshots() {
            let hz = self.effective_hz_locked(&inner);
            let now = Instant::now();
            if inner.scheduler.emission_due(now, hz, true) {
                let snapshot = OverlayDataAggregator::build_snapshot(
                    self.sources.as_ref(),
                    &session,
                    inner.snapshot_sequence + 1,
                    now_str(),
                    hz,
                );
                inner.snapshot_sequence += 1;
                inner.last_snapshot = Some(snapshot.clone());
                inner.last_snapshot_at = Some(Instant::now());
                if inner.scheduler.offer(snapshot) {
                    if let Some(due) = inner.scheduler.take_due(now, hz, true) {
                        events.push(OverlayEventPayload {
                            event: OverlayEventKind::SnapshotUpdated,
                            session_id: Some(session.session_id.clone()),
                            generation: Some(session.generation),
                            revision: inner.revision,
                            state: Some(inner.state),
                            at: now_str(),
                            detail: serde_json::to_value(&due).unwrap_or(serde_json::Value::Null),
                        });
                    }
                } else {
                    // Coalescido por dedup semântica (§16.2): os dados
                    // exibidos continuam atuais; a próxima verificação
                    // ocorre só no próximo intervalo de emissão.
                    inner.scheduler.mark_checked(now);
                }
            }
        }
        drop(inner);
        self.emit_all(events);
    }

    /// Inicia as tarefas de fundo (thread de reconciliação/agendamento).
    pub fn start_background_tasks(self: &Arc<Self>) {
        if self.background_thread.lock().map(|g| g.is_some()).unwrap_or(false) {
            return;
        }
        let this = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("nexa-overlay-manager".to_string())
            .spawn(move || {
                while !this.stopping.load(Ordering::SeqCst) {
                    this.tick();
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        match handle {
            Ok(h) => {
                if let Ok(mut slot) = self.background_thread.lock() {
                    *slot = Some(h);
                }
            }
            Err(err) => {
                if let Ok(mut inner) = self.inner.lock() {
                    Self::record_error_locked(
                        &mut inner,
                        format!("Falha ao iniciar thread do Overlay Manager: {err}"),
                    );
                }
            }
        }
    }

    /// Encerramento (§24, §19): a janela flutuante é destruída ANTES
    /// dos serviços dos quais ela depende — `main.rs` chama `shutdown()`
    /// do overlay antes de Vision, Capture e Window Manager. Operações
    /// de segurança/encerramento não dependem do orçamento P3 (§17).
    ///
    /// Fase 09.1 (§19.1): o join da thread de fundo tem timeout
    /// explícito de 5 s (mesmo padrão do Capture Manager). Em timeout,
    /// o handle é MANTIDO para nova tentativa e o estado fica
    /// `StopTimeout` — nunca registrado como limpo. Falha na
    /// destruição da janela deixa o estado em `StopFailed`, com a
    /// referência preservada.
    ///
    /// Fase 09.1.1: a aquisição do bloqueio interno aqui também tem
    /// prazo (500 ms, `SHUTDOWN_LOCK_TIMEOUT_MS`) — um `lock()`
    /// bloqueante travava para sempre quando o chamador já segurava
    /// o bloqueio (o teste `shutdown_with_blocked_thread_is_bounded`
    /// segura o bloqueio e chama `shutdown()` na mesma thread, e o
    /// `cargo test overlay` ficava preso por mais de 60 s). Se o
    /// prazo vencer, o estado fica `StopFailed` e a limpeza é
    /// retomada na próxima chamada.
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.set_shutdown_state(OverlayShutdownState::Stopping);
        if !self.wait_background_thread(Duration::from_secs(SHUTDOWN_JOIN_TIMEOUT_SECS)) {
            // Timeout: mantém o handle para nova tentativa (§19.1).
            self.shutdown_timeouts.fetch_add(1, Ordering::SeqCst);
            self.set_shutdown_state(OverlayShutdownState::StopTimeout);
            if let Ok(mut inner) = self.inner.try_lock() {
                Self::record_error_locked(
                    &mut inner,
                    format!(
                        "Encerramento do overlay: a thread de fundo não finalizou em {SHUTDOWN_JOIN_TIMEOUT_SECS} s — handle mantido para nova tentativa."
                    ),
                );
            }
            return;
        }
        // Thread finalizada: o handle pode ser removido com segurança.
        if let Ok(mut slot) = self.background_thread.lock() {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
        }
        let mut events = Vec::new();
        let mut stopped = false;
        // Aquisição com prazo (§19.1, Fase 09.1.1): nunca bloquear
        // indefinidamente esperando o bloqueio interno. Se um tick o
        // estiver segurando, a limpeza fica para a próxima chamada de
        // `shutdown()` — o estado fica `StopFailed` e o `main.rs`
        // registra o encerramento como não confirmado.
        if let Ok(mut inner) = self.lock_inner_timeout(Duration::from_millis(SHUTDOWN_LOCK_TIMEOUT_MS)) {
            if inner.session.is_some() {
                self.end_session_locked(&mut inner, &mut events, "encerramento do aplicativo", false);
            }
            // Sem sessão, ainda garante a destruição da janela e a
            // liberação da reserva (nenhuma sessão abandonada, §25).
            if inner.session.is_none() {
                if self.destroy_window_locked(&mut inner, "encerramento").is_ok() {
                    if inner.state != OverlayState::Stopped && inner.state != OverlayState::Idle {
                        let _ = Self::transition_locked(&mut inner, OverlayState::Stopped, "encerramento do aplicativo", &mut events);
                    }
                    stopped = inner.state == OverlayState::Stopped || inner.state == OverlayState::Idle;
                }
            }
        }
        self.set_shutdown_state(if stopped {
            OverlayShutdownState::Stopped
        } else {
            OverlayShutdownState::StopFailed
        });
        self.emit_all(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::overlay_data::MockOverlaySources;
    use crate::overlay::overlay_events::MockEventSink;
    use crate::overlay::overlay_types::OverlayAnchor;
    use crate::overlay::overlay_window::MockOverlayWindowBackend;
    use crate::windows::window_types::WindowTrackingState;

    struct Harness {
        manager: OverlayManager,
        sources: Arc<MockOverlaySources>,
        window: Arc<MockOverlayWindowBackend>,
        sink: Arc<MockEventSink>,
    }

    fn harness() -> Harness {
        let sources = Arc::new(MockOverlaySources::with_valid_source("w1"));
        let window = Arc::new(MockOverlayWindowBackend::new());
        let sink = Arc::new(MockEventSink::new());
        let manager = OverlayManager::with_backends(
            Arc::clone(&sources) as Arc<dyn OverlaySources>,
            Arc::clone(&window) as Arc<dyn OverlayWindowBackend>,
            Arc::clone(&sink) as Arc<dyn OverlayEventSink>,
        );
        Harness { manager, sources, window, sink }
    }

    fn start(h: &Harness) -> OverlaySession {
        h.manager.start("w1", true, None).expect("início com origem válida")
    }

    #[test]
    fn start_without_authorization_is_rejected() {
        let h = harness();
        let err = h.manager.start("w1", false, None).expect_err("sem autorização");
        assert_eq!(err.kind, OverlayErrorKind::Unauthorized);
        assert_eq!(h.manager.get_status().state, OverlayState::Idle);
        assert!(!h.window.created(), "janela não pode ser criada sem autorização");
    }

    #[test]
    fn start_without_selected_source_is_rejected() {
        let h = harness();
        h.sources.remove_selection();
        let err = h.manager.start("w1", true, None).expect_err("sem origem selecionada");
        assert_eq!(err.kind, OverlayErrorKind::InvalidSource);
        assert!(!h.window.created());
    }

    #[test]
    fn valid_source_creates_one_session() {
        let h = harness();
        let session = start(&h);
        assert_eq!(session.window_id, "w1");
        assert_eq!(session.generation, 1);
        assert_eq!(h.manager.get_status().state, OverlayState::Visible);
        assert!(h.window.created());
        assert!(h.window.visible());
        assert_eq!(h.sink.count(OverlayEventKind::StateChanged), 3, "Validating, Initializing e Visible");
    }

    #[test]
    fn two_simultaneous_starts_yield_one_session() {
        let h = harness();
        let first = start(&h);
        let second = h.manager.start("w1", true, None).expect("segundo start idempotente");
        assert_eq!(first.session_id, second.session_id);
        assert_eq!(first.generation, second.generation);
        assert_eq!(h.window.destroy_calls(), 0);
    }

    #[test]
    fn second_start_with_different_window_is_rejected() {
        let h = harness();
        start(&h);
        let err = h.manager.start("w2", true, None).expect_err("origem diferente não transfere");
        assert_eq!(err.kind, OverlayErrorKind::AlreadyActive);
    }

    #[test]
    fn show_hide_stop_cycle() {
        let h = harness();
        start(&h);
        let hidden = h.manager.hide().expect("ocultar");
        assert_eq!(hidden.state, OverlayState::Hidden);
        assert!(!h.window.visible());
        assert!(hidden.manual_hidden, "ocultação manual registrada");
        let shown = h.manager.show().expect("mostrar");
        assert_eq!(shown.state, OverlayState::Visible);
        assert!(h.window.visible());
        let stopped = h.manager.stop().expect("encerrar");
        assert_eq!(stopped.state, OverlayState::Stopped);
        assert!(stopped.session.is_none());
        assert!(!h.window.created(), "janela destruída no encerramento");
        assert_eq!(h.sink.count(OverlayEventKind::SessionEnded), 1);
    }

    #[test]
    fn interactive_mode_toggle() {
        let h = harness();
        start(&h);
        let status = h.manager.set_mode(OverlayMode::Interactive).expect("modo interativo");
        assert_eq!(status.state, OverlayState::Interactive);
        let status = h.manager.set_mode(OverlayMode::Informative).expect("volta a informativo");
        assert_eq!(status.state, OverlayState::Visible);
        let status = h.manager.set_mode(OverlayMode::Compact).expect("modo compacto");
        assert_eq!(status.state, OverlayState::Visible);
        assert_eq!(status.config_effective.mode, OverlayMode::Compact);
    }

    #[test]
    fn removing_selection_invalidates_session() {
        let h = harness();
        start(&h);
        h.sources.remove_selection();
        h.manager.tick();
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Stopped);
        assert!(status.session.is_none());
        assert!(!h.window.created());
    }

    #[test]
    fn changing_source_does_not_transfer_authorization() {
        let h = harness();
        start(&h);
        h.sources.select_other_window("w2");
        h.manager.tick();
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Stopped, "nova seleção exige nova associação");
        assert!(status.session.is_none());
    }

    #[test]
    fn closing_source_window_ends_overlay() {
        let h = harness();
        start(&h);
        h.sources.set_source_state(WindowTrackingState::Lost);
        h.manager.tick();
        assert_eq!(h.manager.get_status().state, OverlayState::Stopped);
        assert!(!h.window.created());
    }

    #[test]
    fn minimizing_source_hides_overlay() {
        let h = harness();
        start(&h);
        h.sources.set_source_state(WindowTrackingState::Minimized);
        h.manager.tick();
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Hidden);
        assert!(!status.manual_hidden, "ocultação por minimização não é manual");
        assert!(!h.window.visible());
    }

    #[test]
    fn restoring_source_revalidates_before_showing() {
        let h = harness();
        start(&h);
        h.sources.set_source_state(WindowTrackingState::Minimized);
        h.manager.tick();
        assert_eq!(h.manager.get_status().state, OverlayState::Hidden);
        h.sources.set_source_state(WindowTrackingState::Tracking);
        h.manager.tick();
        assert_eq!(h.manager.get_status().state, OverlayState::Visible);
        assert!(h.window.visible());
    }

    #[test]
    fn stale_event_from_previous_session_is_discarded() {
        let h = harness();
        let session = start(&h);
        // Evento com a geração anterior (sessão já encerrada e recriada).
        h.manager.stop().expect("encerra");
        let session2 = start(&h);
        assert_ne!(session.session_id, session2.session_id);
        h.manager.on_source_event_for_session(
            OverlaySourceEvent::SourceMinimized,
            Some(&session.session_id),
            Some(session.generation),
        );
        assert_eq!(h.manager.get_status().state, OverlayState::Visible, "evento defasado descartado");
        assert_eq!(h.manager.get_diagnostics().events_discarded, 1);
    }

    #[test]
    fn window_creation_failure_cleans_up_completely() {
        let sources = Arc::new(MockOverlaySources::with_valid_source("w1"));
        let window = Arc::new(MockOverlayWindowBackend::with_create_failure());
        let sink = Arc::new(MockEventSink::new());
        let manager = OverlayManager::with_backends(
            Arc::clone(&sources) as Arc<dyn OverlaySources>,
            Arc::clone(&window) as Arc<dyn OverlayWindowBackend>,
            Arc::clone(&sink) as Arc<dyn OverlayEventSink>,
        );
        let err = manager.start("w1", true, None).expect_err("criação falha");
        assert_eq!(err.kind, OverlayErrorKind::WindowCreationFailed);
        let status = manager.get_status();
        assert_eq!(status.state, OverlayState::Error);
        assert!(status.session.is_none(), "sem sessão abandonada");
        assert!(!window.created());
        assert_eq!(manager.get_diagnostics().consumer.state, "released", "reserva liberada");
    }

    #[test]
    fn critical_pressure_suspends_overlay() {
        let h = harness();
        start(&h);
        let status = h.manager.apply_resource_state(ResourcePressure::Critical).expect("aplica CRITICAL");
        assert_eq!(status.state, OverlayState::Suspended);
        assert!(!h.window.created(), "janela liberada sob pressão crítica");
        assert_eq!(h.sink.count(OverlayEventKind::ResourceConstrained), 1);
    }

    #[test]
    fn recovery_respects_manual_hidden() {
        let h = harness();
        start(&h);
        h.manager.hide().expect("ocultação manual");
        h.manager.apply_resource_state(ResourcePressure::Critical).expect("CRITICAL");
        // A pressão volta ao normal: a interface NÃO reaparece sozinha.
        h.manager.apply_resource_state(ResourcePressure::Normal).expect("NORMAL");
        assert_eq!(h.manager.get_status().state, OverlayState::Hidden);
        assert!(h.manager.get_status().manual_hidden);
    }

    #[test]
    fn stale_telemetry_flags_unavailability() {
        let h = harness();
        start(&h);
        h.sources.set_telemetry_unavailable(true);
        let snapshot = h.manager.get_snapshot().expect("snapshot existe");
        assert!(snapshot.freshness.stale);
        assert!(!snapshot.freshness.telemetry_available);
        assert!(snapshot.warnings.iter().any(|w| w.contains("Telemetria")));
    }

    #[test]
    fn backend_disconnected_applies_conservative_policy() {
        let h = harness();
        start(&h);
        h.sources.set_backend_connected(false);
        h.manager.report_backend_unavailable(true).expect("notifica");
        let diagnostics = h.manager.get_diagnostics();
        assert!(!diagnostics.backend_connected);
        assert!(diagnostics.telemetry_unavailable);
        assert!(diagnostics.effective_update_hz <= 1.0, "teto conservador de 1 Hz");
    }

    #[test]
    fn invalid_config_is_rejected() {
        let h = harness();
        let bad = OverlayConfig { opacity: 2.0, ..OverlayConfig::default() };
        let err = h.manager.update_config(bad).expect_err("opacidade 2.0");
        assert_eq!(err.kind, OverlayErrorKind::InvalidArgument);
    }

    #[test]
    fn opacity_out_of_bounds_is_rejected_or_normalized() {
        let h = harness();
        // Acima de 1.0: rejeitada.
        let bad = OverlayConfig { opacity: 1.5, ..OverlayConfig::default() };
        assert!(h.manager.update_config(bad).is_err());
        // Abaixo do mínimo efetivo, mas dentro de 0..=1: normalizada.
        let low = OverlayConfig { opacity: 0.05, ..OverlayConfig::default() };
        let effective = h.manager.update_config(low).expect("0.05 é válido");
        assert!((effective.opacity - crate::overlay::overlay_types::MIN_EFFECTIVE_OPACITY).abs() < 1e-9);
    }

    #[test]
    fn geometry_move_and_resize_update_position() {
        let h = harness();
        start(&h);
        let geometry = h
            .manager
            .set_position(OverlayPosition { anchor: OverlayAnchor::BottomRight, offset_x: 0, offset_y: 0, margin_px: 12 })
            .expect("reposiciona");
        assert_eq!(geometry.geometry_revision, 2);
        // Âncora relativa à área cliente da origem (100,80,800×600),
        // não à área útil do monitor (§10.2, Fase 09.1).
        assert_eq!(geometry.x, 100 + 800 - geometry.width as i32 - 12);
        assert_eq!(geometry.y, 80 + 600 - geometry.height as i32 - 12);
        assert_eq!(h.sink.count(OverlayEventKind::GeometryChanged), 2, "start + set_position");
    }

    #[test]
    fn negative_coordinates_and_monitor_switch() {
        let h = harness();
        start(&h);
        // Origem passa para o monitor secundário (x negativo, 150% DPI).
        h.sources.set_source_monitor("DISPLAY2", 144);
        h.manager.on_source_event(OverlaySourceEvent::MonitorChanged);
        let diagnostics = h.manager.get_diagnostics();
        assert_eq!(diagnostics.current_monitor_id.as_deref(), Some("DISPLAY2"));
        assert_eq!(diagnostics.dpi, 144);
        // A posição lógica no secundário é negativa (monitor à esquerda).
        assert!(h.manager.get_status().session.is_some());
        // Geometria recalculada no secundário: x negativo.
        let geometry = {
            let inner = h.manager.lock_inner().expect("lock");
            inner.geometry.clone()
        };
        assert!(geometry.x < 0, "x no secundário deve ser negativo, obteve {}", geometry.x);
        assert_eq!(geometry.monitor_id.as_deref(), Some("DISPLAY2"));
    }

    #[test]
    fn stale_geometry_event_is_discarded() {
        // Revisão de geometria menor que a vigente é descartada: o
        // `set_position` sempre avança a revisão; um segundo
        // `set_position` com a mesma âncora não retrocede.
        let h = harness();
        start(&h);
        let first = h.manager.set_position(OverlayPosition::default()).expect("primeira");
        let second = h.manager.set_position(OverlayPosition::default()).expect("segunda");
        assert!(second.geometry_revision > first.geometry_revision);
        assert!(crate::overlay::overlay_position::is_stale_geometry(first.geometry_revision, second.geometry_revision));
    }

    #[test]
    fn window_outside_work_area_respects_limits() {
        let h = harness();
        start(&h);
        // Deslocamento grande para fora da área útil: contido nos limites.
        let geometry = h
            .manager
            .set_position(OverlayPosition { anchor: OverlayAnchor::TopLeft, offset_x: 8000, offset_y: 8000, margin_px: 12 })
            .expect("reposiciona com contenção");
        let area = WorkArea::from_monitor(&h.sources.monitors()[0]);
        assert!(geometry.x + geometry.width as i32 <= area.x + area.width);
        assert!(geometry.y + geometry.height as i32 <= area.y + area.height);
    }

    #[test]
    fn disconnected_monitor_falls_back_to_primary() {
        let h = harness();
        start(&h);
        // Origem no secundário; o secundário some do inventário.
        h.sources.set_source_monitor("DISPLAY2", 144);
        h.sources.set_monitors(vec![h.sources.monitors()[0].clone()]);
        h.manager.on_source_event(OverlaySourceEvent::MonitorChanged);
        let diagnostics = h.manager.get_diagnostics();
        assert_eq!(diagnostics.current_monitor_id.as_deref(), Some("DISPLAY1"));
    }

    #[test]
    fn inactive_overlay_emits_no_updates() {
        let h = harness();
        h.manager.tick();
        assert_eq!(h.sink.count(OverlayEventKind::SnapshotUpdated), 0);
        assert!(h.manager.get_snapshot().is_none());
    }

    #[test]
    fn hidden_overlay_has_reduced_consumption() {
        let h = harness();
        start(&h);
        h.manager.hide().expect("oculta");
        h.manager.tick();
        assert_eq!(h.sink.count(OverlayEventKind::SnapshotUpdated), 0, "oculto: sem snapshots");
    }

    #[test]
    fn repeated_restarts_do_not_accumulate() {
        let h = harness();
        for _ in 0..5 {
            start(&h);
            h.manager.stop().expect("encerra");
        }
        assert_eq!(h.window.destroy_calls(), 5);
        assert_eq!(h.manager.get_diagnostics().restarts, 4);
        assert!(!h.window.created());
        assert_eq!(h.manager.get_status().state, OverlayState::Stopped);
    }

    #[test]
    fn authorization_revoked_hides_and_invalidates_immediately() {
        let h = harness();
        start(&h);
        h.manager.on_source_event(OverlaySourceEvent::AuthorizationRevoked);
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Stopped);
        assert!(status.session.is_none());
        assert!(!h.window.created());
        assert_eq!(h.sink.count(OverlayEventKind::AuthorizationRevoked), 1);
        assert_eq!(h.sink.count(OverlayEventKind::SessionEnded), 1);
    }

    #[test]
    fn capture_ended_ends_bound_overlay() {
        let h = harness();
        h.sources.set_capture_session(Some("cap-1".to_string()), 1);
        start(&h);
        assert!(h.manager.get_status().session.as_ref().and_then(|s| s.capture_session_id.clone()).is_some());
        h.sources.set_capture_session(None, 1);
        h.manager.tick();
        assert_eq!(h.manager.get_status().state, OverlayState::Stopped);
    }

    #[test]
    fn capture_paused_flags_snapshot_not_state() {
        let h = harness();
        // Sessão vinculada (§13.2): só ela carrega estado de captura.
        h.sources.set_capture_session(Some("cap-1".to_string()), 1);
        start(&h);
        h.sources.set_capture_state(CaptureState::Paused);
        h.manager.tick();
        // A pausa não encerra nem oculta o overlay: o snapshot indica a pausa.
        assert_eq!(h.manager.get_status().state, OverlayState::Visible);
        let snapshot = h.manager.get_snapshot().expect("snapshot");
        assert!(snapshot.capture.paused);
        assert!(snapshot.warnings.iter().any(|w| w.contains("pausada")));
    }

    #[test]
    fn shutdown_destroys_window_before_dependents() {
        let h = harness();
        start(&h);
        h.manager.shutdown();
        assert!(!h.window.created());
        assert_eq!(h.manager.get_status().state, OverlayState::Stopped);
        assert_eq!(h.manager.get_diagnostics().consumer.state, "released");
    }

    #[test]
    fn snapshot_sequence_is_monotonic() {
        let h = harness();
        start(&h);
        let first = h.manager.get_snapshot().expect("snapshot 1");
        let second = h.manager.get_snapshot().expect("snapshot 2");
        assert!(second.sequence > first.sequence);
        assert_eq!(first.session_id, second.session_id);
        assert_eq!(first.generation, second.generation);
    }

    // --- Regressão Fase 09.1 (§20) ---

    #[test]
    fn start_blocked_under_critical_pressure() {
        let h = harness();
        h.manager.apply_resource_state(ResourcePressure::Critical).expect("aplica CRITICAL");
        let err = h.manager.start("w1", true, None).expect_err("start sob crítica");
        assert_eq!(err.kind, OverlayErrorKind::InvalidState);
        assert!(!h.window.created(), "janela não pode nascer sob pressão crítica");
        assert_eq!(h.manager.get_status().state, OverlayState::Idle);
    }

    #[test]
    fn show_blocked_under_critical_pressure() {
        let h = harness();
        start(&h);
        h.manager.apply_resource_state(ResourcePressure::Critical).expect("aplica CRITICAL");
        assert_eq!(h.manager.get_status().state, OverlayState::Suspended);
        assert!(!h.window.created(), "janela liberada sob pressão crítica");
        let err = h.manager.show().expect_err("show sob crítica");
        assert_eq!(err.kind, OverlayErrorKind::InvalidState);
        assert!(!h.window.created(), "show não recria sob pressão crítica");
        assert_eq!(h.manager.get_status().state, OverlayState::Suspended);
    }

    #[test]
    fn critical_pressure_suspends_overlay_regardless_of_provider() {
        // §8: as isenções `!is_live` foram removidas — a política é
        // idêntica para o provedor live e para o simulado: o mesmo
        // código é exercitado aqui e em produção. A confirmação com o
        // provedor live real é a homologação no Windows (§21).
        let h = harness();
        start(&h);
        let status = h.manager.apply_resource_state(ResourcePressure::Critical).expect("aplica CRITICAL");
        assert_eq!(status.state, OverlayState::Suspended);
        assert!(!h.window.created(), "janela liberada sob pressão crítica");
        // Recuperação: a janela volta quando a pressão normaliza.
        let status = h.manager.apply_resource_state(ResourcePressure::Normal).expect("aplica NORMAL");
        assert_eq!(status.state, OverlayState::Visible);
        assert!(h.window.created());
    }

    #[test]
    fn insufficient_budget_refuses_window_creation() {
        let h = harness();
        // 40 MiB concedidos < 50 MiB estimados (§9.1).
        h.manager.set_granted_budget(Some(40 * 1024 * 1024), None).expect("concessão");
        let err = h.manager.start("w1", true, None).expect_err("orçamento insuficiente");
        assert_eq!(err.kind, OverlayErrorKind::ResourceExhausted);
        assert!(!h.window.created());
        assert_eq!(h.manager.get_status().state, OverlayState::Idle);
    }

    #[test]
    fn old_grant_discarded_by_new_grant() {
        let h = harness();
        h.manager.set_granted_budget(Some(40 * 1024 * 1024), None).expect("concessão 40 MiB");
        assert!(h.manager.start("w1", true, None).is_err(), "concessão antiga insuficiente recusa");
        // Só a concessão vigente conta: 80 MiB admitem a criação.
        h.manager.set_granted_budget(Some(80 * 1024 * 1024), None).expect("concessão 80 MiB");
        let session = start(&h);
        assert_eq!(session.window_id, "w1");
        assert!(h.window.created());
    }

    #[test]
    fn new_generation_invalidates_previous_authorization() {
        // §13.1: autorizada 1, snapshot 2, seleção vigente 2 → REJEITA
        // (a condição antiga aceitava, porque 2 == 2).
        let h = harness();
        start(&h);
        h.sources.set_selection_generation(2);
        h.manager.tick();
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Stopped, "nova geração invalida a autorização anterior");
        assert!(status.session.is_none());
    }

    #[test]
    fn revocation_during_publication_discards_old_data() {
        let h = harness();
        start(&h);
        h.manager.tick();
        assert_eq!(h.sink.count(OverlayEventKind::SnapshotUpdated), 1, "um snapshot publicado");
        h.manager.on_source_event(OverlaySourceEvent::AuthorizationRevoked);
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Stopped);
        assert!(status.session.is_none());
        assert!(h.manager.get_snapshot().is_none(), "dados antigos descartados após revogação");
        assert!(h.manager.get_diagnostics().snapshot_age_ms.is_none(), "idade do snapshot limpa");
    }

    #[test]
    fn move_without_resize_updates_position() {
        // §10.2: a origem move 155/85 sem redimensionar — o tick tem
        // de perceber só por X/Y.
        let h = harness();
        start(&h);
        let before = {
            let inner = h.manager.lock_inner().expect("lock");
            inner.geometry.clone()
        };
        assert_eq!((before.x, before.y), (112, 92));
        h.sources.set_source_position(255, 165);
        h.manager.tick();
        let after = {
            let inner = h.manager.lock_inner().expect("lock");
            inner.geometry.clone()
        };
        assert_eq!((after.x, after.y), (267, 177), "deslocamento de 155/85 percebido sem redimensionar");
        assert_eq!(after.geometry_revision, before.geometry_revision + 1);
        assert_eq!(h.sink.count(OverlayEventKind::GeometryChanged), 2, "start + tick");
    }

    #[test]
    fn dynamic_dpi_change_keeps_position_consistent() {
        let h = harness();
        start(&h);
        h.sources.set_source_monitor("DISPLAY2", 144);
        h.manager.on_source_event(OverlaySourceEvent::MonitorChanged);
        let geometry = {
            let inner = h.manager.lock_inner().expect("lock");
            inner.geometry.clone()
        };
        assert_eq!(geometry.monitor_id.as_deref(), Some("DISPLAY2"));
        assert_eq!(geometry.dpi, 144);
        assert!(geometry.x < 0, "x no secundário deve ser negativo, obteve {}", geometry.x);
        assert!(geometry.x + geometry.width as i32 <= 0, "contido na área útil do secundário");
        assert!(geometry.y >= 0);
    }

    #[test]
    fn start_without_monitor_refuses_creation() {
        // §10.2: sem monitor, não criar — nunca inventar 1920×1080.
        let h = harness();
        h.sources.set_monitors(vec![]);
        let err = h.manager.start("w1", true, None).expect_err("sem monitor");
        assert_eq!(err.kind, OverlayErrorKind::InvalidSource);
        assert!(!h.window.created());
        assert_eq!(h.manager.get_status().state, OverlayState::Idle);
    }

    #[test]
    fn informative_mode_does_not_block_interaction() {
        // §12: informativo = click-through + sem foco; interativo = o
        // inverso; desativar o interativo libera foco e interação.
        let h = harness();
        start(&h);
        assert!(h.window.ignore_cursor_events(), "informativo: click-through ativo");
        assert!(!h.window.focusable(), "informativo: sem foco");
        h.manager.set_mode(OverlayMode::Interactive).expect("modo interativo");
        assert!(!h.window.ignore_cursor_events(), "interativo: click-through desativado");
        assert!(h.window.focusable(), "interativo: com foco");
        h.manager.set_mode(OverlayMode::Informative).expect("volta a informativo");
        assert!(h.window.ignore_cursor_events(), "interativo desativado: click-through de volta");
        assert!(!h.window.focusable(), "interativo desativado: foco liberado");
    }

    #[test]
    fn focus_change_updates_always_on_top() {
        // §12: `always_on_top` acompanha a origem em primeiro plano.
        let h = harness();
        start(&h);
        assert!(h.window.always_on_top(), "origem em primeiro plano");
        h.sources.set_source_focused(false);
        h.manager.tick();
        assert!(!h.window.always_on_top(), "origem fora do primeiro plano");
        h.sources.set_source_focused(true);
        h.manager.tick();
        assert!(h.window.always_on_top(), "origem de volta ao primeiro plano");
    }

    #[test]
    fn diagnostic_session_never_adopts_later_capture() {
        // §13.2: sessão de diagnóstico não adota captura iniciada depois.
        let h = harness();
        let session = start(&h);
        assert_eq!(session.kind, OverlaySessionKind::Diagnostic);
        h.sources.set_capture_session(Some("cap-1".to_string()), 1);
        h.manager.tick();
        let status = h.manager.get_status();
        assert_eq!(status.state, OverlayState::Visible, "diagnóstico não termina com a captura");
        assert!(status.session.as_ref().and_then(|s| s.capture_session_id.clone()).is_none(), "diagnóstico não adota a captura");
        let snapshot = h.manager.get_snapshot().expect("snapshot");
        assert!(snapshot.capture_state.is_none(), "sem estado de captura no diagnóstico");
    }

    #[test]
    fn bound_session_ends_when_capture_changes_generation() {
        // §13.2: a captura vinculada trocou de geração → o vínculo não
        // vale mais.
        let h = harness();
        h.sources.set_capture_session(Some("cap-1".to_string()), 1);
        start(&h);
        h.sources.set_capture_session(Some("cap-1".to_string()), 2);
        h.manager.tick();
        assert_eq!(h.manager.get_status().state, OverlayState::Stopped);
        assert!(h.manager.get_status().session.is_none());
    }

    #[test]
    fn config_applied_in_floating_window_carries_effective_config() {
        // §18: o evento de configuração carrega a EFETIVA aplicada
        // (não o padrão) e a revisão oficial avança.
        let h = harness();
        start(&h);
        let revision_before = h.manager.get_status().revision;
        let effective = h
            .manager
            .update_config(OverlayConfig { opacity: 0.5, ..OverlayConfig::default() })
            .expect("config válida");
        assert!((effective.opacity - 0.5).abs() < 1e-9);
        let config_event = h
            .sink
            .emitted()
            .iter()
            .rev()
            .find(|e| e.event == OverlayEventKind::ConfigurationChanged)
            .expect("evento de configuração")
            .clone();
        assert!(config_event.revision > revision_before, "revisão oficial avançou");
        let effective_opacity = config_event.detail["effective"]["opacity"]
            .as_f64()
            .expect("opacidade efetiva no evento");
        assert!((effective_opacity - 0.5).abs() < 1e-9, "a flutuante recebe a efetiva, não o padrão");
    }

    #[test]
    fn destroy_failure_preserves_handle_and_records_error() {
        // §19: falha na destruição — a referência é preservada, o erro
        // é registrado, o estado vai a Error (não a Stopped), e uma
        // nova tentativa destrói.
        let sources = Arc::new(MockOverlaySources::with_valid_source("w1"));
        let window = Arc::new(MockOverlayWindowBackend::with_destroy_failure());
        let sink = Arc::new(MockEventSink::new());
        let manager = OverlayManager::with_backends(
            Arc::clone(&sources) as Arc<dyn OverlaySources>,
            Arc::clone(&window) as Arc<dyn OverlayWindowBackend>,
            Arc::clone(&sink) as Arc<dyn OverlayEventSink>,
        );
        manager.start("w1", true, None).expect("início");
        let stopped = manager.stop().expect("encerrar");
        assert_eq!(stopped.state, OverlayState::Error, "falha na destruição vai a Error, não a Stopped");
        assert!(stopped.session.is_some(), "sessão preservada para nova tentativa");
        assert!(window.created(), "referência da janela preservada");
        assert!(window.destroy_calls() >= 1);
        assert!(manager.get_diagnostics().last_error.is_some(), "erro registrado");
        // Nova tentativa após corrigir a falha: destrói e encerra.
        if let Ok(mut state) = window.state.lock() {
            state.fail_destroy = false;
        }
        let stopped = manager.stop().expect("encerrar de novo");
        assert_eq!(stopped.state, OverlayState::Stopped);
        assert!(stopped.session.is_none());
        assert!(!window.created());
    }

    #[test]
    fn shutdown_with_blocked_thread_is_bounded() {
        // §19: encerramento com a thread de fundo bloqueada — o join
        // tem timeout explícito (5 s): `StopTimeout`, handle mantido
        // para nova tentativa; o segundo `shutdown()` conclui.
        let sources = Arc::new(MockOverlaySources::with_valid_source("w1"));
        let window = Arc::new(MockOverlayWindowBackend::new());
        let sink = Arc::new(MockEventSink::new());
        let manager = Arc::new(OverlayManager::with_backends(
            Arc::clone(&sources) as Arc<dyn OverlaySources>,
            Arc::clone(&window) as Arc<dyn OverlayWindowBackend>,
            Arc::clone(&sink) as Arc<dyn OverlayEventSink>,
        ));
        manager.start("w1", true, None).expect("início");
        manager.start_background_tasks();
        std::thread::sleep(Duration::from_millis(15));
        // Bloqueia o bloqueio interno: o tick fica parado no lock.
        let guard = manager.lock_inner().expect("lock");
        let started = Instant::now();
        manager.shutdown();
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(400), "o shutdown esperou o timeout limitado, levou {elapsed:?}");
        assert!(elapsed < Duration::from_secs(8), "shutdown limitado por timeout, levou {elapsed:?}");
        assert!(matches!(manager.shutdown_state(), OverlayShutdownState::StopTimeout | OverlayShutdownState::StopFailed));
        assert!(manager.shutdown_timeout_count() <= 1);
        drop(guard);
        manager.shutdown();
        assert_eq!(manager.shutdown_state(), OverlayShutdownState::Stopped);
        assert_eq!(manager.get_status().state, OverlayState::Stopped);
        assert!(!window.created());
    }
}
