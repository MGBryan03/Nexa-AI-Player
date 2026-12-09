use serde::{Deserialize, Serialize};

pub const MAX_VISION_DETECTIONS: usize = 64;
pub const DEFAULT_VISION_FPS: u32 = 10;
pub const MAX_VISION_FPS: u32 = 30;
pub const VISION_BASE_OVERHEAD_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VisionState {
    Idle,
    Running,
    Paused,
    Suspended,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VisionEngineMode {
    NativeSpatialAnalyzer,
    LocalModelPipeline,
}

impl Default for VisionEngineMode {
    fn default() -> Self {
        Self::NativeSpatialAnalyzer
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRoi {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for NormalizedRoi {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }
    }
}

impl NormalizedRoi {
    pub fn validate(&self) -> Result<(), String> {
        if !self.x.is_finite() || !self.y.is_finite() || !self.width.is_finite() || !self.height.is_finite() {
            return Err("ROI contem valores nao finitos.".to_string());
        }
        if self.x < 0.0 || self.y < 0.0 || self.width < 0.05 || self.height < 0.05 {
            return Err("ROI deve ter origem >= 0 e dimensoes minimas de 0.05.".to_string());
        }
        if self.x + self.width > 1.0001 || self.y + self.height > 1.0001 {
            return Err("ROI excede os limites normalizados [0..1].".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionConfig {
    pub mode: VisionEngineMode,
    pub model_id: Option<String>,
    pub model_label: Option<String>,
    pub confidence_threshold: f64,
    pub target_fps: u32,
    pub max_detections: usize,
    pub roi: NormalizedRoi,
    pub enable_motion_detection: bool,
}

impl Default for VisionConfig {
    fn default() -> Self {
        Self {
            mode: VisionEngineMode::NativeSpatialAnalyzer,
            model_id: None,
            model_label: None,
            confidence_threshold: 0.45,
            target_fps: DEFAULT_VISION_FPS,
            max_detections: 16,
            roi: NormalizedRoi::default(),
            enable_motion_detection: true,
        }
    }
}

impl VisionConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.confidence_threshold.is_finite() || !(0.05..=0.99).contains(&self.confidence_threshold) {
            return Err(format!("confidence_threshold fora do intervalo 0.05..=0.99: {}.", self.confidence_threshold));
        }
        if !(1..=MAX_VISION_FPS).contains(&self.target_fps) {
            return Err(format!("target_fps de visao fora do intervalo 1..={MAX_VISION_FPS}: {}.", self.target_fps));
        }
        if self.max_detections == 0 || self.max_detections > MAX_VISION_DETECTIONS {
            return Err(format!("max_detections fora do intervalo 1..={MAX_VISION_DETECTIONS}: {}.", self.max_detections));
        }
        if self.mode == VisionEngineMode::LocalModelPipeline {
            let valid = self.model_id.as_deref().map(|m| !m.trim().is_empty()).unwrap_or(false);
            if !valid {
                return Err("Modo local_model_pipeline exige um model_id valido.".to_string());
            }
        }
        self.roi.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetectionBox {
    pub id: String,
    pub label: String,
    pub class_id: u32,
    pub confidence: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub motion_score: f64,
    pub luminance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct SceneMetrics {
    pub mean_luminance: f64,
    pub contrast_score: f64,
    pub motion_ratio: f64,
    pub edge_density: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionFrameResult {
    pub vision_session_id: String,
    pub capture_session_id: String,
    /// Geração da SESSÃO de captura que originou o resultado
    /// (Fase 08.6, item 7.2 da auditoria): junto com
    /// `capture_session_id`, `capture_generation` e `frame_sequence`,
    /// forma a identidade de autorização VERIFICÁVEL carregada pelo
    /// resultado publicado — a mesma `OriginAuthorizationSnapshot`
    /// validada na publicação e revalidada no momento da emissão.
    /// Um consumidor (Rust ou frontend) revalida essa identidade
    /// contra a autorização vigente da captura e descarta o resultado
    /// quando a sessão foi revogada ou a geração mudou entre a
    /// validação e a entrega. Preenchida na publicação a partir do
    /// snapshot validado; `0` nunca é emitido por um resultado real.
    pub capture_session_generation: u64,
    /// Geração PROCESSADA do quadro que originou o resultado
    /// (Fase 08.5, item 9): resolução de saída vigente na obtenção do
    /// quadro. Uma mudança só na resolução de saída invalida
    /// resultados pendentes, sem exigir recriação do frame pool.
    pub capture_generation: u64,
    pub frame_sequence: u64,
    pub source_width: u32,
    pub source_height: u32,
    pub mode: VisionEngineMode,
    pub model_label: String,
    pub latency_ms: f64,
    pub inference_fps: f64,
    pub scene: SceneMetrics,
    pub detections: Vec<DetectionBox>,
    pub analyzed_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VisionResourceBudget {
    pub ram_bytes: Option<u64>,
    pub vram_bytes: Option<u64>,
    pub max_inference_fps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionStatus {
    pub state: VisionState,
    pub session_id: Option<String>,
    pub capture_session_id: Option<String>,
    pub state_reason: String,
    pub config_requested: VisionConfig,
    pub config_effective: VisionConfig,
    pub resource_state: crate::capture::ResourcePressure,
    pub telemetry_unavailable: bool,
    pub frames_analyzed: u64,
    pub frames_skipped: u64,
    pub average_latency_ms: Option<f64>,
    pub inference_fps: Option<f64>,
    pub allocated_bytes: u64,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionDiagnosticEntry {
    pub at: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionDiagnostics {
    pub status: VisionStatus,
    pub granted_budget: VisionResourceBudget,
    pub estimated_memory_bytes: u64,
    pub recent_errors: Vec<VisionDiagnosticEntry>,
}

pub fn estimate_vision_memory_bytes(width: u32, height: u32, config: &VisionConfig) -> u64 {
    let frame_bytes = (width as u64).saturating_mul(height as u64).saturating_mul(4);
    let model_reserve = match config.mode {
        VisionEngineMode::NativeSpatialAnalyzer => 0,
        VisionEngineMode::LocalModelPipeline => 16 * 1024 * 1024,
    };
    VISION_BASE_OVERHEAD_BYTES
        .saturating_add(frame_bytes.saturating_mul(2))
        .saturating_add(model_reserve)
}