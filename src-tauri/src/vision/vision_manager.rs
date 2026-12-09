use super::vision_analyzer::SpatialFrameAnalyzer;
use super::vision_types::{
    estimate_vision_memory_bytes, VisionConfig, VisionDiagnosticEntry, VisionDiagnostics,
    VisionEngineMode, VisionFrameResult, VisionResourceBudget, VisionState, VisionStatus,
};
use crate::capture::capture_types::{CaptureState, ConsumerFrameIdentity};
use crate::capture::frame_buffer::FrameSlot;
use crate::capture::{CaptureManager, ResourcePressure};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const MAX_VISION_ERRORS: usize = 32;

pub const EVENT_VISION_STATE_CHANGED: &str = "vision://state-changed";
pub const EVENT_VISION_DETECTIONS_UPDATED: &str = "vision://detections-updated";

/// Snapshot CONSISTENTE da autorização da origem de um resultado visual
/// (Fase 08.6, item 8): UMA única operação produz TODA a identidade
/// necessária para validar e emitir um resultado sob a mesma
/// autorização — Vision Session ID (validado pelo chamador, fora do
/// snapshot), Capture Session ID, Session Generation (geração da sessão
/// de captura), geração processada, Frame Sequence e autorização
/// vigente (`authorized`, sempre `true` quando o snapshot existe: a
/// ausência do snapshot JÁ significa "não autorizado").
///
/// O snapshot é o ÚNICO valor que circula entre obtenção do quadro,
/// análise, publicação e consulta: nada mais consulta a captura em
/// separado para decidir se um resultado vale. A comparação de um
/// resultado contra o snapshot (`snapshot_matches_result`) é pura —
/// não toca na captura nem no relógio — então validar E emitir sob a
/// mesma autorização é possível sem reabrir a janela entre as duas
/// operações.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OriginAuthorizationSnapshot {
    capture_session_id: String,
    session_generation: u64,
    processed_generation: u64,
    frame_sequence: u64,
    authorized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionError {
    pub code: &'static str,
    pub message: String,
}

impl VisionError {
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self { code: "INVALID_ARGUMENT", message: message.into() }
    }
    pub fn invalid_state(message: impl Into<String>) -> Self {
        Self { code: "INVALID_STATE", message: message.into() }
    }
    pub fn budget_exceeded(message: impl Into<String>) -> Self {
        Self { code: "RESOURCE_BUDGET_EXCEEDED", message: message.into() }
    }
}

pub type VisionResult<T> = Result<T, VisionError>;

struct VisionInner {
    state: VisionState,
    session_id: Option<String>,
    state_reason: String,
    config_requested: VisionConfig,
    config_effective: VisionConfig,
    resource_state: ResourcePressure,
    telemetry_unavailable: bool,
    granted_budget: VisionResourceBudget,
    analyzer: SpatialFrameAnalyzer,
    last_capture_session_id: Option<String>,
    /// Geração da SESSÃO de captura que forneceu o último quadro
    /// analisado (Fase 08.5, item 5): `CaptureSession.generation`,
    /// registrada no momento da obtenção do quadro e revalidada na
    /// publicação. `0` = nenhum quadro obtido desde `start()`.
    last_capture_session_generation: u64,
    /// Geração PROCESSADA vigente quando o último quadro foi obtido
    /// (Fase 08.5, item 9): o segundo elemento de
    /// `latest_processed_frame_for_consumer` — acompanha o pipeline de
    /// processamento (resolução de saída) e incrementa a cada mudança
    /// real da configuração efetiva, sem exigir recriação do frame
    /// pool. É o valor carregado em
    /// `VisionFrameResult.capture_generation`. Não confundir com a
    /// geração da sessão (`last_capture_session_generation`) nem com a
    /// geração nativa do frame pool.
    last_processed_generation: u64,
    last_processed_sequence: u64,
    frames_analyzed: u64,
    frames_skipped: u64,
    latency_samples_ms: VecDeque<f64>,
    last_analysis_at: Option<Instant>,
    latest_result: Option<VisionFrameResult>,
    recent_errors: VecDeque<VisionDiagnosticEntry>,
}

pub struct VisionManager {
    capture_manager: Arc<CaptureManager>,
    inner: Mutex<VisionInner>,
    revision: AtomicU64,
    session_counter: AtomicU64,
    app: Mutex<Option<AppHandle>>,
    worker_stop: Arc<AtomicBool>,
    worker_handle: Mutex<Option<JoinHandle<()>>>,
    /// Fase 08.4, item 10 — trava de ativação explícita do módulo
    /// experimental. O manager nasce DESABILITADO (`false`) e só
    /// `start()` (via `vision_start`, ação do usuário) a liga; `stop()`
    /// a desliga. Nenhum outro comando (`resume`,
    /// `apply_resource_state`, `set_granted_budget`, `update_config`,
    /// `report_backend_unavailable`) ativa o processamento por si só.
    enabled: AtomicBool,
}

fn now_rfc3339() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    format!("1970-01-01T00:00:{:02}Z", secs % 60)
}

impl VisionManager {
    pub fn new(capture_manager: Arc<CaptureManager>) -> Self {
        let default_cfg = VisionConfig::default();
        Self {
            capture_manager,
            inner: Mutex::new(VisionInner {
                state: VisionState::Idle,
                session_id: None,
                state_reason: "Pipeline de visao computacional ocioso.".to_string(),
                config_requested: default_cfg.clone(),
                config_effective: default_cfg,
                resource_state: ResourcePressure::Normal,
                telemetry_unavailable: false,
                granted_budget: VisionResourceBudget::default(),
                analyzer: SpatialFrameAnalyzer::default(),
                last_capture_session_id: None,
                last_capture_session_generation: 0,
                last_processed_generation: 0,
                last_processed_sequence: 0,
                frames_analyzed: 0,
                frames_skipped: 0,
                latency_samples_ms: VecDeque::with_capacity(30),
                last_analysis_at: None,
                latest_result: None,
                recent_errors: VecDeque::with_capacity(MAX_VISION_ERRORS),
            }),
            revision: AtomicU64::new(1),
            session_counter: AtomicU64::new(0),
            app: Mutex::new(None),
            worker_stop: Arc::new(AtomicBool::new(false)),
            worker_handle: Mutex::new(None),
            // Fase 08.4, item 10: o manager nasce desabilitado — nenhum
            // processamento, consumo de quadros ou recurso gráfico até
            // ativação explícita via `vision_start`.
            enabled: AtomicBool::new(false),
        }
    }

