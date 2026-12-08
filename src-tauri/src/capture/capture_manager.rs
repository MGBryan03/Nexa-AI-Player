//! Native Capture Manager — Fase 08 (itens 7, 10–20).
//!
//! Orquestrador Rust da captura visual em tempo real: depende do Window
//! Manager (identidade, geometria, disponibilidade), do provedor de
//! captura (WGC no Windows, simulado nos testes), do Frame Buffer, do
//! Frame Scheduler, do Capture Validator, do Capture Statistics e do
//! Resource Controller (via `apply_resource_state`).
//!
//! Garantias:
//! - Uma única sessão ativa por vez (item 25: inicializações simultâneas
//!   → uma única sessão ativa).
//! - A seleção de uma janela NUNCA inicia captura automaticamente —
//!   `start` exige `authorized: true` (ação explícita do usuário, item 10).
//! - A captura nunca migra silenciosamente para outra janela: a origem é
//!   revalidada a cada tick e qualquer divergência encerra a sessão.
//! - Pausa manual ou revogação de autorização nunca é anulada
//!   automaticamente pelo controlador de recursos (item 16).
//! - Nenhuma sessão abandonada: todo encerramento (normal, erro ou
//!   shutdown) libera provedor, buffers e transporte.
//! - Quadros de sessões anteriores são descartados (a validação de
//!   dimensões é feita contra a configuração atual, item 17).
//! - Nenhum quadro trafega por eventos JSON; a prévia é binária, limitada
//!   e sob demanda (item 19).

use super::capture_engine::{CaptureProvider, CaptureSessionHandle, CaptureSessionRequest, RawCaptureFrame};
use super::capture_errors::{CaptureError, CaptureResult};
use super::capture_session::CaptureSession;
use super::capture_statistics::CaptureStatisticsEngine;
use super::capture_types::{
    format_rfc3339, scale_to_limit, CaptureCapabilities, CaptureConfig, CaptureDiagnostics, CaptureEventKind,
    CaptureEventPayload, CaptureSessionInfo, CaptureState, CaptureStatistics, CaptureStatus, CaptureTransition,
    FrameAvailability, PixelFormat, PreviewFrame, ResourcePressure, MAX_EVENT_HISTORY, MAX_RECENT_ERRORS,
};
use super::capture_validator::{revalidate_source, validate_source, AuthorizedSource, SourceCheck};
use super::capture_wgc::WgcCaptureProvider;
use super::frame_buffer::FrameBuffer;
use super::frame_scheduler::{effective_config, FrameScheduler};
use super::frame_transport::FrameTransport;
use crate::windows::WindowManager;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter};

/// Nome de evento Tauri por tipo (item 20).
pub fn capture_event_name(kind: CaptureEventKind) -> &'static str {
    match kind {
        CaptureEventKind::StateChanged => "capture://state-changed",
        CaptureEventKind::StatisticsUpdated => "capture://statistics-updated",
        CaptureEventKind::ConfigurationChanged => "capture://configuration-changed",
        CaptureEventKind::SourceLost => "capture://source-lost",
        CaptureEventKind::Error => "capture://error",
        CaptureEventKind::SessionEnded => "capture://session-ended",
    }
}

pub const ALL_CAPTURE_EVENTS: [&str; 6] = [
    "capture://state-changed",
    "capture://statistics-updated",
    "capture://configuration-changed",
    "capture://source-lost",
    "capture://error",
    "capture://session-ended",
];

/// Intervalo do tick do manager (revalidação + poll de quadros).
const TICK_INTERVAL_MS: u64 = 50;

/// Intervalo mínimo entre emissões de `statistics-updated`.
const STATS_EMIT_INTERVAL_MS: u64 = 1_000;

/// Sessão ativa com seus subsistemas.
struct ActiveSession {
    session: CaptureSession,
    handle: Box<dyn CaptureSessionHandle>,
    buffer: FrameBuffer,
    scheduler: FrameScheduler,
    transport: FrameTransport,
    stats: CaptureStatisticsEngine,
    source: AuthorizedSource,
    /// Dimensões esperadas dos quadros (da origem atual, item 17).
    expected_width: u32,
    expected_height: u32,
    last_stats_emit: Option<Instant>,
}

struct CaptureInner {
    active: Option<ActiveSession>,
    config_requested: CaptureConfig,
    resource_state: ResourcePressure,
    transitions: VecDeque<CaptureTransition>,
    recent_errors: VecDeque<String>,
    last_ended: Option<CaptureSessionInfo>,
}

pub struct CaptureManager {
    window_manager: Arc<WindowManager>,
    provider: Arc<dyn CaptureProvider>,
    inner: Mutex<CaptureInner>,
    app: Mutex<Option<AppHandle>>,
    revision: AtomicU64,
    stopping: AtomicBool,
    background_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    session_generation: AtomicU64,
    frame_id_counter: AtomicU64,
}

fn session_info(session: &CaptureSession) -> CaptureSessionInfo {
    CaptureSessionInfo {
        session_id: session.session_id.clone(),
        window_id: session.window_id.clone(),
        window_title: session.window_title.clone(),
        state: session.state,
        generation: session.generation,
        started_at: format_rfc3339(session.started_at),
        source_revision: session.source_revision,
    }
}

/// Valida um quadro bruto contra a configuração atual (itens 12, 17, 25).
///
/// Quadro inválido → descartado (contado em `invalid_frames`), nunca
/// propagado: formato diferente de BGRA8, dimensões incompatíveis com a
/// configuração atual (geração anterior), `row_pitch` menor que
/// `width × 4` ou tamanho de buffer incompatível com `row_pitch × height`.
fn validate_frame(raw: &RawCaptureFrame, expected_width: u32, expected_height: u32) -> CaptureResult<()> {
    if raw.pixel_format != PixelFormat::Bgra8 {
        return Err(CaptureError::invalid_frame(format!(
            "formato de pixel inválido: {:?} (esperado BGRA8).",
            raw.pixel_format
        )));
    }
    if raw.width == 0 || raw.height == 0 {
        return Err(CaptureError::invalid_frame("quadro com dimensão zero."));
    }
    // No Windows, GetWindowRect inclui bordas/sombras invis?veis do DWM (~8-16px),
    // enquanto o WGC ContentSize() entrega a superf?cie vis?vel real.
    if raw.width.abs_diff(expected_width) > 48 || raw.height.abs_diff(expected_height) > 48 {
        return Err(CaptureError::invalid_frame(format!(
            "dimensões {}x{} incompatíveis com a configuração atual {}x{} (quadro de geração anterior).",
            raw.width, raw.height, expected_width, expected_height
        )));
    }
    if raw.row_pitch < raw.width * 4 {
        return Err(CaptureError::invalid_frame(format!(
            "row pitch {} menor que largura × 4 ({}).",
            raw.row_pitch,
            raw.width * 4
        )));
    }
    if raw.bytes.len() as u64 != raw.row_pitch as u64 * raw.height as u64 {
        return Err(CaptureError::invalid_frame(format!(
            "tamanho do buffer {} incompatível com row pitch × altura ({}).",
            raw.bytes.len(),
            raw.row_pitch as u64 * raw.height as u64
        )));
    }
    Ok(())
}

