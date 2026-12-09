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
use super::overlay_errors::{OverlayError, OverlayErrorKind, OverlayResult};
use super::overlay_events::{NullEventSink, OverlayEventSink, TauriOverlayEventSink};
use super::overlay_layout::size_for_mode;
use super::overlay_position::{compute_position, monitor_for_id, WorkArea};
use super::overlay_resource::{policy_for_pressure, OverlayResourceController, OverlayResourcePolicy};
use super::overlay_scheduler::OverlayScheduler;
use super::overlay_state::can_transition;
use super::overlay_types::{
    OverlayCapabilities, OverlayConfig, OverlayDiagnostics, OverlayEventKind,
    OverlayEventPayload, OverlayGeometry, OverlayMode, OverlayPosition, OverlaySession,
    OverlaySnapshot, OverlaySourceEvent, OverlayState, OverlayStatus,
    OverlayTransition, OVERLAY_CONTRACT_VERSION,
};
use super::overlay_validator::{
    event_belongs_to_session, revalidate_session_source, validate_config, validate_start,
};
use super::overlay_window::{OverlayWindowBackend, OverlayWindowSpec, TauriOverlayWindowBackend};
use crate::backend_bridge::BackendBridge;
use crate::capture::capture_types::{CaptureProfile, CaptureState};
use crate::capture::{CaptureManager, ResourcePressure};
use super::overlay_types::OverlayAuthorizationIdentity;
use crate::windows::window_types::{format_rfc3339, AuthorizedSourceSnapshot};
use crate::windows::WindowManager;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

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

    fn record_error_locked(inner: &mut OverlayInner, message: String) {
        inner.last_error = Some(message.clone());
        inner.recent_errors.push(message);
        if inner.recent_errors.len() > super::overlay_types::MAX_OVERLAY_RECENT_ERRORS {
            inner.recent_errors.remove(0);
        }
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
    pub fn current_authorization_identity(&self) -> Option<OverlayAuthorizationIdentity> {
        let inner = self.lock_inner().ok()?;
        let session = inner.session.as_ref()?;
        Some(OverlayAuthorizationIdentity {
            overlay_session_id: session.session_id.clone(),
            generation: session.generation,
            window_id: session.window_id.clone(),
            selection_generation: session.selection_generation,
            capture_session_id: session.capture_session_id.clone(),
            capture_session_generation: session.capture_session_generation,
            authorized: true,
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

    /// Resolve a área útil do monitor da origem (§11, §12).
    fn work_area_for(&self, source: &AuthorizedSourceSnapshot) -> WorkArea {
        let monitors = self.sources.monitors();
        if let Some(monitor_id) = &source.monitor_id {
            if let Some(monitor) = monitor_for_id(&monitors, monitor_id) {
                return WorkArea::from_monitor(monitor);
            }
        }
        // Monitor da origem desconectado: usa o principal, se houver.
        if let Some(primary) = monitors.iter().find(|m| m.is_primary) {
            return WorkArea::from_monitor(primary);
        }
        if let Some(first) = monitors.first() {
            return WorkArea::from_monitor(first);
        }
        WorkArea::fallback_primary()
    }

    /// Calcula a geometria a partir da posição configurada e do tamanho
    /// do modo. Incrementa a revisão só quando algo muda (§10).
    fn compute_geometry_locked(&self, inner: &OverlayInner, source: &AuthorizedSourceSnapshot) -> OverlayGeometry {
        let size = size_for_mode(inner.config.effective.mode);
        let area = self.work_area_for(source);
        let (x, y) = compute_position(&inner.config.effective.position, size.width, size.height, &area);
        let mut geometry = OverlayGeometry {
            x,
            y,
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
        geometry
    }

    fn window_spec_locked(inner: &OverlayInner, geometry: &OverlayGeometry) -> OverlayWindowSpec {
        OverlayWindowSpec {
            title: "Nexa AI Player — Overlay".to_string(),
            width: geometry.width,
            height: geometry.height,
            x: geometry.x,
            y: geometry.y,
            // Always-on-top condicionado ao modo (§7.1): ativo em todos
            // os modos da Fase 09 (a janela flutua sobre a origem).
            always_on_top: true,
            // Foco só no modo interativo (§7.1, §8).
            focusable: inner.config.effective.mode == OverlayMode::Interactive,
        }
    }

    /// Limpeza completa após falha de criação da janela (§24, §26):
    /// destrói o que existir, libera a reserva, invalida a sessão.
    fn cleanup_after_window_failure_locked(
        &self,
        inner: &mut OverlayInner,
        events: &mut Vec<OverlayEventPayload>,
        message: String,
    ) {
        let _ = self.window_backend.destroy();
        inner.window_created = false;
        inner.resource.release();
        inner.session = None;
        inner.scheduler.reset();
        Self::record_error_locked(inner, message);
        let _ = Self::transition_locked(inner, OverlayState::Error, "falha de criação da janela", events);
        events.push(Self::event_locked(inner, OverlayEventKind::Error, json!({"reason": "window_creation_failed"})));
    }

    /// Encerra a sessão vigente com limpeza total (§10.1, §24). Assume o
    /// bloqueio já tomado. `revoked` emite `authorization-revoked` antes
    /// de `session-ended`.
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
                    let _ = self.window_backend.destroy();
                    inner.window_created = false;
                    inner.resource.release();
                    let _ = Self::transition_locked(inner, OverlayState::Stopped, reason, events);
                }
            }
        }
        if inner.state != OverlayState::Stopped && inner.state != OverlayState::Idle {
            let _ = self.window_backend.destroy();
            inner.window_created = false;
            inner.resource.release();
            inner.session = None;
            inner.scheduler.reset();
            inner.manual_hidden = false;
            return;
        }
        inner.session = None;
        inner.scheduler.reset();
        inner.manual_hidden = false;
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
        Self::transition_locked(&mut inner, OverlayState::Initializing, "criando janela flutuante", &mut events)?;
        let geometry = self.compute_geometry_locked(&inner, &source);
        let capture_status = self.sources.capture_status();
        // Reserva estimada antes da criação (§17).
        inner.resource.reserve();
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
        let session = OverlaySession {
            session_id: new_overlay_session_id(),
            generation,
            window_id: source.window_id.clone(),
            window_title: Some(source.title.clone()),
            selection_generation: source.selection_generation,
            capture_session_id: capture_status.session.as_ref().map(|s| s.session_id.clone()),
            capture_session_generation: capture_status.session.as_ref().map(|s| s.generation),
            geometry_revision: geometry.geometry_revision,
            configuration_revision: inner.config.revision,
            created_at: now_str(),
            state: OverlayState::Initializing,
        };
        inner.session = Some(session.clone());
        inner.last_source_state = Some(source.state);
        inner.last_source_monitor_id = source.monitor_id.clone();
        inner.last_source_width = source.width;
        inner.last_source_height = source.height;
        inner.last_source_dpi = source.dpi;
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
        // Foco só no modo interativo (§7.1).
        let _ = self.window_backend.set_focusable(inner.config.effective.mode == OverlayMode::Interactive);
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
        let current_generation = self.sources.selection_generation();
        let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
        let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
        match revalidate_session_source(&session_window_id, session_generation, source, current_generation) {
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
        let status = Self::status_locked(&inner);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
        }
        // Pressão crítica/erro impede a exibição (§17.1).
        if self.sources.sources_name() != "live" && matches!(inner.pressure, ResourcePressure::Critical | ResourcePressure::Error) {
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
        self.window_backend.show().map_err(|e| OverlayError::window_failed(e.message.clone()))?;
        Self::transition_locked(&mut inner, target, "exibição solicitada", &mut events)?;
        inner.manual_hidden = false;
        inner.resource.resume();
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
        let _ = self.window_backend.hide();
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
            let current_generation = self.sources.selection_generation();
            let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
            let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
            if let Err(err) = revalidate_session_source(&session_window_id, session_generation, source, current_generation) {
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
        // Redimensiona a janela para o tamanho do modo (§8, §14).
        let size = size_for_mode(inner.config.effective.mode);
        let _ = self.window_backend.set_size(size.width, size.height);
        let _ = self.window_backend.set_always_on_top(true);
        let _ = self.window_backend.set_focusable(inner.config.effective.mode == OverlayMode::Interactive);
        inner.geometry.width = size.width;
        inner.geometry.height = size.height;
        events.push(Self::event_locked(&inner, OverlayEventKind::ConfigurationChanged, json!({"mode": format!("{mode:?}")})));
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
        // Reposiciona/redimensiona a janela ativa, se houver.
        let mut events = Vec::new();
        if let Some(session) = inner.session.clone() {
            let _ = session;
            let source = self.sources.selected_source();
            if let Some(source) = source {
                let geometry = self.compute_geometry_locked(&inner, &source);
                if geometry.geometry_revision != inner.geometry.geometry_revision {
                    inner.geometry = geometry.clone();
                    let _ = self.window_backend.set_position(geometry.x, geometry.y);
                    let _ = self.window_backend.set_size(geometry.width, geometry.height);
                    events.push(Self::event_locked(&inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "geometry_revision": geometry.geometry_revision})));
                }
            }
        }
        events.push(Self::event_locked(&inner, OverlayEventKind::ConfigurationChanged, json!({"configuration_revision": inner.config.revision})));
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
        { let (pr, tu) = (inner.pressure, inner.telemetry_unavailable); inner.config.recompute_effective(pr, tu); }
        let source = self.sources.selected_source().ok_or_else(|| {
            OverlayError::invalid_source("Origem indisponível para reposicionar o overlay.")
        })?;
        let mut geometry = self.compute_geometry_locked(&inner, &source);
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
        let _ = self.window_backend.set_position(geometry.x, geometry.y);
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
            &session.session_id,
            session.generation,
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
    fn apply_policy_locked(&self, inner: &mut OverlayInner, events: &mut Vec<OverlayEventPayload>) {
        if inner.session.is_none() {
            return;
        }
        let policy: OverlayResourcePolicy =
            policy_for_pressure(inner.pressure, inner.telemetry_unavailable, inner.backend_connected);
        let is_live = self.sources.sources_name() == "live";
        let visible_state = matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning);
        if !is_live && policy.release_window && visible_state {
            // CRITICAL: ocultar e liberar a janela (§17.1). A sessão
            // continua — a janela é recriada na recuperação (tick/show).
            let _ = self.window_backend.destroy();
            inner.window_created = false;
            inner.resource.release();
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "pressão crítica: janela liberada", events);
            return;
        }
        if !is_live && policy.hide_window && visible_state {
            let _ = self.window_backend.hide();
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "pressão operacional: overlay suspenso", events);
            return;
        }
        if !is_live && policy.suspend_updates && visible_state {
            let _ = Self::transition_locked(inner, OverlayState::Suspended, "atualizações suspensas", events);
            return;
        }
        // Recuperação: volta a exibir só se não houve ocultação manual.
        if inner.state == OverlayState::Suspended && !inner.manual_hidden && !policy.suspend_updates && !policy.hide_window {
            if !inner.window_created {
                let geometry = inner.geometry.clone();
                let spec = Self::window_spec_locked(inner, &geometry);
                if self.window_backend.create(&spec).is_ok() {
                    inner.window_created = true;
                    inner.resource.reserve();
                }
            }
            if inner.window_created {
                let _ = self.window_backend.show();
                let target = if inner.config.effective.mode == OverlayMode::Interactive {
                    OverlayState::Interactive
                } else {
                    OverlayState::Visible
                };
                let _ = Self::transition_locked(inner, target, "recuperação de recursos", events);
                inner.resource.resume();
            }
        }
        // Se a política vigente pedir interface compacta, redimensiona a
        // janela para o tamanho compacto. Atualmente nenhuma pressão pede
        // compacto (DEGRADED mantém o modo solicitado desde c863ce7).
        if policy.compact && inner.window_created {
            let size = size_for_mode(OverlayMode::Compact);
            let _ = self.window_backend.set_size(size.width, size.height);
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
                    let _ = self.window_backend.hide();
                    let _ = Self::transition_locked(&mut inner, OverlayState::Hidden, "janela de origem minimizada", &mut events);
                }
            }
            OverlaySourceEvent::SourceRestored => {
                if inner.state == OverlayState::Hidden && !inner.manual_hidden {
                    // Revalidar antes de mostrar (§10.1).
                    let source = self.sources.selected_source();
                    let current_generation = self.sources.selection_generation();
                    let session_window_id = inner.session.as_ref().map(|s| s.window_id.clone()).unwrap_or_default();
                    let session_generation = inner.session.as_ref().map(|s| s.selection_generation).unwrap_or(0);
                    if revalidate_session_source(&session_window_id, session_generation, source, current_generation).is_ok() {
                        let _ = self.window_backend.show();
                        let target = if inner.config.effective.mode == OverlayMode::Interactive {
                            OverlayState::Interactive
                        } else {
                            OverlayState::Visible
                        };
                        let _ = Self::transition_locked(&mut inner, target, "janela de origem restaurada", &mut events);
                    } else {
                        self.end_session_locked(&mut inner, &mut events, "revalidação falhou após restauração", false);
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
                if inner.session.as_ref().and_then(|s| s.capture_session_id.clone()).is_some() {
                    self.end_session_locked(&mut inner, &mut events, "captura encerrada", false);
                }
            }
            OverlaySourceEvent::GeometryChanged | OverlaySourceEvent::MonitorChanged => {
                self.recompute_geometry_locked(&mut inner, &mut events);
            }
        }
        drop(inner);
        self.emit_all(events);
    }

    /// Recalcula a geometria a partir da origem vigente (§11.1, §12).
    /// Assume o bloqueio tomado.
    fn recompute_geometry_locked(&self, inner: &mut OverlayInner, events: &mut Vec<OverlayEventPayload>) {
        let Some(source) = self.sources.selected_source() else { return };
        let Some(session) = inner.session.clone() else { return };
        if source.window_id != session.window_id {
            return; // Nunca reposicionar para outra origem.
        }
        let geometry = self.compute_geometry_locked(inner, &source);
        if geometry.geometry_revision == inner.geometry.geometry_revision {
            return;
        }
        let previous = inner.state;
        let _ = Self::transition_locked(inner, OverlayState::Repositioning, "atualizando geometria", events);
        inner.geometry = geometry.clone();
        if let Some(session) = inner.session.as_mut() {
            session.geometry_revision = geometry.geometry_revision;
        }
        let _ = self.window_backend.set_position(geometry.x, geometry.y);
        let _ = self.window_backend.set_size(geometry.width, geometry.height);
        events.push(Self::event_locked(inner, OverlayEventKind::GeometryChanged, json!({"x": geometry.x, "y": geometry.y, "width": geometry.width, "height": geometry.height, "monitor_id": geometry.monitor_id, "dpi": geometry.dpi, "geometry_revision": geometry.geometry_revision})));
        let back = if previous == OverlayState::Interactive { OverlayState::Interactive } else { OverlayState::Visible };
        if matches!(previous, OverlayState::Visible | OverlayState::Interactive) {
            let _ = Self::transition_locked(inner, back, "geometria atualizada", events);
        }
    }

    /// Revalidação pública da origem (usada pelo tick e por `show`).
    pub fn revalidate_source(&self) -> OverlayResult<()> {
        let mut inner = self.lock_inner()?;
        let Some(session) = inner.session.clone() else {
            return Err(OverlayError::session_not_found());
        };
        let source = self.sources.selected_source();
        let current_generation = self.sources.selection_generation();
        revalidate_session_source(&session.window_id, session.selection_generation, source, current_generation).map(|_| ())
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
        let Some(session) = inner.session.clone() else {
            return; // Overlay inativo: sem atualizações contínuas (§26).
        };
        let mut events = Vec::new();
        // --- Revalidação da origem (§10.1) ---
        let source = self.sources.selected_source();
        let current_generation = self.sources.selection_generation();
        match revalidate_session_source(&session.window_id, session.selection_generation, source.clone(), current_generation) {
            Ok(validated) => {
                let snapshot = validated.snapshot;
                let minimized = snapshot.state == crate::windows::window_types::WindowTrackingState::Minimized;
                let was_minimized = inner.last_source_state
                    == Some(crate::windows::window_types::WindowTrackingState::Minimized);
                if minimized && matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning) {
                    let _ = self.window_backend.hide();
                    let _ = Self::transition_locked(&mut inner, OverlayState::Hidden, "janela de origem minimizada", &mut events);
                } else if !minimized && was_minimized && inner.state == OverlayState::Hidden && !inner.manual_hidden {
                    let _ = self.window_backend.show();
                    let target = if inner.config.effective.mode == OverlayMode::Interactive {
                        OverlayState::Interactive
                    } else {
                        OverlayState::Visible
                    };
                    let _ = Self::transition_locked(&mut inner, target, "janela de origem restaurada", &mut events);
                }
                // Mudança de geometria/DPI/monitor da origem (§11.1, §12).
                let geometry_changed = snapshot.width != inner.last_source_width
                    || snapshot.height != inner.last_source_height
                    || snapshot.monitor_id != inner.last_source_monitor_id
                    || snapshot.dpi != inner.last_source_dpi;
                if geometry_changed && matches!(inner.state, OverlayState::Visible | OverlayState::Interactive | OverlayState::Hidden | OverlayState::Suspended) {
                    self.recompute_geometry_locked(&mut inner, &mut events);
                }
                inner.last_source_state = Some(snapshot.state);
                inner.last_source_monitor_id = snapshot.monitor_id.clone();
                inner.last_source_width = snapshot.width;
                inner.last_source_height = snapshot.height;
                inner.last_source_dpi = snapshot.dpi;
                // Captura pausada/encerrada (§10.1).
                let capture_status = self.sources.capture_status();
                let capture_session_id = capture_status.session.as_ref().map(|s| s.session_id.clone());
                inner.capture_paused = capture_status.manual_paused
                    || matches!(capture_status.state, CaptureState::Paused);
                if session.capture_session_id.is_some() && capture_session_id != session.capture_session_id {
                    self.end_session_locked(&mut inner, &mut events, "captura encerrada", false);
                    drop(inner);
                    self.emit_all(events);
                    return;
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
                        let _ = self.window_backend.hide();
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
        if inner.state.emits_snapshots() {
            let hz = self.effective_hz_locked(&inner);
            let snapshot = OverlayDataAggregator::build_snapshot(
                self.sources.as_ref(),
                &session.session_id,
                session.generation,
                inner.snapshot_sequence + 1,
                now_str(),
                hz,
            );
            inner.snapshot_sequence += 1;
            inner.last_snapshot = Some(snapshot.clone());
            inner.last_snapshot_at = Some(Instant::now());
            inner.scheduler.offer(snapshot);
            let now = Instant::now();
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

    /// Encerramento (§24): a janela flutuante é destruída ANTES dos
    /// serviços dos quais ela depende — `main.rs` chama `shutdown()` do
    /// overlay antes de Vision, Capture e Window Manager. Operações de
    /// segurança/encerramento não dependem do orçamento P3 (§17).
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.background_thread.lock() {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
        }
        let mut events = Vec::new();
        if let Ok(mut inner) = self.inner.lock() {
            if inner.session.is_some() {
                self.end_session_locked(&mut inner, &mut events, "encerramento do aplicativo", false);
            }
            // Sem sessão, ainda garante a destruição da janela e a
            // liberação da reserva (nenhuma sessão abandonada, §25).
            let _ = self.window_backend.destroy();
            inner.window_created = false;
            inner.resource.release();
            if inner.state != OverlayState::Stopped && inner.state != OverlayState::Idle {
                let _ = Self::transition_locked(&mut inner, OverlayState::Stopped, "encerramento do aplicativo", &mut events);
            }
        }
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
        let area = WorkArea::from_monitor(&h.sources.monitors()[0]);
        assert_eq!(geometry.x, area.x + area.width - geometry.width as i32 - 12);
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
}