    /// Ativação explícita do módulo experimental. `true` somente após
    /// `start()` (comando `vision_start`); `false` na criação e após
    /// `stop()`/`shutdown()`.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(app);
        }
    }

    /// Inicia a infraestrutura de tarefas em segundo plano.
    ///
    /// Fase 08.4, item 10: `main.rs` chama este método na inicialização
    /// do app e ele NÃO pode ser alterado — por isso o isolamento
    /// acontece aqui dentro. O worker nasce INERTE: enquanto o manager
    /// não for ativado explicitamente via `vision_start`, o loop apenas
    /// dorme e NUNCA chama `tick()`, ou seja, nenhum quadro é consumido
    /// e nenhum recurso gráfico é usado. A ativação liga o loop, que
    /// passa a processar no ritmo do perfil efetivo.
    pub fn start_background_tasks(self: &Arc<Self>) {
        let mut guard = match self.worker_handle.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if guard.is_some() {
            return;
        }
        self.worker_stop.store(false, Ordering::SeqCst);
        let weak = Arc::downgrade(self);
        let stop = self.worker_stop.clone();
        if let Ok(handle) = thread::Builder::new()
            .name("nexa-vision-worker".to_string())
            .spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let Some(mgr) = weak.upgrade() else { break; };
                    if mgr.is_enabled() {
                        mgr.tick();
                        thread::sleep(Duration::from_millis(mgr.recommended_poll_ms()));
                    } else {
                        // Módulo desabilitado: inerte — sem acesso ao
                        // Frame Buffer, sem análise, sem recursos.
                        thread::sleep(Duration::from_millis(500));
                    }
                }
            })
        {
            *guard = Some(handle);
        }
    }

    pub fn shutdown(&self) {
        self.worker_stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.worker_handle.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
        let _ = self.stop();
    }

    fn recommended_poll_ms(&self) -> u64 {
        let Ok(inner) = self.inner.lock() else { return 50; };
        if inner.state != VisionState::Running {
            return 80;
        }
        let fps = inner.config_effective.target_fps.max(1) as u64;
        (1000 / fps).clamp(16, 250)
    }

    fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn record_error(inner: &mut VisionInner, msg: impl Into<String>) {
        if inner.recent_errors.len() >= MAX_VISION_ERRORS {
            inner.recent_errors.pop_front();
        }
        inner.recent_errors.push_back(VisionDiagnosticEntry {
            at: now_rfc3339(),
            message: msg.into(),
        });
    }

    fn resolve_effective_config(inner: &VisionInner, requested: &VisionConfig) -> VisionConfig {
        let mut eff = requested.clone();
        if inner.telemetry_unavailable {
            eff.target_fps = eff.target_fps.min(5);
            eff.max_detections = eff.max_detections.min(8);
        }
        match inner.resource_state {
            ResourcePressure::Constrained => {
                eff.target_fps = eff.target_fps.min(8);
                eff.max_detections = eff.max_detections.min(12);
            }
            ResourcePressure::Degraded | ResourcePressure::Recovering => {
                eff.target_fps = eff.target_fps.min(5);
                eff.max_detections = eff.max_detections.min(8);
            }
            _ => {}
        }
        if let Some(cap_fps) = inner.granted_budget.max_inference_fps {
            if cap_fps >= 1 {
                eff.target_fps = eff.target_fps.min(cap_fps);
            }
        }
        eff
    }

    fn build_status(&self, inner: &VisionInner) -> VisionStatus {
        let avg_latency = if inner.latency_samples_ms.is_empty() {
            None
        } else {
            let sum: f64 = inner.latency_samples_ms.iter().sum();
            Some((sum / inner.latency_samples_ms.len() as f64 * 100.0).round() / 100.0)
        };
        let inf_fps = inner.latest_result.as_ref().map(|r| r.inference_fps);
        let (w, h) = inner.latest_result.as_ref().map(|r| (r.source_width, r.source_height)).unwrap_or((640, 360));
        let allocated = if inner.state == VisionState::Idle {
            0
        } else {
            estimate_vision_memory_bytes(w, h, &inner.config_effective)
        };
        VisionStatus {
            state: inner.state,
            session_id: inner.session_id.clone(),
            capture_session_id: inner.last_capture_session_id.clone(),
            state_reason: inner.state_reason.clone(),
            config_requested: inner.config_requested.clone(),
            config_effective: inner.config_effective.clone(),
            resource_state: inner.resource_state,
            telemetry_unavailable: inner.telemetry_unavailable,
            frames_analyzed: inner.frames_analyzed,
            frames_skipped: inner.frames_skipped,
            average_latency_ms: avg_latency,
            inference_fps: inf_fps,
            allocated_bytes: allocated,
            revision: self.revision.load(Ordering::SeqCst),
        }
    }

    fn emit_state(&self, status: &VisionStatus) {
        if let Ok(guard) = self.app.lock() {
            if let Some(app) = guard.as_ref() {
                let _ = app.emit(EVENT_VISION_STATE_CHANGED, status);
            }
        }
    }

    fn emit_detections(&self, result: &VisionFrameResult) {
        if let Ok(guard) = self.app.lock() {
            if let Some(app) = guard.as_ref() {
                let _ = app.emit(EVENT_VISION_DETECTIONS_UPDATED, result);
            }
        }
    }
    pub fn start(&self, config: Option<VisionConfig>) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        if inner.resource_state.suspends_capture() {
            return Err(VisionError::invalid_state("Nao e possivel iniciar visao sob pressao critica."));
        }
        let requested = match config {
            Some(cfg) => { cfg.validate().map_err(VisionError::invalid_argument)?; cfg }
            None => inner.config_requested.clone(),
        };
        let effective = Self::resolve_effective_config(&inner, &requested);
        let est_bytes = estimate_vision_memory_bytes(640, 360, &effective);
        if let Some(ram_limit) = inner.granted_budget.ram_bytes {
            if est_bytes > ram_limit {
                return Err(VisionError::budget_exceeded(format!("Memoria ({est_bytes}) excede orcamento ({ram_limit}).")));
            }
        }
        if effective.mode == VisionEngineMode::LocalModelPipeline {
            if let Some(vram_limit) = inner.granted_budget.vram_bytes {
                if vram_limit < 16 * 1024 * 1024 {
                    return Err(VisionError::budget_exceeded("VRAM insuficiente para modelo local."));
                }
            }
        }
        let seq = self.session_counter.fetch_add(1, Ordering::SeqCst) + 1;
        inner.session_id = Some(format!("vis-{seq}"));
        // Fase 08.4, item 10: `start()` (comando `vision_start`, ação
        // explícita do usuário) é o ÚNICO caminho de ativação. Todas as
        // validações acima já passaram — só aqui o manager é ligado.
        self.enabled.store(true, Ordering::SeqCst);
        inner.state = VisionState::Running;
        inner.state_reason = "Pipeline de visao computacional ativo.".to_string();
        inner.config_requested = requested;
        inner.config_effective = effective;
        inner.analyzer.reset();
        inner.last_capture_session_id = None;
        inner.last_capture_session_generation = 0;
        inner.last_processed_generation = 0;
        inner.last_processed_sequence = 0;
        inner.frames_analyzed = 0;
        inner.frames_skipped = 0;
        inner.latency_samples_ms.clear();
        inner.last_analysis_at = None;
        inner.latest_result = None;
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn stop(&self) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        inner.state = VisionState::Idle;
        inner.session_id = None;
        // Fase 08.4, item 10: o encerramento desliga o manager — o
        // worker volta a ficar inerte e nenhum outro comando pode
        // reativar o processamento sem um novo `vision_start`.
        self.enabled.store(false, Ordering::SeqCst);
        inner.state_reason = "Pipeline de visao encerrado.".to_string();
        inner.analyzer.reset();
        inner.latest_result = None;
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn pause(&self) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        if inner.state != VisionState::Running {
            return Err(VisionError::invalid_state("Pausa exige visao em execucao."));
        }
        inner.state = VisionState::Paused;
        inner.state_reason = "Pausado manualmente pelo usuario.".to_string();
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn resume(&self) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        // Fase 08.4, item 10: retomada exige manager ATIVADO — após
        // `stop()`, só um novo `vision_start` reativa o processamento.
        if !self.enabled.load(Ordering::SeqCst) {
            return Err(VisionError::invalid_state("Retomada exige visao ativada por vision_start."));
        }
        if inner.state != VisionState::Paused {
            return Err(VisionError::invalid_state("Retomada exige visao pausada."));
        }
        if inner.resource_state.suspends_capture() {
            return Err(VisionError::invalid_state("Retomada bloqueada sob pressao critica."));
        }
        inner.state = VisionState::Running;
        inner.state_reason = "Pipeline de visao retomado.".to_string();
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn update_config(&self, config: VisionConfig) -> VisionResult<VisionStatus> {
        config.validate().map_err(VisionError::invalid_argument)?;
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        let effective = Self::resolve_effective_config(&inner, &config);
        inner.config_requested = config;
        inner.config_effective = effective;
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }
    pub fn apply_resource_state(&self, pressure: ResourcePressure) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        inner.resource_state = pressure;
        if pressure.suspends_capture() {
            if inner.state == VisionState::Running {
                inner.state = VisionState::Suspended;
                inner.state_reason = "Visao suspensa por pressao critica de recursos.".to_string();
            }
        } else if inner.state == VisionState::Suspended && self.enabled.load(Ordering::SeqCst) {
            // Fase 08.4, item 10: a retomada automática por normalização
            // de recursos só vale para um manager JÁ ATIVADO. Após
            // `stop()` o estado é Idle (não Suspended) e `enabled` é
            // false — a normalização nunca reativa o processamento.
            inner.state = VisionState::Running;
            inner.state_reason = "Visao retomada apos normalizacao de recursos.".to_string();
        }
        let requested = inner.config_requested.clone();
        inner.config_effective = Self::resolve_effective_config(&inner, &requested);
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn report_backend_unavailable(&self, unavailable: bool) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        inner.telemetry_unavailable = unavailable;
        let requested = inner.config_requested.clone();
        inner.config_effective = Self::resolve_effective_config(&inner, &requested);
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn set_granted_budget(&self, budget: VisionResourceBudget) -> VisionResult<VisionStatus> {
        let mut inner = self.inner.lock().map_err(|_| VisionError::invalid_state("Estado interno indisponivel."))?;
        inner.granted_budget = budget;
        let requested = inner.config_requested.clone();
        let effective = Self::resolve_effective_config(&inner, &requested);
        inner.config_effective = effective.clone();
        if inner.state == VisionState::Running {
            let est = estimate_vision_memory_bytes(640, 360, &effective);
            if let Some(ram_limit) = budget.ram_bytes {
                if est > ram_limit {
                    inner.state = VisionState::Suspended;
                    inner.state_reason = "Visao suspensa: orcamento de RAM reduzido.".to_string();
                    Self::record_error(&mut inner, "Orcamento de RAM insuficiente durante execucao.");
                }
            }
        }
        self.bump_revision();
        let status = self.build_status(&inner);
        drop(inner);
        self.emit_state(&status);
        Ok(status)
    }

    pub fn get_status(&self) -> VisionStatus {
        match self.inner.lock() {
            Ok(inner) => self.build_status(&inner),
            Err(_) => VisionStatus {
                state: VisionState::Error,
                session_id: None,
                capture_session_id: None,
                state_reason: "Falha de bloqueio no VisionManager.".to_string(),
                config_requested: VisionConfig::default(),
                config_effective: VisionConfig::default(),
                resource_state: ResourcePressure::Error,
                telemetry_unavailable: true,
                frames_analyzed: 0,
                frames_skipped: 0,
                average_latency_ms: None,
                inference_fps: None,
                allocated_bytes: 0,
                revision: self.revision.load(Ordering::SeqCst),
            },
        }
    }

    pub fn get_config(&self) -> (VisionConfig, VisionConfig) {
        match self.inner.lock() {
            Ok(inner) => (inner.config_requested.clone(), inner.config_effective.clone()),
            Err(_) => (VisionConfig::default(), VisionConfig::default()),
        }
    }

    /// Último resultado visual, SOMENTE se sua origem continua
    /// autorizada (Fase 08.5, item 5; Fase 08.6, item 8).
    ///
    /// O cache NÃO é devolvido às cegas: antes de retornar a cópia, a
    /// origem é revalidada por UM snapshot consistente
    /// (`capture_origin_identity`) — sessão de captura, geração da
    /// sessão, geração processada, sequência e autorização vigente. Um
    /// resultado derivado de uma captura revogada ou encerrada é
    /// INVALIDADO e REMOVIDO do cache (`invalidate_stored_result`) e a
    /// consulta retorna `None`. A invalidação é definitiva: o resultado
    /// não volta a ficar disponível sem uma nova análise de um quadro
    /// de origem autorizada.
    pub fn get_latest_detections(&self) -> Option<VisionFrameResult> {
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return None,
        };
        let result = inner.latest_result.clone()?;
        let authorized = self
            .capture_origin_identity()
            .map(|snapshot| Self::snapshot_matches_result(&inner, &snapshot, &result))
            .unwrap_or(false);
        if !authorized {
            Self::invalidate_stored_result(
                &mut inner,
                "Resultado visual invalidado e removido do cache: origem da captura revogada ou encerrada.",
            );
            self.bump_revision();
            return None;
        }
        Some(result)
    }

    /// Verificação no momento da ENTREGA (Fase 08.6, item 8; item 7.2
    /// da auditoria): um consumidor que recebeu um `VisionFrameResult`
    /// — por exemplo, um evento `vision://detections-updated` já em
    /// trânsito quando a autorização foi revogada — deve DESCARTÁ-LO
    /// quando ele já não corresponde à autorização vigente. A
    /// verificação é contra UM snapshot fresco da origem: sessão de
    /// captura, geração da sessão, geração processada e sequência. Um
    /// resultado de sessão encerrada, de geração processada antiga ou
    /// com sequência à frente do fluxo vigente é antigo e deve ser
    /// descartado, mesmo que tenha sido válido quando emitido. A
    /// identidade de autorização CARREGADA pelo resultado
    /// (`capture_session_generation`) também é verificada: um
    /// resultado cuja identidade não corresponde ao snapshot vigente
    /// é descartado, mesmo que o estado interno ainda concorde com a
    /// origem.
    ///
    /// Esta é a implementação de referência do descarte no momento da
    /// entrega para consumidores Rust. O consumidor do frontend
    /// (`visionService.ts` → store) aplica a MESMA verificação
    /// (`vision_get_capture_identity` contra a identidade carregada
    /// pelo evento) antes de aceitar um evento — ver `useVisionStore`.
    pub fn is_result_current(&self, result: &VisionFrameResult) -> bool {
        let inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        if inner.state != VisionState::Running
            || inner.session_id.as_deref() != Some(result.vision_session_id.as_str())
        {
            return false;
        }
        let Some(snapshot) = self.capture_origin_identity() else {
            return false;
        };
        Self::snapshot_matches_result(&inner, &snapshot, result)
    }

    pub fn get_diagnostics(&self) -> VisionDiagnostics {
        match self.inner.lock() {
            Ok(inner) => {
                let status = self.build_status(&inner);
                let est = estimate_vision_memory_bytes(640, 360, &inner.config_effective);
                VisionDiagnostics {
                    status,
                    granted_budget: inner.granted_budget,
                    estimated_memory_bytes: est,
                    recent_errors: inner.recent_errors.iter().cloned().collect(),
                }
            }
            Err(_) => VisionDiagnostics {
                status: self.get_status(),
                granted_budget: VisionResourceBudget::default(),
                estimated_memory_bytes: 0,
                recent_errors: Vec::new(),
            },
        }
    }
    /// Um ciclo de processamento visual. Retorna `true` somente quando um
    /// quadro foi analisado e o resultado publicado.
    ///
    /// Fase 08.4, itens 9 e 10 — ordem e revalidação:
    /// 1. O estado PRÓPRIO (`Running`) é verificado ANTES de qualquer
    ///    acesso ao Frame Buffer. Um manager desabilitado não consome
    ///    quadros nem recursos gráficos.
    /// 2. `origin_snapshot` indisponível (revogação, sessão encerrada,
    ///    sem quadro) é tratado como "sem quadro" — sem caminho
    ///    alternativo.
    /// 3. A identidade da sessão é revalidada antes da análise e de
    ///    novo antes da publicação: resultados de sessão revogada,
    ///    encerrada ou de geração antiga são descartados em
    ///    `publish_result` e nunca chegam à store nem aos eventos.
    ///
    /// Fase 08.6, item 8 — autorização consolidada: a obtenção do
    /// quadro E a validação da origem são UMA operação
    /// (`origin_snapshot`), que devolve snapshot + quadro juntos. A
    /// publicação (`publish_result`) revalida com UM snapshot fresco e
    /// emite DENTRO do mesmo bloqueio — validar e emitir sob a mesma
    /// autorização, sem janela entre as duas operações. Resultados
    /// pendentes e armazenados são invalidados na revogação; eventos
    /// antigos já em trânsito devem ser descartados pelo consumidor
    /// (`is_result_current`).
    ///
    /// Item 7.2 da auditoria da Fase 08.6 — a janela restante: o
    /// bloqueio mantido durante `publish_result` pertence ao Vision
    /// Manager, não ao Capture Manager. O snapshot fresco é lido e o
    /// bloqueio da captura é liberado ANTES da emissão, então uma
    /// revogação concorrente nesse intervalo ainda poderia vazar um
    /// evento. Por isso a publicação é em DUAS fases sob o mesmo
    /// bloqueio interno (ver `publish_result`): a identidade de
    /// autorização validada é CARREGADA no resultado
    /// (`capture_session_generation`) e, imediatamente antes da
    /// emissão, é REVALIDADA contra um snapshot fresco
    /// (`snapshot_still_authorizes`); se a captura foi revogada ou a
    /// identidade mudou entre validação e emissão, o resultado é
    /// descartado — não emitido e removido do cache. O que ainda
    /// escapar nesse micro-intervalo é descartado pelo consumidor no
    /// momento da entrega (`is_result_current` no Rust,
    /// `vision_get_capture_identity` no frontend).
    ///
    /// Fase 08.5, item 5 — revalidação da ORIGEM no momento da
    /// publicação: não basta o portão central na obtenção do quadro.
    /// Entre a obtenção e a publicação a autorização pode ter sido
    /// revogada; nesse caso o resultado é descartado e o cache
    /// invalidado. A validação considera as DUAS sessões: Vision
    /// Session ID, Capture Session ID, Session Generation (geração da
    /// sessão de captura), Config Generation (geração PROCESSADA,
    /// carregada em `VisionFrameResult.capture_generation`), Frame
    /// Sequence e a autorização vigente da origem.
    ///
    /// Fase 08.5, item 9 (integração): o quadro é obtido por
    /// `latest_processed_frame_for_consumer` (fallback — ver
    /// `origin_snapshot`), que devolve a geração nativa do frame pool
    /// E a geração processada — o resultado carrega a PROCESSADA,
    /// então uma mudança só na resolução de saída (sem reconfiguração
    /// do pool) também invalida resultados pendentes. A reconfiguração
    /// do pool incrementa as duas.
    pub fn tick(&self) -> bool {
        // 1. Portão próprio — antes de tocar no Frame Buffer.
        let (vision_session_id, config) = {
            let inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running {
                return false;
            }
            let Some(sid) = inner.session_id.clone() else {
                return false;
            };
            (sid, inner.config_effective.clone())
        };

        // 2. UMA operação consistente: quadro + snapshot de autorização
        // juntos (`origin_snapshot`). Revogação → `None` → "sem quadro",
        // sem fallback. O snapshot carrega a geração da SESSÃO de
        // captura, a geração PROCESSADA (resolução de saída) e a
        // sequência — o consumidor valida a processada antes de publicar
        // (Fase 08.5, item 9; Fase 08.6, item 8).
        let Some((snapshot, slot)) = self.origin_snapshot() else {
            return false;
        };
        let processed_generation = snapshot.processed_generation;
        let session_generation = snapshot.session_generation;

        // 3. Fluxo/sequência — revalida estado + sessão (a sessão pode
        // ter sido encerrada entre o passo 1 e este).
        {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running
                || inner.session_id.as_deref() != Some(&vision_session_id)
            {
                return false;
            }
            let same_stream = inner.last_capture_session_id.as_deref() == Some(&slot.metadata.session_id)
                && inner.last_capture_session_generation == session_generation
                && inner.last_processed_generation == processed_generation;
            if same_stream && slot.metadata.sequence <= inner.last_processed_sequence {
                return false;
            }
            if !same_stream {
                inner.analyzer.reset();
                inner.last_capture_session_id = Some(slot.metadata.session_id.clone());
                inner.last_capture_session_generation = session_generation;
                inner.last_processed_generation = processed_generation;
                inner.last_processed_sequence = 0;
            }
        }

        let started = Instant::now();
        let (scene, detections) = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running
                || inner.session_id.as_deref() != Some(&vision_session_id)
            {
                return false;
            }
            inner.analyzer.analyze(
                &slot.metadata.session_id,
                processed_generation,
                slot.metadata.width,
                slot.metadata.height,
                &slot.bytes,
                &config,
            )
        };
        let elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0).max(0.01);

        let model_label = match config.mode {
            VisionEngineMode::NativeSpatialAnalyzer => "Analisador Espacial Nativo (CPU)".to_string(),
            VisionEngineMode::LocalModelPipeline => config.model_label.clone().unwrap_or_else(|| "Modelo Local".to_string()),
        };

        let result = VisionFrameResult {
            vision_session_id: vision_session_id.clone(),
            capture_session_id: slot.metadata.session_id.clone(),
            // Identidade de autorização carregada no resultado
            // (item 7.2 da auditoria da Fase 08.6): a geração da
            // sessão de captura vigente na validação — o consumidor
            // revalida essa identidade contra a autorização vigente
            // no momento da entrega.
            capture_session_generation: session_generation,
            capture_generation: processed_generation,
            frame_sequence: slot.metadata.sequence,
            source_width: slot.metadata.width,
            source_height: slot.metadata.height,
            mode: config.mode,
            model_label,
            latency_ms: (elapsed_ms * 100.0).round() / 100.0,
            // Calculado na publicação, com o relógio da sessão vigente.
            inference_fps: 0.0,
            scene,
            detections,
            analyzed_at: now_rfc3339(),
        };

        // Publicação E emissão acontecem dentro de `publish_result`,
        // sob a mesma autorização e o mesmo bloqueio interno — não há
        // mais janela entre validar e emitir (Fase 08.6, item 8).
        self.publish_result(&vision_session_id, result).is_some()
    }

    /// PONTO ÚNICO de leitura da autorização da origem (Fase 08.6,
    /// item 8): UMA operação consistente que produz o snapshot de
    /// autorização E o quadro correspondente, sem consultas separadas
    /// espalhadas pelo manager (`get_status` aqui, `processed_generation`
    /// ali). O portão central de autorização da captura é exercido UMA
    /// vez aqui dentro (`latest_processed_frame_for_consumer`); a
    /// sessão viva é lida em seguida e a COERÊNCIA entre as duas
    /// leituras é verificada (o quadro pertence à sessão viva e a sessão
    /// viva está em `Capturing`) — uma troca de sessão no intervalo
    /// invalida o snapshot (falha fechada, `None`).
    ///
    /// O acessor leve `CaptureManager::consumer_frame_identity()`
    /// (Fase 08.6, item 8) existe e é usado por
    /// `capture_origin_identity()` nas revalidações de identidade — sem
    /// clonar quadro. ESTE método ainda busca o slot (pixels
    /// incluídos) porque `tick()` analisa o quadro; a revalidação
    /// pura de identidade não passa mais por aqui.
    ///
    /// Ordem de bloqueio: pode ser chamado com o bloqueio interno do
    /// Vision Manager já adquirido; só adquire bloqueios do Capture
    /// Manager, que nunca adquire o bloqueio do Vision Manager — não
    /// há inversão de ordem.
    fn origin_snapshot(&self) -> Option<(OriginAuthorizationSnapshot, FrameSlot)> {
        let (_native_generation, processed_generation, slot) =
            self.capture_manager.latest_processed_frame_for_consumer()?;
        let status = self.capture_manager.get_status();
        let session = status.session?;
        if session.session_id != slot.metadata.session_id {
            return None;
        }
        if session.state != CaptureState::Capturing {
            return None;
        }
        Some((
            OriginAuthorizationSnapshot {
                capture_session_id: slot.metadata.session_id.clone(),
                session_generation: session.generation,
                processed_generation,
                frame_sequence: slot.metadata.sequence,
                authorized: true,
            },
            slot,
        ))
    }

    /// Identidade de autorização VIGENTE da captura, exposta ao
    /// frontend (item 7.2 da auditoria da Fase 08.6, comando
    /// `vision_get_capture_identity`): o mesmo snapshot leve de
    /// `consumer_frame_identity()`, sem clonar quadros. O frontend
    /// revalida a identidade CARREGADA por cada evento visual contra
    /// esta identidade antes de aceitá-lo — eventos em trânsito cuja
    /// captura deixou de ser válida são descartados na entrega.
    /// `None` quando não há sessão ativa, nenhum quadro retido, ou a
    /// autorização vigente não permite publicação; a ausência já
    /// significa "não autorizado" para o chamador.
    pub fn current_capture_identity(&self) -> Option<ConsumerFrameIdentity> {
        self.capture_manager.consumer_frame_identity()
    }

    /// Revalidação SOMENTE da identidade/autorização da origem
    /// (Fase 08.6, item 8): o snapshot fresco, sem o quadro. Usada na
    /// publicação e na consulta — a identidade do quadro analisado é
    /// comparada com a identidade VIGENTE, sem analisar nada novo.
    ///
    /// Usa o acessor leve `CaptureManager::consumer_frame_identity()`,
    /// que exerce o portão central e devolve só a identidade do quadro
    /// mais recente retido — nenhum quadro é clonado aqui. `None`
    /// quando não há sessão ativa, nenhum quadro retido, ou a
    /// autorização vigente não permite publicação (`authorized: false`
    /// — ex.: pausa/suspensão); o snapshot ausente já significa "não
    /// autorizado" para os chamadores.
    fn capture_origin_identity(&self) -> Option<OriginAuthorizationSnapshot> {
        let identity = self.capture_manager.consumer_frame_identity()?;
        if !identity.authorized {
            return None;
        }
        Some(OriginAuthorizationSnapshot {
            capture_session_id: identity.capture_session_id,
            session_generation: identity.session_generation,
            processed_generation: identity.processed_generation,
            frame_sequence: identity.frame_sequence,
            authorized: true,
        })
    }

    /// Revalidação da identidade de autorização NO MOMENTO DA EMISSÃO
    /// (item 7.2 da auditoria da Fase 08.6): comparação PURA entre a
    /// identidade VALIDADA na publicação e um snapshot FRESCO da
    /// origem — não toca na captura nem no relógio. A emissão só vale
    /// quando a autorização vigente AINDA é a validada:
    /// - a autorização vigente afirma `authorized`;
    /// - mesma sessão de captura (`capture_session_id`);
    /// - mesma geração da sessão (`session_generation`) — uma nova
    ///   sessão, mesmo com outro ID, invalida a identidade validada;
    /// - mesma geração PROCESSADA (`processed_generation`) — uma
    ///   reconfiguração ou mudança só na resolução de saída entre a
    ///   validação e a emissão invalida o resultado;
    /// - a sequência vigente não regrediu abaixo da validada (o fluxo
    ///   pode ter avançado — novos quadros retidos —, mas nunca
    ///   voltado).
    ///
    /// Fecha a janela entre validação e emissão: o bloqueio mantido
    /// em `publish_result` pertence ao Vision Manager, não ao Capture
    /// Manager, então uma revogação concorrente entre o snapshot de
    /// validação e a emissão é detectada AQUI — imediatamente antes
    /// de emitir — e o resultado é descartado em vez de vazar.
    fn snapshot_still_authorizes(
        validated: &OriginAuthorizationSnapshot,
        current: &OriginAuthorizationSnapshot,
    ) -> bool {
        if !validated.authorized || !current.authorized {
            return false;
        }
        if validated.capture_session_id != current.capture_session_id {
            return false;
        }
        if validated.session_generation != current.session_generation {
            return false;
        }
        if validated.processed_generation != current.processed_generation {
            return false;
        }
        if current.frame_sequence < validated.frame_sequence {
            return false;
        }
        true
    }

    /// Comparação PURA de um resultado contra um snapshot de autorização
    /// (Fase 08.6, item 8): não toca na captura. Um resultado só vale
    /// sob o snapshot quando TODOS estes itens valem:
    /// - a sessão de captura do resultado é a sessão viva
    ///   (`capture_session_id` igual);
    /// - a geração da sessão viva é a registrada na obtenção do quadro
    ///   (`inner.last_capture_session_generation`) — uma nova sessão
    ///   com outro ID ou outra geração invalida o resultado;
    /// - a origem registrada na obtenção é a mesma do resultado
    ///   (`inner.last_capture_session_id`);
    /// - a identidade de autorização CARREGADA pelo resultado
    ///   (`result.capture_session_generation`, item 7.2 da auditoria)
    ///   é a geração da sessão viva — um resultado cuja identidade
    ///   não corresponde ao snapshot vigente é descartado, mesmo que
    ///   o estado interno ainda concorde com a origem;
    /// - a geração PROCESSADA vigente é a do resultado
    ///   (`result.capture_generation`) — uma reconfiguração do pool ou
    ///   uma mudança só na resolução de saída invalida resultados
    ///   pendentes da geração anterior;
    /// - a sequência do resultado não está à frente da sequência viva
    ///   (o quadro analisado pertence ao fluxo vigente);
    /// - o snapshot afirma a autorização vigente (`authorized`).
    fn snapshot_matches_result(
        inner: &VisionInner,
        snapshot: &OriginAuthorizationSnapshot,
        result: &VisionFrameResult,
    ) -> bool {
        if !snapshot.authorized {
            return false;
        }
        if snapshot.capture_session_id != result.capture_session_id {
            return false;
        }
        if inner.last_capture_session_id.as_deref() != Some(result.capture_session_id.as_str()) {
            return false;
        }
        if snapshot.session_generation != inner.last_capture_session_generation {
            return false;
        }
        if result.capture_session_generation != snapshot.session_generation {
            return false;
        }
        if snapshot.processed_generation != result.capture_generation {
            return false;
        }
        if snapshot.frame_sequence < result.frame_sequence {
            return false;
        }
        true
    }

    /// Invalidação DEFINITIVA do resultado armazenado (Fase 08.6,
    /// item 8): revogação invalida resultados pendentes E armazenados.
    /// O resultado não volta a ficar disponível sem uma nova análise
    /// de um quadro de origem autorizada; a invalidação fica registrada
    /// no diagnóstico.
    fn invalidate_stored_result(inner: &mut VisionInner, reason: &str) {
        inner.latest_result = None;
        Self::record_error(inner, reason);
    }

    /// Publica um resultado analisado após revalidar a identidade da
    /// sessão (Fase 08.4, item 9) E da origem da captura
    /// (Fase 08.5, item 5; Fase 08.6, item 8). Retorna
    /// `Some(resultado)` quando o resultado pertence à sessão de visão
    /// vigente E à origem de captura ainda autorizada, ou `None`
    /// quando a sessão de visão foi revogada/encerrada, a origem foi
    /// revogada/encerrada, a sessão ou a geração processada mudou
    /// durante a análise — nesse caso o resultado é descartado, nada é
    /// emitido e o cache (que deriva da mesma origem) é invalidado.
    ///
    /// Fase 08.6, item 8 — validar E emitir sob a MESMA autorização:
    /// a revalidação (um snapshot fresco, `capture_origin_identity`),
    /// o armazenamento no cache e a emissão do evento
    /// `vision://detections-updated` acontecem TODOS sob o mesmo
    /// bloqueio interno, nesta ordem, sem soltá-lo entre eles. Não
    /// existe mais o intervalo que havia entre `publish_result`
    /// retornar e `emit_detections` ser chamado pelo `tick`: uma
    /// revogação no meio do caminho não encontra mais um resultado
    /// "validado mas ainda não emitido" para vazar. A emissão sob o
    /// bloqueio é segura quanto à ordem de bloqueios: `emit_detections`
    /// só adquire o bloqueio de `app`, que nenhum caminho adquire
    /// antes do bloqueio interno.
    ///
    /// Item 7.2 da auditoria da Fase 08.6 — revalidação NO MOMENTO DA
    /// EMISSÃO: o bloqueio acima pertence ao Vision Manager, não ao
    /// Capture Manager. O snapshot fresco de validação é lido e o
    /// bloqueio da captura é liberado ANTES da emissão, então uma
    /// revogação concorrente nesse intervalo ainda encontraria um
    /// resultado "validado mas ainda não emitido". Por isso a
    /// publicação é em DUAS fases, sob o mesmo bloqueio interno:
    /// 1. VALIDAÇÃO: um snapshot fresco autoriza o resultado; a
    ///    identidade validada é CARREGADA no resultado
    ///    (`capture_session_generation`, junto com sessão, geração
    ///    processada e sequência) e o resultado é armazenado no cache.
    /// 2. EMISSÃO: imediatamente antes de emitir, um SEGUNDO snapshot
    ///    fresco é lido e a identidade validada é revalidada contra
    ///    ele (`snapshot_still_authorizes`). Se a captura foi revogada
    ///    ou a identidade mudou entre validação e emissão, o resultado
    ///    é descartado — REMOVIDO do cache (não fica armazenado como
    ///    vigente) e NÃO emitido. A janela restante é só o intervalo
    ///    entre essa última leitura e a chamada de emissão, e o que
    ///    escapar por ela é descartado pelo consumidor no momento da
    ///    entrega (`is_result_current` no Rust,
    ///    `vision_get_capture_identity` no frontend).
    fn publish_result(
        &self,
        expected_session_id: &str,
        mut result: VisionFrameResult,
    ) -> Option<VisionFrameResult> {
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return None,
        };
        if inner.state != VisionState::Running
            || inner.session_id.as_deref() != Some(expected_session_id)
        {
            return None;
        }
        // Fase 1 — VALIDAÇÃO: snapshot fresco, ÚNICO ponto de
        // revalidação. A publicação só vale sob a autorização vigente
        // neste instante; a identidade validada é carregada no
        // resultado para a revalidação da fase 2 e para os
        // consumidores.
        let snapshot = self.capture_origin_identity();
        let authorized = snapshot
            .as_ref()
            .map(|snap| Self::snapshot_matches_result(&inner, snap, &result))
            .unwrap_or(false);
        if !authorized {
            match snapshot {
                None => {
                    // Origem revogada/encerrada: o cache deriva da
                    // mesma origem e também é invalidado.
                    Self::invalidate_stored_result(
                        &mut inner,
                        "Resultado visual descartado na publicacao: origem da captura revogada, encerrada ou de geracao divergente.",
                    );
                }
                Some(snap) => {
                    // Origem VIVA, mas o resultado não corresponde a
                    // ela. Se a origem vigente ainda é a registrada na
                    // obtenção (mesma sessão e mesma geração
                    // processada), só o RESULTADO está defasado —
                    // descarta-o sem tocar no cache, que deriva da
                    // origem vigente. Se a origem mudou, o cache
                    // também está defasado e é invalidado.
                    let origin_unchanged =
                        inner.last_capture_session_id.as_deref()
                            == Some(snap.capture_session_id.as_str())
                            && snap.session_generation
                                == inner.last_capture_session_generation
                            && snap.processed_generation
                                == inner.last_processed_generation;
                    if origin_unchanged {
                        Self::record_error(
                            &mut inner,
                            "Resultado visual descartado na publicacao: geracao ou sequencia divergente da origem vigente.",
                        );
                    } else {
                        Self::invalidate_stored_result(
                            &mut inner,
                            "Resultado visual descartado na publicacao: origem da captura revogada, encerrada ou de geracao divergente.",
                        );
                    }
                }
            }
            return None;
        }
        // A identidade validada passa a ser a identidade do resultado:
        // a geração da sessão de captura do snapshot de validação — o
        // consumidor revalida essa identidade contra a autorização
        // vigente no momento da entrega.
        let validated = snapshot.expect("snapshot autorizado pela validacao acima");
        result.capture_session_generation = validated.session_generation;
        let target_fps = inner.config_effective.target_fps;
        let now = Instant::now();
        let fps = match inner.last_analysis_at {
            Some(prev) => {
                let dt = now.duration_since(prev).as_secs_f64();
                if dt > 0.001 { (1.0 / dt).min(target_fps as f64) } else { target_fps as f64 }
            }
            None => target_fps as f64,
        };
        inner.last_analysis_at = Some(now);
        inner.last_processed_sequence = result.frame_sequence;
        inner.frames_analyzed += 1;
        if inner.latency_samples_ms.len() >= 30 {
            inner.latency_samples_ms.pop_front();
        }
        inner.latency_samples_ms.push_back(result.latency_ms);
        result.inference_fps = (fps * 10.0).round() / 10.0;
        inner.latest_result = Some(result.clone());
        self.bump_revision();
        // Fase 2 — EMISSÃO: revalidação da identidade validada contra
        // um snapshot fresco, imediatamente antes de emitir. Se a
        // captura foi revogada ou a identidade mudou entre validação
        // e emissão, o resultado NÃO é emitido e é REMOVIDO do cache
        // — não fica armazenado como vigente.
        let still_authorized = self
            .capture_origin_identity()
            .map(|current| Self::snapshot_still_authorizes(&validated, &current))
            .unwrap_or(false);
        if !still_authorized {
            Self::invalidate_stored_result(
                &mut inner,
                "Resultado visual descartado na emissao: autorizacao da captura revogada ou identidade alterada entre validacao e emissao.",
            );
            self.bump_revision();
            return None;
        }
        // Emissão SOB O MESMO bloqueio e a MESMA autorização
        // revalidada acima — sem janela entre validar e emitir.
        self.emit_detections(&result);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::vision_types::SceneMetrics;
    use crate::capture::capture_engine::{MockCaptureConfig, MockCaptureProvider};
    use crate::windows::monitor_manager::MockMonitorProvider;
    use crate::windows::window_discovery::{MockWindowProvider, RawWindow};
    use crate::windows::window_tracker::NoopHook;
    use crate::windows::WindowManager;

    fn setup_capture_with_content(_pattern_mode: u8) -> (Arc<WindowManager>, Arc<CaptureManager>, String) {
        let wm = Arc::new(WindowManager::with_providers(
            Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(10, 20, "Jogo")])),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let windows = wm.list_windows(Default::default()).expect("list").windows;
        let id = windows[0].window_id.clone();
        wm.select(&id).expect("select");
        let cap_provider = Arc::new(MockCaptureProvider::new(MockCaptureConfig::default()));
        let cm = Arc::new(CaptureManager::with_provider(wm.clone(), cap_provider));
        cm.start_without_admission_for_tests(&id, None, true).expect("start capture");
        cm.tick();
        (wm, cm, id)
    }

    #[test]
    fn vision_lifecycle_start_pause_resume_stop() {
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm);
        assert_eq!(vm.get_status().state, VisionState::Idle);
        let started = vm.start(None).expect("start vision");
        assert_eq!(started.state, VisionState::Running);
        assert!(started.session_id.is_some());
        let paused = vm.pause().expect("pause");
        assert_eq!(paused.state, VisionState::Paused);
        let resumed = vm.resume().expect("resume");
        assert_eq!(resumed.state, VisionState::Running);
        let stopped = vm.stop().expect("stop");
        assert_eq!(stopped.state, VisionState::Idle);
        assert!(stopped.session_id.is_none());
    }

    #[test]
    fn vision_analyzes_captured_frame_and_skips_duplicate_sequence() {
        let (_wm, cm, _id) = setup_capture_with_content(3);
        let vm = VisionManager::new(cm.clone());
        vm.start(Some(VisionConfig { confidence_threshold: 0.25, ..Default::default() })).expect("start");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        let latest = vm.get_latest_detections().expect("resultado");
        assert!(latest.source_width > 0);
        assert!(latest.source_height > 0);
        assert!(!vm.tick(), "quadro duplicado deve ser ignorado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        std::thread::sleep(std::time::Duration::from_millis(115));
        cm.tick();
        assert!(vm.tick(), "novo quadro deve ser analisado");
        assert_eq!(vm.get_status().frames_analyzed, 2);
    }

    #[test]
    fn spatial_analyzer_detects_high_contrast_object() {
        let mut analyzer = SpatialFrameAnalyzer::default();
        let w = 160u32;
        let h = 120u32;
        let mut frame = vec![10u8; (w * h * 4) as usize];
        for px in frame.chunks_exact_mut(4) {
            px[3] = 255;
        }
        for y in 40..80 {
            for x in 60..100 {
                let off = ((y * w + x) * 4) as usize;
                frame[off] = 250;
                frame[off + 1] = 250;
                frame[off + 2] = 250;
            }
        }
        let cfg = VisionConfig { confidence_threshold: 0.4, ..Default::default() };
        let (scene, detections) = analyzer.analyze("cap-1", 1, w, h, &frame, &cfg);
        assert!(scene.contrast_score > 0.1);
        assert!(!detections.is_empty(), "deve detectar o objeto brilhante central");
        let top = &detections[0];
        assert!(top.x >= 0.2 && top.x <= 0.6);
        assert!(top.y >= 0.2 && top.y <= 0.6);
    }

    #[test]
    fn critical_resource_pressure_suspends_and_recovers_vision() {
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm);
        vm.start(None).expect("start");
        assert_eq!(vm.get_status().state, VisionState::Running);
        let susp = vm.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(susp.state, VisionState::Suspended);
        assert!(vm.resume().is_err());
        let rec = vm.apply_resource_state(ResourcePressure::Normal).expect("normal");
        assert_eq!(rec.state, VisionState::Running);
    }

    #[test]
    fn budget_limit_rejects_oversized_vision_start() {
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm);
        vm.set_granted_budget(VisionResourceBudget {
            ram_bytes: Some(512 * 1024),
            vram_bytes: None,
            max_inference_fps: Some(5),
        }).expect("budget");
        let err = vm.start(None).expect_err("deve rejeitar acima do orcamento");
        assert_eq!(err.code, "RESOURCE_BUDGET_EXCEEDED");
    }

    #[test]
    fn config_validation_rejects_invalid_values() {
        let mut cfg = VisionConfig::default();
        cfg.confidence_threshold = 1.5;
        assert!(cfg.validate().is_err());
        cfg = VisionConfig::default();
        cfg.mode = VisionEngineMode::LocalModelPipeline;
        cfg.model_id = None;
        assert!(cfg.validate().is_err());
        cfg.model_id = Some("yolov8n-local".to_string());
        assert!(cfg.validate().is_ok());
    }

    fn setup_capture_two_windows() -> (Arc<WindowManager>, Arc<CaptureManager>, String, String) {
        let provider = Arc::new(MockWindowProvider::new(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]));
        let wm = Arc::new(WindowManager::with_providers(
            provider,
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
        let cap_provider = Arc::new(MockCaptureProvider::new(MockCaptureConfig::default()));
        let cm = Arc::new(CaptureManager::with_provider(wm.clone(), cap_provider));
        cm.start_without_admission_for_tests(&ids[0], None, true).expect("start capture");
        cm.tick();
        (wm, cm, ids[0].clone(), ids[1].clone())
    }

    /// Origem viva da captura no instante da chamada: (capture
    /// session id, session generation, geração PROCESSADA, sequência do
    /// quadro mais recente). Usado para construir resultados de teste
    /// com identidade de origem coerente com a captura real.
    fn live_origin(cm: &CaptureManager) -> (String, u64, u64, u64) {
        let session = cm.get_status().session.expect("sessao de captura viva");
        let (_native_gen, processed_gen, slot) = cm
            .latest_processed_frame_for_consumer()
            .expect("quadro disponivel");
        (session.session_id, session.generation, processed_gen, slot.metadata.sequence)
    }

    fn frame_result_for(
        vision_session_id: &str,
        capture_session_id: &str,
        capture_session_generation: u64,
        capture_generation: u64,
        frame_sequence: u64,
    ) -> VisionFrameResult {
        VisionFrameResult {
            vision_session_id: vision_session_id.to_string(),
            capture_session_id: capture_session_id.to_string(),
            capture_session_generation,
            capture_generation,
            frame_sequence,
            source_width: 640,
            source_height: 360,
            mode: VisionEngineMode::NativeSpatialAnalyzer,
            model_label: "Analisador Espacial Nativo (CPU)".to_string(),
            latency_ms: 1.0,
            inference_fps: 0.0,
            scene: SceneMetrics::default(),
            detections: Vec::new(),
            analyzed_at: "1970-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn disabled_manager_consumes_no_frames() {
        // Fase 08.4, itens 10 e 14: o Vision Manager nasce desabilitado —
        // sem `vision_start`, nenhum quadro é consumido mesmo com uma
        // captura ativa produzindo quadros.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        assert!(!vm.is_enabled(), "manager nasce desabilitado");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        for _ in 0..3 {
            cm.tick();
            assert!(!vm.tick(), "manager desabilitado nao deve analisar quadros");
        }
        assert_eq!(vm.get_status().frames_analyzed, 0);
        assert!(vm.get_latest_detections().is_none());
        assert_eq!(vm.get_status().state, VisionState::Idle);
    }

    #[test]
    fn revocation_before_delivery_yields_no_frame() {
        // Fase 08.4, itens 9 e 14: revogação antes da entrega ao
        // consumidor → quadro indisponível. O Vision Manager trata o
        // `None` de `latest_frame_for_consumer` como "sem quadro", sem
        // caminho alternativo — nenhum quadro novo é analisado.
        // Fase 08.5, item 5: o resultado publicado ANTES da revogação
        // também deixa de ser disponibilizável — a consulta invalida e
        // remove do cache o resultado cuja origem foi revogada.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        vm.start(None).expect("start vision");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        assert!(vm.get_latest_detections().is_some(), "resultado disponivel antes da revogacao");
        // Revogação: a seleção muda para outra janela e o poll do
        // Capture Manager encerra a sessão (comportamento existente).
        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        assert!(!vm.tick(), "quadro revogado nao deve ser entregue ao consumidor");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        assert!(
            vm.get_latest_detections().is_none(),
            "resultado de origem revogada deve ser invalidado e removido do cache"
        );
    }

    #[test]
    fn stale_session_result_is_discarded() {
        // Fase 08.4, itens 9 e 14 + Fase 08.5, item 5: revogação da
        // sessão de visão durante o processamento → o resultado da
        // sessão encerrada é descartado na publicação; o resultado da
        // sessão vigente, com origem de captura ainda autorizada, é
        // aceito. Os resultados fabricados usam a origem REAL da
        // captura viva (id, geração processada e sequência) —
        // a revalidação da origem (item 5) rejeitaria identidade
        // inventada mesmo para a sessão vigente.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        let first = vm.start(None).expect("start 1");
        let first_sid = first.session_id.clone().expect("sessao 1");
        assert!(vm.tick(), "quadro da sessao 1 analisado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        // A sessão 1 é encerrada e uma nova começa antes da publicação
        // do resultado tardio.
        vm.stop().expect("stop 1");
        let second = vm.start(None).expect("start 2");
        let second_sid = second.session_id.clone().expect("sessao 2");
        assert_ne!(first_sid, second_sid);
        assert_eq!(vm.get_status().frames_analyzed, 0);
        // A sessão 2 registra a origem com um tick antes de publicar
        // um resultado com ela — a revalidação compara com a origem
        // registrada na obtenção do quadro.
        assert!(vm.tick(), "quadro da sessao 2 analisado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        assert_eq!(
            vm.inner.lock().expect("inner").last_capture_session_generation,
            cap_gen,
            "geracao da sessao de captura registrada na obtencao do quadro"
        );

        let stale = frame_result_for(&first_sid, &cap_sid, cap_gen, cfg_gen, seq);
        assert!(
            vm.publish_result(&first_sid, stale).is_none(),
            "resultado de sessao revogada deve ser descartado"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1);

        let current = frame_result_for(&second_sid, &cap_sid, cap_gen, cfg_gen, seq);
        assert!(
            vm.publish_result(&second_sid, current).is_some(),
            "resultado da sessao vigente deve ser publicado"
        );
        assert_eq!(vm.get_status().frames_analyzed, 2);
        assert_eq!(
            vm.get_latest_detections().expect("resultado").vision_session_id,
            second_sid
        );
    }

    #[test]
    fn revocation_during_analysis_discards_pending_result() {
        // Fase 08.5, item 5 / item 13: quadro autorizado recebido →
        // análise inicia → usuário revoga a autorização → análise
        // conclui → o resultado NÃO pode ser publicado. A revogação
        // acontece entre a obtenção do quadro (o tick registra a
        // origem) e a publicação tardia do resultado da mesma sessão
        // de visão — a sessão de visão continua Running, só a ORIGEM
        // foi revogada.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        let started = vm.start(None).expect("start vision");
        let vision_sid = started.session_id.clone().expect("sessao de visao");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert_eq!(vm.get_status().frames_analyzed, 1);
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        // Revogação: a seleção muda e o poll encerra a sessão de captura.
        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        assert_eq!(vm.get_status().state, VisionState::Running);
        // Publicação tardia do resultado da análise em curso: descartada.
        let pending = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen, seq);
        assert!(
            vm.publish_result(&vision_sid, pending).is_none(),
            "resultado de origem revogada deve ser descartado na publicacao"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1, "nenhum resultado novo apos a revogacao");
        assert!(!vm.tick(), "sem origem autorizada, nenhum quadro novo e analisado");
    }

    #[test]
    fn revoked_origin_result_is_removed_from_cache() {
        // Fase 08.5, item 5 / item 13: consulta de resultado após a
        // revogação → cache indisponível. O resultado publicado antes
        // da revogação é invalidado e removido — consultas seguintes
        // também retornam `None`, sem ressuscitar o resultado.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        vm.start(None).expect("start vision");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert!(vm.get_latest_detections().is_some(), "resultado disponivel antes da revogacao");
        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        assert!(
            vm.get_latest_detections().is_none(),
            "resultado de origem revogada nao pode ser consultado"
        );
        assert!(
            vm.get_latest_detections().is_none(),
            "cache invalidado nao ressuscita o resultado"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1);
        assert!(
            vm.get_diagnostics().recent_errors.iter().any(|e| e.message.contains("invalidado")),
            "invalidacao do cache deve ficar registrada no diagnostico"
        );
    }

    #[test]
    fn origin_snapshot_is_consistent_while_authorized_and_none_after_revocation() {
        // Fase 08.6, item 8: UMA operação consistente produz TODA a
        // identidade da origem — Vision Session ID (fora do snapshot,
        // validado pelo chamador), Capture Session ID, Session
        // Generation, geração processada, Frame Sequence e autorização
        // vigente — sem consultas separadas. Após a revogação, não há
        // snapshot: a origem deixa de ser autorizada.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        vm.start(None).expect("start vision");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        let (snapshot, slot) = vm.origin_snapshot().expect("snapshot autorizado");
        assert_eq!(snapshot.capture_session_id, cap_sid);
        assert_eq!(snapshot.session_generation, cap_gen);
        assert_eq!(snapshot.processed_generation, cfg_gen);
        assert_eq!(snapshot.frame_sequence, seq);
        assert_eq!(slot.metadata.sequence, seq);
        assert!(snapshot.authorized);
        assert!(vm.capture_origin_identity().is_some(), "identidade disponivel enquanto autorizada");

        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        assert!(vm.origin_snapshot().is_none(), "sem snapshot apos a revogacao");
        assert!(vm.capture_origin_identity().is_none(), "sem identidade apos a revogacao");
    }

    #[test]
    fn revocation_during_publication_invalidates_stored_result() {
        // Fase 08.6, item 12 — "Revogação durante publicação visual →
        // Resultado invalidado": o resultado publicado ANTES da
        // revogação estava no cache; a publicação tardia de um
        // resultado pendente (mesma sessão de visão, origem revogada)
        // é descartada E o resultado armazenado é invalidado — a
        // revogação invalida resultados pendentes E armazenados.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        let started = vm.start(None).expect("start vision");
        let vision_sid = started.session_id.clone().expect("sessao de visao");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert!(vm.get_latest_detections().is_some(), "resultado armazenado antes da revogacao");
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        // Revogação entre a análise e a publicação tardia.
        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        let pending = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen, seq);
        assert!(
            vm.publish_result(&vision_sid, pending).is_none(),
            "publicacao durante revogacao deve ser descartada"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1, "nenhum resultado novo apos a revogacao");
        // A falha na publicação invalidou o cache — sem depender da
        // consulta para isso: o estado interno já não guarda o resultado.
        assert!(
            vm.inner.lock().expect("inner").latest_result.is_none(),
            "resultado armazenado deve ser invalidado na revogacao durante a publicacao"
        );
        assert!(vm.get_latest_detections().is_none(), "cache indisponivel apos a revogacao");
    }

    #[test]
    fn publish_rejects_stale_generation_and_ahead_sequence() {
        // Fase 08.6, item 8: a comparação do resultado contra o
        // snapshot fresco rejeita geração processada divergente e
        // sequência à frente do fluxo vigente — sem invalidar o cache
        // quando a origem VIGENTE não mudou (só o resultado está
        // defasado). A origem viva continua autorizada e o resultado
        // armazenado permanece consultável.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        let started = vm.start(None).expect("start vision");
        let vision_sid = started.session_id.clone().expect("sessao de visao");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        assert!(vm.get_latest_detections().is_some(), "resultado armazenado");
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);

        let stale_generation = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen + 1, seq);
        assert!(
            vm.publish_result(&vision_sid, stale_generation).is_none(),
            "geracao processada divergente deve ser rejeitada"
        );
        let ahead_sequence = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen, seq + 10);
        assert!(
            vm.publish_result(&vision_sid, ahead_sequence).is_none(),
            "sequencia a frente do fluxo vigente deve ser rejeitada"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1, "nenhum resultado novo");
        assert!(
            vm.get_latest_detections().is_some(),
            "origem vigente inalterada: o resultado armazenado permanece disponivel"
        );
    }

    #[test]
    fn stale_in_transit_event_is_discarded_by_consumer() {
        // Fase 08.6, item 8 / item 12 — "evento antigo em trânsito após
        // revogação → descartado pelo consumidor": um resultado emitido
        // quando a origem era válida e recebido DEPOIS da revogação
        // deve ser descartado no momento da entrega
        // (`is_result_current` verifica geração/sequência contra o
        // snapshot vigente). O mesmo vale para um resultado de geração
        // processada divergente ou de sequência à frente do fluxo,
        // mesmo com a origem ainda autorizada.
        let (wm, cm, _id_a, id_b) = setup_capture_two_windows();
        let vm = VisionManager::new(cm.clone());
        let started = vm.start(None).expect("start vision");
        let vision_sid = started.session_id.clone().expect("sessao de visao");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        let in_transit = vm.get_latest_detections().expect("evento emitido");
        assert!(vm.is_result_current(&in_transit), "evento vigente deve ser aceito na entrega");
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        let stale_generation = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen + 1, seq);
        assert!(
            !vm.is_result_current(&stale_generation),
            "geracao processada divergente deve ser descartada na entrega"
        );
        let ahead_sequence = frame_result_for(&vision_sid, &cap_sid, cap_gen, cfg_gen, seq + 10);
        assert!(
            !vm.is_result_current(&ahead_sequence),
            "sequencia a frente do fluxo deve ser descartada na entrega"
        );

        // Revogação: o evento que já estava em trânsito deixa de ser
        // vigente e deve ser descartado pelo consumidor.
        wm.select(&id_b).expect("select B");
        cm.tick();
        assert_eq!(cm.get_status().state, crate::capture::capture_types::CaptureState::Idle);
        assert!(
            !vm.is_result_current(&in_transit),
            "evento antigo em transito apos a revogacao deve ser descartado pelo consumidor"
        );
    }

    #[test]
    fn emission_revalidation_rejects_revoked_or_changed_identity() {
        // Item 7.2 da auditoria da Fase 08.6 — revalidação NO MOMENTO
        // DA EMISSÃO (`snapshot_still_authorizes`, comparação pura):
        // a identidade validada na publicação só autoriza a emissão
        // enquanto a autorização vigente AINDA é a mesma. A janela
        // entre validação e emissão não pode ser reproduzida de forma
        // determinística num teste single-thread (as duas leituras
        // acontecem dentro de `publish_result`), então a lógica da
        // segunda fase é testada aqui diretamente; o caminho completo
        // é exercido pelos testes de publicação e de entrega.
        let validated = OriginAuthorizationSnapshot {
            capture_session_id: "cap-1".to_string(),
            session_generation: 3,
            processed_generation: 2,
            frame_sequence: 7,
            authorized: true,
        };
        // Identidade idêntica, ou com o fluxo avançado, autoriza.
        assert!(VisionManager::snapshot_still_authorizes(&validated, &validated));
        let advanced = OriginAuthorizationSnapshot { frame_sequence: 9, ..validated.clone() };
        assert!(VisionManager::snapshot_still_authorizes(&validated, &advanced));
        // Revogação: autorização vigente falsa não autoriza.
        let revoked = OriginAuthorizationSnapshot { authorized: false, ..validated.clone() };
        assert!(!VisionManager::snapshot_still_authorizes(&validated, &revoked));
        // Outra sessão de captura não autoriza.
        let other_session = OriginAuthorizationSnapshot {
            capture_session_id: "cap-2".to_string(),
            ..validated.clone()
        };
        assert!(!VisionManager::snapshot_still_authorizes(&validated, &other_session));
        // Nova geração da mesma sessão não autoriza.
        let new_generation = OriginAuthorizationSnapshot {
            session_generation: 4,
            ..validated.clone()
        };
        assert!(!VisionManager::snapshot_still_authorizes(&validated, &new_generation));
        // Reconfiguração / mudança só na resolução de saída entre
        // validação e emissão não autoriza.
        let new_processed = OriginAuthorizationSnapshot {
            processed_generation: 3,
            ..validated.clone()
        };
        assert!(!VisionManager::snapshot_still_authorizes(&validated, &new_processed));
        // Sequência vigente regredida não autoriza.
        let regressed = OriginAuthorizationSnapshot { frame_sequence: 5, ..validated.clone() };
        assert!(!VisionManager::snapshot_still_authorizes(&validated, &regressed));
    }

    #[test]
    fn published_result_carries_verifiable_authorization_identity() {
        // Item 7.2 da auditoria da Fase 08.6 — o resultado publicado
        // CARREGA a identidade de autorização verificável (geração da
        // sessão de captura validada, junto com sessão, geração
        // processada e sequência). Um resultado cuja identidade
        // carregada não corresponde à autorização vigente é descartado
        // na publicação E na entrega, mesmo com todo o resto coerente.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        let started = vm.start(None).expect("start vision");
        let vision_sid = started.session_id.clone().expect("sessao de visao");
        assert!(vm.tick(), "primeiro quadro deve ser analisado");
        let published = vm.get_latest_detections().expect("resultado publicado");
        let (cap_sid, cap_gen, cfg_gen, seq) = live_origin(&cm);
        assert_eq!(published.capture_session_id, cap_sid);
        assert_eq!(
            published.capture_session_generation, cap_gen,
            "resultado publicado carrega a geracao da sessao de captura validada"
        );
        assert_eq!(published.capture_generation, cfg_gen);
        assert_eq!(published.frame_sequence, seq);
        assert!(vm.is_result_current(&published), "identidade carregada e vigente: aceito na entrega");

        // Identidade carregada FORJADA (geração da sessão divergente):
        // rejeitada na publicação e na entrega, sem tocar no cache.
        let forged = frame_result_for(&vision_sid, &cap_sid, cap_gen + 1, cfg_gen, seq);
        assert!(
            vm.publish_result(&vision_sid, forged).is_none(),
            "resultado com identidade de autorizacao divergente deve ser descartado na publicacao"
        );
        let forged = frame_result_for(&vision_sid, &cap_sid, cap_gen + 1, cfg_gen, seq);
        assert!(
            !vm.is_result_current(&forged),
            "resultado com identidade de autorizacao divergente deve ser descartado na entrega"
        );
        assert_eq!(vm.get_status().frames_analyzed, 1, "nenhum resultado novo");
        assert!(
            vm.get_latest_detections().is_some(),
            "origem vigente inalterada: o resultado armazenado permanece disponivel"
        );
    }

    #[test]
    fn vision_start_is_the_only_activation_path() {
        // Fase 08.4, itens 10 e 14: nenhum comando além de `vision_start`
        // ativa o processamento — recurso/config só operam sobre um
        // manager já ativado, ou retornam erro/estado inativo.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        assert!(!vm.is_enabled());
        assert!(vm.resume().is_err(), "resume sem ativacao nao ativa");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.apply_resource_state(ResourcePressure::Normal).expect("normal");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.set_granted_budget(VisionResourceBudget {
            ram_bytes: Some(64 * 1024 * 1024),
            vram_bytes: None,
            max_inference_fps: Some(10),
        })
        .expect("budget");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.update_config(VisionConfig::default()).expect("config");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.report_backend_unavailable(true).expect("backend off");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.report_backend_unavailable(false).expect("backend on");
        assert!(!vm.tick(), "sem ativacao, nenhum quadro e consumido");
        assert_eq!(vm.get_status().frames_analyzed, 0);
        assert!(!vm.is_enabled());

        // Só `vision_start` ativa.
        let started = vm.start(None).expect("start");
        assert!(vm.is_enabled());
        assert_eq!(started.state, VisionState::Running);

        // Após o encerramento, nada reativa: nem resume, nem a
        // normalização de recursos.
        vm.stop().expect("stop");
        assert!(!vm.is_enabled());
        assert!(vm.resume().is_err());
        vm.apply_resource_state(ResourcePressure::Normal).expect("normal pos-stop");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        assert!(!vm.tick());
        assert_eq!(vm.get_status().frames_analyzed, 0);
    }

    #[test]
    fn suspended_vision_does_not_auto_resume_after_stop() {
        // Fase 08.4, item 10: a retomada automática por normalização de
        // recursos só vale para um manager ATIVADO — após `stop()`, o
        // manager permanece inerte mesmo com pressão normal.
        let (_wm, cm, _id) = setup_capture_with_content(1);
        let vm = VisionManager::new(cm.clone());
        vm.start(None).expect("start");
        vm.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(vm.get_status().state, VisionState::Suspended);
        vm.stop().expect("stop");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        vm.apply_resource_state(ResourcePressure::Normal).expect("normal");
        assert_eq!(vm.get_status().state, VisionState::Idle);
        assert!(!vm.is_enabled());
        assert!(!vm.tick());
    }
}