/// Reduz um quadro aos limites da saída processada, preservando a
/// proporção (item 15). Sem redução quando já cabe nos limites. Lê cada
/// linha pelo `row_pitch` real da origem (item 12).
fn downscale_to_limit(raw: &RawCaptureFrame, max_width: u32, max_height: u32) -> (u32, u32, u32, Vec<u8>) {
    let (out_w, out_h) = scale_to_limit(raw.width, raw.height, max_width, max_height);
    if (out_w, out_h) == (raw.width, raw.height) {
        return (out_w, out_h, raw.row_pitch, raw.bytes.clone());
    }
    let src_w = raw.width as usize;
    let src_h = raw.height as usize;
    let dst_w = out_w as usize;
    let dst_h = out_h as usize;
    let pitch = raw.row_pitch as usize;
    let mut out = vec![0u8; dst_w * dst_h * 4];
    for y in 0..dst_h {
        let y0 = (y * src_h) / dst_h;
        let y1 = (((y + 1) * src_h) / dst_h).max(y0 + 1).min(src_h);
        for x in 0..dst_w {
            let x0 = (x * src_w) / dst_w;
            let x1 = (((x + 1) * src_w) / dst_w).max(x0 + 1).min(src_w);
            let mut b_sum: u32 = 0;
            let mut g_sum: u32 = 0;
            let mut r_sum: u32 = 0;
            let mut a_sum: u32 = 0;
            let mut count: u32 = 0;
            for sy in y0..y1 {
                let row_off = sy * pitch;
                for sx in x0..x1 {
                    let idx = row_off + sx * 4;
                    if idx + 3 < raw.bytes.len() {
                        b_sum += raw.bytes[idx] as u32;
                        g_sum += raw.bytes[idx + 1] as u32;
                        r_sum += raw.bytes[idx + 2] as u32;
                        a_sum += raw.bytes[idx + 3] as u32;
                        count += 1;
                    }
                }
            }
            let dst = (y * dst_w + x) * 4;
            if count > 0 {
                out[dst] = (b_sum / count) as u8;
                out[dst + 1] = (g_sum / count) as u8;
                out[dst + 2] = (r_sum / count) as u8;
                out[dst + 3] = (a_sum / count) as u8;
            }
        }
    }
    (out_w, out_h, out_w * 4, out)
}

impl CaptureManager {
    /// Construtor de produção: WGC no Windows, indisponível fora dele.
    pub fn new(window_manager: Arc<WindowManager>) -> Self {
        #[cfg(target_os = "windows")]
        let provider: Arc<dyn CaptureProvider> = Arc::new(WgcCaptureProvider::new());
        #[cfg(not(target_os = "windows"))]
        let provider: Arc<dyn CaptureProvider> = Arc::new(UnsupportedCaptureProvider);
        Self::with_provider(window_manager, provider)
    }

    pub fn with_provider(window_manager: Arc<WindowManager>, provider: Arc<dyn CaptureProvider>) -> Self {
        Self {
            window_manager,
            provider,
            inner: Mutex::new(CaptureInner {
                active: None,
                config_requested: CaptureConfig::default(),
                resource_state: ResourcePressure::Normal,
                transitions: VecDeque::new(),
                recent_errors: VecDeque::new(),
                last_ended: None,
            }),
            app: Mutex::new(None),
            revision: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            background_thread: Mutex::new(None),
            session_generation: AtomicU64::new(0),
            frame_id_counter: AtomicU64::new(0),
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(app);
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn record_error(&self, inner: &mut CaptureInner, message: String) {
        inner.recent_errors.push_back(message);
        while inner.recent_errors.len() > MAX_RECENT_ERRORS {
            inner.recent_errors.pop_front();
        }
    }

    fn emit(&self, payload: CaptureEventPayload) {
        let app = match self.app.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        if let Some(app) = app {
            let _ = app.emit(capture_event_name(payload.event), payload);
        }
    }

    fn emit_all(&self, events: Vec<CaptureEventPayload>) {
        for event in events {
            self.emit(event);
        }
    }

    /// Aplica uma transição validada à sessão, registra no histórico e
    /// coleta o evento `state-changed` (emitido fora do bloqueio).
    fn apply_transition(
        &self,
        inner: &mut CaptureInner,
        session: &mut CaptureSession,
        to: CaptureState,
        reason: &str,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        let revision = self.bump_revision();
        match session.transition(to, reason, revision) {
            Ok(Some(transition)) => {
                inner.transitions.push_back(transition.clone());
                while inner.transitions.len() > MAX_EVENT_HISTORY {
                    inner.transitions.pop_front();
                }
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::StateChanged,
                    revision,
                    session_id: Some(session.session_id.clone()),
                    state: Some(to),
                    statistics: None,
                    config: None,
                    reason: Some(reason.to_string()),
                    at: transition.at,
                });
            }
            Ok(None) => {}
            Err(err) => self.record_error(inner, err.to_string()),
        }
    }

