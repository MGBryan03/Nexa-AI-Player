use super::vision_analyzer::SpatialFrameAnalyzer;
use super::vision_types::{
    estimate_vision_memory_bytes, VisionConfig, VisionDiagnosticEntry, VisionDiagnostics,
    VisionEngineMode, VisionFrameResult, VisionResourceBudget, VisionState, VisionStatus,
};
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
    last_capture_generation: u64,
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
                last_capture_generation: 0,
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
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(app);
        }
    }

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
                    mgr.tick();
                    thread::sleep(Duration::from_millis(mgr.recommended_poll_ms()));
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
        inner.state = VisionState::Running;
        inner.state_reason = "Pipeline de visao computacional ativo.".to_string();
        inner.config_requested = requested;
        inner.config_effective = effective;
        inner.analyzer.reset();
        inner.last_capture_session_id = None;
        inner.last_capture_generation = 0;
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
        } else if inner.state == VisionState::Suspended {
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

    pub fn get_latest_detections(&self) -> Option<VisionFrameResult> {
        self.inner.lock().ok().and_then(|g| g.latest_result.clone())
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
    pub fn tick(&self) -> bool {
        let Some((generation, slot)) = self.capture_manager.latest_frame_for_consumer() else {
            return false;
        };

        let (vision_session_id, config) = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running {
                return false;
            }
            let Some(sid) = inner.session_id.clone() else {
                return false;
            };
            let same_stream = inner.last_capture_session_id.as_deref() == Some(&slot.metadata.session_id)
                && inner.last_capture_generation == generation;
            if same_stream && slot.metadata.sequence <= inner.last_processed_sequence {
                return false;
            }
            if !same_stream {
                inner.analyzer.reset();
                inner.last_capture_session_id = Some(slot.metadata.session_id.clone());
                inner.last_capture_generation = generation;
                inner.last_processed_sequence = 0;
            }
            (sid, inner.config_effective.clone())
        };

        let started = Instant::now();
        let (scene, detections) = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running {
                return false;
            }
            inner.analyzer.analyze(
                &slot.metadata.session_id,
                generation,
                slot.metadata.width,
                slot.metadata.height,
                &slot.bytes,
                &config,
            )
        };
        let elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0).max(0.01);

        let result = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            if inner.state != VisionState::Running {
                return false;
            }
            let now = Instant::now();
            let fps = match inner.last_analysis_at {
                Some(prev) => {
                    let dt = now.duration_since(prev).as_secs_f64();
                    if dt > 0.001 { (1.0 / dt).min(config.target_fps as f64) } else { config.target_fps as f64 }
                }
                None => config.target_fps as f64,
            };
            inner.last_analysis_at = Some(now);
            inner.last_processed_sequence = slot.metadata.sequence;
            inner.frames_analyzed += 1;
            if inner.latency_samples_ms.len() >= 30 {
                inner.latency_samples_ms.pop_front();
            }
            inner.latency_samples_ms.push_back(elapsed_ms);

            let model_label = match config.mode {
                VisionEngineMode::NativeSpatialAnalyzer => "Analisador Espacial Nativo (CPU)".to_string(),
                VisionEngineMode::LocalModelPipeline => config.model_label.clone().unwrap_or_else(|| "Modelo Local".to_string()),
            };

            let res = VisionFrameResult {
                vision_session_id,
                capture_session_id: slot.metadata.session_id.clone(),
                capture_generation: generation,
                frame_sequence: slot.metadata.sequence,
                source_width: slot.metadata.width,
                source_height: slot.metadata.height,
                mode: config.mode,
                model_label,
                latency_ms: (elapsed_ms * 100.0).round() / 100.0,
                inference_fps: (fps * 10.0).round() / 10.0,
                scene,
                detections,
                analyzed_at: now_rfc3339(),
            };
            inner.latest_result = Some(res.clone());
            self.bump_revision();
            res
        };

        self.emit_detections(&result);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        cm.start(&id, None, true).expect("start capture");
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
}