    /// Encerra uma sessão ativa já retirada de `inner.active` (item 25:
    /// nenhuma sessão abandonada): para o provedor, limpa buffers e
    /// transporte, registra o fim e coleta os eventos de encerramento.
    fn apply_active_transition(
        &self,
        inner: &mut CaptureInner,
        to: CaptureState,
        reason: &str,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        let revision = self.bump_revision();
        let Some(active) = inner.active.as_mut() else {
            return;
        };
        match active.session.transition(to, reason, revision) {
            Ok(Some(transition)) => {
                inner.transitions.push_back(transition.clone());
                while inner.transitions.len() > MAX_EVENT_HISTORY {
                    inner.transitions.pop_front();
                }
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::StateChanged,
                    revision,
                    session_id: Some(active.session.session_id.clone()),
                    state: Some(to),
                    statistics: None,
                    config: None,
                    reason: Some(reason.to_string()),
                    at: transition.at,
                });
            }
            Ok(None) => {}
            Err(err) => self.record_error(inner, err.to_string()),
        }
    }

    fn finish_session(
        &self,
        inner: &mut CaptureInner,
        mut active: ActiveSession,
        reason: &str,
        source_lost: bool,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        let session_id = active.session.session_id.clone();
        self.apply_transition(inner, &mut active.session, CaptureState::Stopping, reason, events);
        if let Err(err) = active.handle.stop() {
            self.record_error(inner, format!("falha ao parar provedor de captura: {err}"));
        }
        active.buffer.clear();
        active.transport.clear();
        self.apply_transition(inner, &mut active.session, CaptureState::Stopped, "recursos liberados.", events);
        inner.last_ended = Some(session_info(&active.session));
        let revision = self.revision();
        if source_lost {
            events.push(CaptureEventPayload {
                event: CaptureEventKind::SourceLost,
                revision,
                session_id: Some(session_id.clone()),
                state: Some(CaptureState::Stopped),
                statistics: None,
                config: None,
                reason: Some(reason.to_string()),
                at: format_rfc3339(SystemTime::now()),
            });
        }
        events.push(CaptureEventPayload {
            event: CaptureEventKind::SessionEnded,
            revision,
            session_id: Some(session_id),
            state: Some(CaptureState::Stopped),
            statistics: None,
            config: None,
            reason: Some(reason.to_string()),
            at: format_rfc3339(SystemTime::now()),
        });
    }

    /// Encerra uma sessão ativa com erro controlado (falha de dispositivo,
    /// invalidação de autorização): registra o erro, emite `capture://error`
    /// e encerra sem abandonar a sessão.
    fn finish_session_with_error(
        &self,
        inner: &mut CaptureInner,
        active: ActiveSession,
        reason: &str,
        source_lost: bool,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        self.record_error(inner, reason.to_string());
        let session_id = active.session.session_id.clone();
        let revision = self.bump_revision();
        events.push(CaptureEventPayload {
            event: CaptureEventKind::Error,
            revision,
            session_id: Some(session_id),
            state: Some(CaptureState::Error),
            statistics: None,
            config: None,
            reason: Some(reason.to_string()),
            at: format_rfc3339(SystemTime::now()),
        });
        self.finish_session(inner, active, reason, source_lost, events);
    }

    // -- Comandos IPC (item 19) -------------------------------------------------

    pub fn capabilities(&self) -> CaptureCapabilities {
        self.provider.capabilities()
    }

    /// Inicia uma sessão autorizada (item 10).
    ///
    /// Exige `authorized: true` — a seleção de uma janela NUNCA inicia
    /// captura automaticamente. Uma única sessão ativa por vez.
    pub fn start(
        &self,
        window_id: &str,
        config: Option<CaptureConfig>,
        authorized: bool,
    ) -> CaptureResult<CaptureSessionInfo> {
        if !authorized {
            return Err(CaptureError::unauthorized(
                "a captura exige autorização explícita do usuário. Selecione uma janela na página Janelas e autorize a captura antes de iniciar.",
            ));
        }
        if window_id.trim().is_empty() {
            return Err(CaptureError::invalid_argument("window_id não pode ser vazio."));
        }
        let requested = config.unwrap_or_default();
        requested.validate().map_err(CaptureError::invalid_argument)?;
        // Validação da origem ANTES de travar o manager (o validador só
        // trava o Window Manager — sem dependência reversa).
        let source = validate_source(&self.window_manager, window_id)?;
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        if let Some(active) = inner.active.as_ref() {
            if !active.session.is_terminal() {
                return Err(CaptureError::already_active(&active.session.session_id));
            }
        }
        let generation = self.session_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let effective = effective_config(&requested, inner.resource_state);
        // O buffer é criado ANTES de qualquer sessão nativa: se a
        // configuração fosse inválida aqui, nenhuma sessão seria iniciada
        // (e nenhum handle ficaria abandonado).
        let buffer = FrameBuffer::new(effective.max_buffers)
            .map_err(|err| CaptureError::invalid_argument(err.to_string()))?;
        let mut session = CaptureSession::new(
            source.window_id.clone(),
            Some(source.title.clone()),
            generation,
            effective.clone(),
            source.revision,
        );
        let mut events = Vec::new();
        self.apply_transition(&mut inner, &mut session, CaptureState::Validating, "origem autorizada validada.", &mut events);
        let request = CaptureSessionRequest {
            window_id: source.window_id.clone(),
            hwnd: source.hwnd,
            width: source.width,
            height: source.height,
            geometry_revision: source.revision,
        };
        let mut handle = match self.provider.create_session(&request) {
            Ok(handle) => handle,
            Err(err) => {
                let reason = format!("falha ao criar sessão de captura: {err}");
                self.record_error(&mut inner, reason.clone());
                self.apply_transition(&mut inner, &mut session, CaptureState::Error, &reason, &mut events);
                self.emit_all(events);
                return Err(CaptureError::initialization_failed(reason));
            }
        };
        self.apply_transition(&mut inner, &mut session, CaptureState::Initializing, "preparando dispositivo e recursos.", &mut events);
        if let Err(err) = handle.start() {
            let reason = format!("falha ao iniciar captura: {err}");
            self.record_error(&mut inner, reason.clone());
            let _ = handle.stop();
            self.apply_transition(&mut inner, &mut session, CaptureState::Error, &reason, &mut events);
            self.emit_all(events);
            return Err(CaptureError::initialization_failed(reason));
        }
        self.apply_transition(&mut inner, &mut session, CaptureState::Capturing, "recebendo quadros válidos.", &mut events);
        let mut stats = CaptureStatisticsEngine::new(effective.max_buffers as u32);
        stats.set_session_start(Instant::now());
        let info = session_info(&session);
        inner.active = Some(ActiveSession {
            session,
            handle,
            buffer,
            scheduler: FrameScheduler::new(effective.target_fps),
            transport: FrameTransport::new(),
            stats,
            source,
            expected_width: request.width,
            expected_height: request.height,
            last_stats_emit: None,
        });
        inner.config_requested = requested;
        self.emit_all(events);
        Ok(info)
    }

    pub fn stop(&self) -> CaptureResult<()> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.take() else {
            return Err(CaptureError::session_not_found());
        };
        let mut events = Vec::new();
        self.finish_session(&mut inner, active, "encerramento solicitado pelo usuário.", false, &mut events);
        drop(inner);
        self.emit_all(events);
        Ok(())
    }

    pub fn pause(&self) -> CaptureResult<CaptureSessionInfo> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.as_mut() else {
            return Err(CaptureError::session_not_found());
        };
        if !matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring) {
            return Err(CaptureError::invalid_state(format!(
                "pausa exige captura em andamento (estado atual: {:?}).",
                active.session.state
            )));
        }
        active.session.manual_paused = true;
        let info = session_info(&active.session);
        let mut events = Vec::new();
        self.apply_active_transition(&mut inner, CaptureState::Paused, "pausa manual.", &mut events);
        let info = inner.active.as_ref().map(|a| session_info(&a.session)).unwrap_or(info);
        drop(inner);
        self.emit_all(events);
        Ok(info)
    }

    pub fn resume(&self) -> CaptureResult<CaptureSessionInfo> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.as_mut() else {
            return Err(CaptureError::session_not_found());
        };
        if active.session.state != CaptureState::Paused {
            return Err(CaptureError::invalid_state(format!(
                "retomada exige pausa manual (estado atual: {:?}).",
                active.session.state
            )));
        }
        // Retomada autorizada (item 25): a origem é revalidada — uma
        // autorização revogada ou identidade alterada não retoma.
        let window_id = active.session.window_id.clone();
        drop(inner);
        let check = revalidate_source(&self.window_manager, &window_id);
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(mut active) = inner.active.take() else {
            return Err(CaptureError::session_not_found());
        };
        // O estado pode ter mudado enquanto a revalidação rodava (o tick
        // pode ter encerrado ou suspenso a sessão): só retoma de PAUSED.
        if active.session.state != CaptureState::Paused {
            let state = active.session.state;
            inner.active = Some(active);
            return Err(CaptureError::invalid_state(format!(
                "retomada exige pausa manual (estado atual: {state:?})."
            )));
        }
        if !matches!(check, SourceCheck::Ok { .. }) {
            let mut events = Vec::new();
            let reason = match check {
                SourceCheck::Revoked => "autorização revogada durante a pausa.",
                SourceCheck::Lost => "janela encerrada durante a pausa.",
                SourceCheck::IdentityChanged => "identidade alterada durante a pausa.",
                _ => "origem indisponível para retomada.",
            };
            self.finish_session_with_error(&mut inner, active, reason, true, &mut events);
            drop(inner);
            self.emit_all(events);
            return Err(CaptureError::unauthorized(reason));
        }
        active.session.manual_paused = false;
        active.session.auto_suspended = false;
        let mut events = Vec::new();
        self.apply_transition(&mut inner, &mut active.session, CaptureState::Capturing, "retomada autorizada.", &mut events);
        let info = session_info(&active.session);
        inner.active = Some(active);
        drop(inner);
        self.emit_all(events);
        Ok(info)
    }

    pub fn get_status(&self) -> CaptureStatus {
        let inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return CaptureStatus {
                    contract_version: super::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
                    state: CaptureState::Error,
                    session: None,
                    config_requested: CaptureConfig::default(),
                    config_effective: CaptureConfig::default(),
                    resource_state: ResourcePressure::Normal,
                    manual_paused: false,
                    revision: self.revision(),
                };
            }
        };
        let (state, session, effective, manual_paused) = match inner.active.as_ref() {
            Some(active) => (
                active.session.state,
                Some(session_info(&active.session)),
                active.session.config_effective.clone(),
                active.session.manual_paused,
            ),
            None => (
                CaptureState::Idle,
                None,
                effective_config(&inner.config_requested, inner.resource_state),
                false,
            ),
        };
        CaptureStatus {
            contract_version: super::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
            state,
            session,
            config_requested: inner.config_requested.clone(),
            config_effective: effective,
            resource_state: inner.resource_state,
            manual_paused,
            revision: self.revision(),
        }
    }

    pub fn get_statistics(&self) -> CaptureStatistics {
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return CaptureStatistics::default(),
        };
        match inner.active.as_mut() {
            Some(active) => {
                let (usage, capacity) = active.buffer.usage();
                active.stats.set_buffer(usage, capacity, active.buffer.allocated_bytes());
                active.stats.set_dropped(active.buffer.dropped_frames());
                active.stats.snapshot(Instant::now())
            }
            None => CaptureStatistics::default(),
        }
    }

    pub fn get_config(&self) -> (CaptureConfig, CaptureConfig) {
        let inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return (CaptureConfig::default(), CaptureConfig::default()),
        };
        let effective = match inner.active.as_ref() {
            Some(active) => active.session.config_effective.clone(),
            None => effective_config(&inner.config_requested, inner.resource_state),
        };
        (inner.config_requested.clone(), effective)
    }

    /// Atualiza parâmetros permitidos (item 19).
    ///
    /// A configuração efetiva é recalculada com a pressão atual; FPS e
    /// buffers passam a valer imediatamente. As dimensões efetivas valem
    /// para a saída processada — o frame pool do provedor só é
    /// reconfigurado quando a GEOMETRIA da origem muda (item 17).
    pub fn update_config(&self, config: CaptureConfig) -> CaptureResult<CaptureConfig> {
        config.validate().map_err(CaptureError::invalid_argument)?;
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let effective = effective_config(&config, inner.resource_state);
        inner.config_requested = config;
        if let Some(active) = inner.active.as_mut() {
            active.session.config_effective = effective.clone();
            active.scheduler.set_target_fps(effective.target_fps);
            active.buffer.resize(effective.max_buffers)?;
            active.stats.set_buffer(
                active.buffer.usage().0,
                active.buffer.usage().1,
                active.buffer.allocated_bytes(),
            );
        }
        let revision = self.bump_revision();
        let events = vec![CaptureEventPayload {
            event: CaptureEventKind::ConfigurationChanged,
            revision,
            session_id: inner.active.as_ref().map(|a| a.session.session_id.clone()),
            state: inner.active.as_ref().map(|a| a.session.state),
            statistics: None,
            config: Some(effective.clone()),
            reason: Some("configuração atualizada pelo usuário.".to_string()),
            at: format_rfc3339(SystemTime::now()),
        }];
        drop(inner);
        self.emit_all(events);
        Ok(effective)
    }

    pub fn get_diagnostics(&self) -> CaptureDiagnostics {
        let status = self.get_status();
        let statistics = self.get_statistics();
        let inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return CaptureDiagnostics {
                    contract_version: super::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
                    status,
                    statistics,
                    event_history: vec![],
                    recent_errors: vec![],
                    resource_state: ResourcePressure::Normal,
                };
            }
        };
        CaptureDiagnostics {
            contract_version: super::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
            status,
            statistics,
            event_history: inner.transitions.iter().cloned().collect(),
            recent_errors: inner.recent_errors.iter().cloned().collect(),
            resource_state: inner.resource_state,
        }
    }

    /// Prévia visual do transporte binário limitado (item 19).
    ///
    /// `None` quando não há sessão ou não há quadro novo (o frontend não
    /// redesenha à toa). Limitada a `PREVIEW_MAX_FPS` e às dimensões de
    /// prévia — nunca um fluxo contínuo de quadros completos.
    pub fn get_preview_frame(&self) -> CaptureResult<Option<PreviewFrame>> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.as_mut() else {
            return Ok(None);
        };
        // Pausa manual ou suspensão: entrega suspensa (item 25) — a
        // prévia só é servida durante a captura.
        if active.session.state != CaptureState::Capturing {
            return Ok(None);
        }
        let now = Instant::now();
        let preview = active.transport.take_preview(now);
        if preview.is_some() {
            active.stats.record_preview(now);
        }
        Ok(preview)
    }

    /// Aplica o estado operacional do Resource Management Engine (item 16).
    ///
    /// - `CRITICAL`: suspende a captura não essencial (automática).
    /// - `RECOVERING`: retoma gradualmente, SE a suspensão foi automática
    ///   e a autorização continua válida.
    /// - Uma pausa manual ou revogação de autorização NUNCA é anulada
    ///   automaticamente.
    pub fn apply_resource_state(&self, state: ResourcePressure) -> CaptureResult<CaptureStatus> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        inner.resource_state = state;
        let mut events = Vec::new();
        if let Some(active) = inner.active.as_mut() {
            match state {
                ResourcePressure::Critical
                    if matches!(
                        active.session.state,
                        CaptureState::Capturing | CaptureState::Reconfiguring
                    ) =>
                {
                    active.session.auto_suspended = true;
                    self.apply_active_transition(
                        &mut inner,
                        CaptureState::Suspended,
                        "pressão crítica de recursos.",
                        &mut events,
                    );
                }
                ResourcePressure::Recovering
                    if active.session.state == CaptureState::Suspended
                        && active.session.auto_suspended
                        && !active.session.manual_paused =>
                {
                    // A retomada gradual revalida a autorização (fora do
                    // bloqueio, abaixo); aqui só marca a intenção.
                    active.session.auto_suspended = false;
                }
                _ => {}
            }
            // Recalcula a configuração efetiva com a nova pressão.
            let requested = inner.config_requested.clone();
            let effective = effective_config(&requested, state);
            if let Some(active) = inner.active.as_mut() {
                active.session.config_effective = effective;
                active.scheduler.set_target_fps(active.session.config_effective.target_fps);
            }
        }
        let needs_resume_check = matches!(state, ResourcePressure::Recovering)
            && inner
                .active
                .as_ref()
                .is_some_and(|a| a.session.state == CaptureState::Suspended && !a.session.auto_suspended && !a.session.manual_paused);
        let window_id = inner.active.as_ref().map(|a| a.session.window_id.clone());
        drop(inner);
        self.emit_all(events);
        if needs_resume_check {
            if let Some(window_id) = window_id {
                if matches!(revalidate_source(&self.window_manager, &window_id), SourceCheck::Ok { .. }) {
                    let mut inner = self.inner.lock().map_err(|_| {
                        CaptureError::initialization_failed("estado do Capture Manager indisponível.")
                    })?;
                    if let Some(active) = inner.active.as_mut() {
                        if active.session.state == CaptureState::Suspended && !active.session.manual_paused {
                            let mut events = Vec::new();
                            self.apply_active_transition(
                                &mut inner,
                                CaptureState::Capturing,
                                "retomada gradual após recuperação de recursos.",
                                &mut events,
                            );
                            drop(inner);
                            self.emit_all(events);
                        }
                    }
                }
            }
        }
        Ok(self.get_status())
    }

    // -- Tick (revalidação + poll de quadros) ------------------------------------

    /// Um ciclo de revalidação da origem e poll de quadros.
    ///
    /// Chamado pela thread de fundo (50 ms) e diretamente nos testes.
    /// Revalida identidade e disponibilidade (item 10), reconfigura o
    /// frame pool quando a geometria muda (item 17) e processa no máximo
    /// um quadro por tick, respeitando o scheduler (item 15).
    pub fn tick(&self) {
        let mut events = Vec::new();
        {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let mut active = match inner.active.take() {
                Some(active) => active,
                None => return,
            };
            // 1. Revalidação contínua da origem (item 10).
            let check = revalidate_source(&self.window_manager, &active.session.window_id);
            match check {
                SourceCheck::Ok { width, height, revision } => {
                    // Só a MUDANÇA DE DIMENSÕES reconfigura o frame pool
                    // (item 17): a revisão do Window Manager é global e
                    // muda por motivos alheios à origem — reconfigurar por
                    // ela seria espúrio. A revisão é só acompanhada.
                    if (width, height) != (active.source.width, active.source.height) {
                        self.reconfigure_for_geometry(&mut inner, &mut active, width, height, revision, &mut events);
                    } else {
                        active.source.revision = revision;
                    }
                }
                SourceCheck::Minimized => {
                    if matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring) {
                        active.session.auto_suspended = true;
                        self.apply_transition(
                            &mut inner,
                            &mut active.session,
                            CaptureState::Suspended,
                            "janela minimizada.",
                            &mut events,
                        );
                    }
                }
                SourceCheck::Unavailable => {
                    if matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring) {
                        active.session.auto_suspended = true;
                        self.apply_transition(
                            &mut inner,
                            &mut active.session,
                            CaptureState::Suspended,
                            "janela indisponível.",
                            &mut events,
                        );
                    }
                }
                SourceCheck::Lost => {
                    self.finish_session_with_error(
                        &mut inner,
                        active,
                        "janela encerrada.",
                        true,
                        &mut events,
                    );
                    self.emit_all(events);
                    return;
                }
                SourceCheck::IdentityChanged => {
                    self.finish_session_with_error(
                        &mut inner,
                        active,
                        "identidade alterada — autorização invalidada.",
                        true,
                        &mut events,
                    );
                    self.emit_all(events);
                    return;
                }
                SourceCheck::Revoked => {
                    self.finish_session_with_error(
                        &mut inner,
                        active,
                        "autorização revogada — captura interrompida imediatamente.",
                        true,
                        &mut events,
                    );
                    self.emit_all(events);
                    return;
                }
            }
            // 2. Retomada automática após minimização/indisponibilidade.
            if active.session.state == CaptureState::Suspended
                && active.session.auto_suspended
                && !active.session.manual_paused
                && matches!(check, SourceCheck::Ok { .. })
            {
                active.session.auto_suspended = false;
                self.apply_transition(
                    &mut inner,
                    &mut active.session,
                    CaptureState::Capturing,
                    "janela restaurada — origem revalidada.",
                    &mut events,
                );
            }
            // 3. Poll de um quadro (só em CAPTURING, no ritmo do scheduler).
            if active.session.state == CaptureState::Capturing {
                if matches!(
                    self.poll_frame(&mut inner, &mut active, &mut events),
                    PollOutcome::Ended
                ) {
                    // Falha do dispositivo: a sessão já foi encerrada
                    // dentro do poll (sem abandono) — não restaura.
                    self.emit_all(events);
                    return;
                }
            }
            // 4. Estatísticas agrupadas (no máximo 1/s, item 20).
            let now = Instant::now();
            let due = active
                .last_stats_emit
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(STATS_EMIT_INTERVAL_MS));
            if due {
                active.last_stats_emit = Some(now);
                let (usage, capacity) = active.buffer.usage();
                active.stats.set_buffer(usage, capacity, active.buffer.allocated_bytes());
                active.stats.set_dropped(active.buffer.dropped_frames());
                let statistics = active.stats.snapshot(now);
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::StatisticsUpdated,
                    revision: self.revision(),
                    session_id: Some(active.session.session_id.clone()),
                    state: Some(active.session.state),
                    statistics: Some(statistics),
                    config: None,
                    reason: None,
                    at: format_rfc3339(SystemTime::now()),
                });
            }
            inner.active = Some(active);
        }
        self.emit_all(events);
    }

    /// Reconfigura o frame pool para a nova geometria (item 17).
    fn reconfigure_for_geometry(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        width: u32,
        height: u32,
        revision: u64,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        if !matches!(active.session.state, CaptureState::Capturing | CaptureState::Suspended) {
            active.source.width = width;
            active.source.height = height;
            active.source.revision = revision;
            return;
        }
        let was_suspended = active.session.state == CaptureState::Suspended;
        self.apply_transition(
            inner,
            &mut active.session,
            CaptureState::Reconfiguring,
            "geometria da origem alterada.",
            events,
        );
        match active.handle.reconfigure(width, height) {
            Ok(()) => {
                active.source.width = width;
                active.source.height = height;
                active.source.revision = revision;
                active.session.source_revision = revision;
                active.expected_width = width;
                active.expected_height = height;
                active.stats.record_reconfiguration();
                let target =
                    if was_suspended { CaptureState::Suspended } else { CaptureState::Capturing };
                self.apply_transition(
                    inner,
                    &mut active.session,
                    target,
                    "frame pool reconfigurado.",
                    events,
                );
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::ConfigurationChanged,
                    revision: self.revision(),
                    session_id: Some(active.session.session_id.clone()),
                    state: Some(active.session.state),
                    statistics: None,
                    config: Some(active.session.config_effective.clone()),
                    reason: Some(format!("geometria alterada para {width}x{height}.")),
                    at: format_rfc3339(SystemTime::now()),
                });
            }
            Err(err) => {
                self.record_error(inner, format!("falha ao reconfigurar frame pool: {err}"));
                // A sessão não fica presa em RECONFIGURING: volta ao
                // estado anterior quando possível.
                let target =
                    if was_suspended { CaptureState::Suspended } else { CaptureState::Capturing };
                self.apply_transition(
                    inner,
                    &mut active.session,
                    target,
                    "reconfiguração falhou.",
                    events,
                );
            }
        }
    }
}

/// Resultado do poll de um quadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollOutcome {
    /// Sessão continua (quadro processado ou nada disponível).
    Continue,
    /// Sessão encerrada dentro do poll (falha do dispositivo): o `tick`
    /// não deve restaurá-la em `inner.active`.
    Ended,
}

impl CaptureManager {
    /// Processa no máximo um quadro por tick (item 15).
    fn poll_frame(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        events: &mut Vec<CaptureEventPayload>,
    ) -> PollOutcome {
        let now = Instant::now();
        if !active.scheduler.should_process(now) {
            return PollOutcome::Continue;
        }
        let raw = match active.handle.try_next_frame() {
            Ok(Some(raw)) => raw,
            Ok(None) => return PollOutcome::Continue,
            Err(err) => {
                // Falha do dispositivo gráfico (item 25): erro controlado e
                // encerramento imediato, sem sessão abandonada. A sessão
                // ativa foi retirada de `inner.active` pelo `tick` — o
                // encerramento acontece aqui e o `tick` não a restaura.
                let reason = format!("falha do dispositivo gráfico: {err}");
                self.record_error(inner, reason.clone());
                self.apply_transition(inner, &mut active.session, CaptureState::Error, &reason, events);
                if let Err(stop_err) = active.handle.stop() {
                    self.record_error(inner, format!("falha ao parar provedor de captura: {stop_err}"));
                }
                active.buffer.clear();
                active.transport.clear();
                inner.last_ended = Some(session_info(&active.session));
                let revision = self.revision();
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::Error,
                    revision,
                    session_id: Some(active.session.session_id.clone()),
                    state: Some(CaptureState::Error),
                    statistics: None,
                    config: None,
                    reason: Some(reason.clone()),
                    at: format_rfc3339(SystemTime::now()),
                });
                events.push(CaptureEventPayload {
                    event: CaptureEventKind::SessionEnded,
                    revision,
                    session_id: Some(active.session.session_id.clone()),
                    state: Some(CaptureState::Error),
                    statistics: None,
                    config: None,
                    reason: Some(reason),
                    at: format_rfc3339(SystemTime::now()),
                });
                return PollOutcome::Ended;
            }
        };
        let received_at = Instant::now();
        if let Err(err) = validate_frame(&raw, active.expected_width, active.expected_height) {
            // Quadro inválido → descartado e contado (item 25).
            active.stats.record_invalid();
            self.record_error(inner, format!("quadro descartado: {err}"));
            return PollOutcome::Continue;
        }
        let capture_latency_ms = raw
            .captured_at
            .elapsed()
            .map(|d| d.as_secs_f64() * 1000.0)
            .ok()
            .filter(|latency| *latency >= 0.0);
        let processed_start = Instant::now();
        let (out_w, out_h, out_pitch, out_bytes) = downscale_to_limit(
            &raw,
            active.session.config_effective.max_width,
            active.session.config_effective.max_height,
        );
        let sequence = active.session.take_sequence();
        let frame_id = self.frame_id_counter.fetch_add(1, Ordering::SeqCst) + 1;
        let now_rfc = format_rfc3339(SystemTime::now());
        let metadata = super::capture_types::CaptureFrameMetadata {
            frame_id,
            session_id: active.session.session_id.clone(),
            sequence,
            window_id: active.session.window_id.clone(),
            captured_at: format_rfc3339(raw.captured_at),
            received_at: now_rfc.clone(),
            processed_at: Some(now_rfc),
            presented_at: None,
            width: out_w,
            height: out_h,
            pixel_format: PixelFormat::Bgra8,
            row_pitch: out_pitch,
            buffer_size: out_bytes.len() as u64,
            capture_latency_ms,
            geometry_revision: active.session.source_revision,
            availability: FrameAvailability::Available,
        };
        active.buffer.push(metadata.clone(), out_bytes.clone());
        let processing_latency_ms = processed_start.elapsed().as_secs_f64() * 1000.0;
        active.stats.record_captured(received_at, capture_latency_ms);
        active.stats.record_processed(Instant::now(), Some(processing_latency_ms));
        active.stats.set_dropped(active.buffer.dropped_frames());
        let (usage, capacity) = active.buffer.usage();
        active.stats.set_buffer(usage, capacity, active.buffer.allocated_bytes());
        active.transport.publish(&metadata, &out_bytes);
        PollOutcome::Continue
    }

    // -- Ciclo de vida ------------------------------------------------------------

    /// Inicia a thread de tick (50 ms por ciclo).
    pub fn start_background_tasks(self: &Arc<Self>) {
        if self.background_started() {
            return;
        }
        let this = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("nexa-capture-manager".to_string())
            .spawn(move || {
                while !this.stopping.load(Ordering::SeqCst) {
                    this.tick();
                    std::thread::sleep(Duration::from_millis(TICK_INTERVAL_MS));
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
                    self.record_error(&mut inner, format!("Falha ao iniciar thread do Capture Manager: {err}"));
                }
            }
        }
    }

    fn background_started(&self) -> bool {
        self.background_thread.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Encerra a thread e qualquer sessão ativa (item 25: nenhuma sessão
    /// abandonada no encerramento).
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Err(err) = self.stop() {
            let _ = err; // Sem sessão ativa: nada a encerrar.
        }
        if let Ok(mut slot) = self.background_thread.lock() {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::monitor_manager::MockMonitorProvider;
    use crate::windows::window_discovery::{MockWindowProvider, RawWindow};
    use crate::windows::window_tracker::{HookEvent, NativeWindowEvent, NoopHook};
    use crate::windows::WindowManager;
    use super::super::capture_engine::{MockCaptureConfig, MockCaptureProvider};
    use std::sync::Arc;

    fn window_manager_with(windows: Vec<RawWindow>) -> Arc<WindowManager> {
        Arc::new(WindowManager::with_providers(
            Arc::new(MockWindowProvider::new(windows)),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ))
    }

    fn manager_with_provider(
        wm: Arc<WindowManager>,
        config: MockCaptureConfig,
    ) -> Arc<CaptureManager> {
        Arc::new(CaptureManager::with_provider(wm, Arc::new(MockCaptureProvider::new(config))))
    }

    fn selected_window_id(wm: &WindowManager) -> String {
        wm.list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .next()
            .unwrap()
            .window_id
    }

    fn started_manager() -> (Arc<WindowManager>, Arc<CaptureManager>, String) {
        let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        (wm, mgr, id)
    }

    #[test]
    fn start_without_authorization_is_rejected() {
        // Item 25: captura sem autorização → rejeitada.
        let (wm, mgr, id) = started_manager();
        let _ = wm;
        let err = mgr.start(&id, None, false).expect_err("sem autorização, sem captura");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn successful_start_reaches_capturing() {
        // Item 25: inicialização bem-sucedida → CAPTURING.
        let (_wm, mgr, id) = started_manager();
        let info = mgr.start(&id, None, true).expect("start");
        assert_eq!(info.state, CaptureState::Capturing);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        // O tick processa quadros do provedor simulado.
        mgr.tick();
        let stats = mgr.get_statistics();
        assert_eq!(stats.invalid_frames, 0);
        assert_eq!(stats.buffer_usage, 1);
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        // Origem 800×600 → saída processada 640×480 (Balanced) → prévia
        // 240×180 (proporção preservada, item 15).
        assert_eq!((preview.width, preview.height), (240, 180));
        mgr.stop().expect("stop");
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn simultaneous_starts_yield_single_active_session() {
        // Item 25: inicializações simultâneas → uma única sessão ativa.
        let (_wm, mgr, id) = started_manager();
        let first = mgr.start(&id, None, true).expect("primeiro start");
        let err = mgr.start(&id, None, true).expect_err("segundo start");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::AlreadyActive);
        assert_eq!(mgr.get_status().session.unwrap().session_id, first.session_id);
        mgr.stop().expect("stop");
    }

    #[test]
    fn invalid_frames_are_discarded_and_counted() {
        // Item 25: quadro com formato inválido → descartado.
        let (wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { invalid_frames: 2, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        let _ = wm;
        mgr.start(&id, None, true).expect("start");
        mgr.tick();
        std::thread::sleep(std::time::Duration::from_millis(45));
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 2);
        std::thread::sleep(std::time::Duration::from_millis(45));
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 2);
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn padded_row_pitch_is_handled_correctly() {
        // Item 25: row pitch diferente da largura → tratamento correto.
        let (wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { row_pitch: Some(3332), ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        let _ = wm;
        mgr.start(&id, None, true).expect("start");
        mgr.tick();
        let stats = mgr.get_statistics();
        assert_eq!(stats.invalid_frames, 0);
        assert_eq!(stats.buffer_usage, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn manual_pause_suspends_delivery_and_resume_restores() {
        // Item 25: pausa manual → entrega suspensa; retomada autorizada →
        // captura retomada.
        let (_wm, mgr, id) = started_manager();
        mgr.start(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        mgr.pause().expect("pause");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        assert!(mgr.get_status().manual_paused);
        mgr.tick();
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        mgr.resume().expect("resume");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn critical_resource_pressure_suspends_and_recovers() {
        // Item 25: pressão crítica de recursos → captura suspensa.
        // Item 16: a retomada gradual não anula pausa manual.
        let (_wm, mgr, id) = started_manager();
        mgr.start(&id, None, true).expect("start");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        mgr.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        // Pausa manual nunca é anulada pelo controlador de recursos.
        mgr.pause().expect("pause");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        mgr.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        assert!(mgr.get_status().manual_paused);
        mgr.stop().expect("stop");
    }

    #[test]
    fn closed_window_ends_session() {
        // Item 25: janela encerrada → sessão encerrada.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.start(&id, None, true).expect("start");
        provider.set_windows(vec![]);
        wm.tick();
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
    }

    #[test]
    fn minimized_window_suspends_and_restore_revalidates() {
        // Item 25: janela minimizada → indisponibilidade tratada;
        // restaurada → revalidação.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.start(&id, None, true).expect("start");
        let mut minimized = RawWindow::test_window(100, 111, "App");
        minimized.minimized = true;
        provider.set_windows(vec![minimized]);
        wm.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Minimized, at_ms: 1 });
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        provider.set_windows(vec![RawWindow::test_window(100, 111, "App")]);
        wm.apply_hook_event(NativeWindowEvent { hwnd: 100, kind: HookEvent::Restored, at_ms: 2 });
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn replaced_selection_invalidates_authorization() {
        // Item 25: identidade substituída → autorização invalidada.
        let provider = Arc::new(MockWindowProvider::new(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let ids: Vec<String> = wm
            .list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .map(|w| w.window_id)
            .collect();
        wm.select(&ids[0]).expect("select A");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.start(&ids[0], None, true).expect("start");
        wm.select(&ids[1]).expect("select B");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
    }

    #[test]
    fn resize_reconfigures_frame_pool() {
        // Item 25: redimensionamento → frame pool reconfigurado.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.start(&id, None, true).expect("start");
        let mut resized = RawWindow::test_window(100, 111, "App");
        resized.outer_right = 1300;
        resized.outer_bottom = 850;
        resized.client_right = 1300;
        resized.client_bottom = 850;
        provider.set_windows(vec![resized]);
        wm.tick();
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.get_statistics().reconfigurations >= 1);
        // Quadros da nova geometria continuam válidos.
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 0);
        mgr.stop().expect("stop");
    }

    #[test]
    fn device_failure_is_a_controlled_error() {
        // Item 25: falha do dispositivo gráfico → erro controlado, sem
        // sessão abandonada.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { fail_after: Some(1), ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        mgr.tick();
        // A sessão terminou com erro controlado; o manager volta a IDLE.
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        let diagnostics = mgr.get_diagnostics();
        assert!(!diagnostics.recent_errors.is_empty());
        // Encerramento e reinicialização → nova sessão independente.
        mgr.start(&id, None, true).expect("restart");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn saturated_buffer_limits_memory() {
        // Item 25: buffer saturado → memória limitada (3 buffers padrão).
        let (_wm, mgr, id) = started_manager();
        let config = CaptureConfig {
            profile: super::super::capture_types::CaptureProfile::Balanced,
            target_fps: 60,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        mgr.start(&id, Some(config), true).expect("start");
        // Força o scheduler a aceitar todos os quadros.
        for _ in 0..10 {
            mgr.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        let stats = mgr.get_statistics();
        assert_eq!(stats.buffer_usage, 3);
        assert!(stats.dropped_frames > 0);
        assert!(stats.allocated_memory_bytes <= 3 * 640 * 480 * 4 + 1024);
        mgr.stop().expect("stop");
    }

    #[test]
    fn stop_during_capture_leaves_no_session() {
        // Item 25: encerramento durante captura → nenhuma sessão abandonada.
        let (_wm, mgr, id) = started_manager();
        mgr.start(&id, None, true).expect("start");
        mgr.tick();
        mgr.stop().expect("stop");
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_diagnostics().event_history.iter().any(|t| t.to == CaptureState::Stopped));
        mgr.shutdown();
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn statistics_never_use_zero_for_unavailable_metrics() {
        // Item 18: sem amostras, as métricas são `None` — nunca zero.
        let (_wm, mgr, _id) = started_manager();
        let stats = mgr.get_statistics();
        assert_eq!(stats.capture_fps, None);
        assert_eq!(stats.processing_fps, None);
        assert_eq!(stats.preview_fps, None);
        assert_eq!(stats.capture_latency_ms, None);
    }
}
