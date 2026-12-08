//! Contratos do Capture Manager — Fase 08 (itens 11–20).
//!
//! Fonte de verdade dos contratos de captura; o frontend os espelha com
//! Zod (`src/shared/captureContracts.ts`). Todos os contratos usam
//! `snake_case` (mesmo padrão dos contratos de janelas da Fase 07) e são
//! validados no frontend — nenhuma resposta nativa é aceita com cast
//! inseguro.
//!
//! Regras que estes contratos impõem:
//! - Métricas indisponíveis são `Option` (`None`), **nunca zero como
//!   substituto** (item 18).
//! - O `row_pitch` é o espaçamento REAL entre linhas da textura — nunca
//!   se presume `largura × 4` (item 12).
//! - Os quatro timestamps (captura, recebimento, processamento,
//!   apresentação) são campos distintos (item 12).
//! - Quadros nunca trafegam por eventos JSON: o transporte é binário,
//!   limitado e separado dos comandos de controle (itens 14 e 19).

use serde::{Deserialize, Serialize};

/// Versão do contrato de captura (padronizada com a versão do app, 0.8.0).
pub const CAPTURE_CONTRACT_VERSION: &str = "0.8.0";

/// Buffers de aplicação por padrão (item 24: até 3 por padrão).
pub const DEFAULT_BUFFER_SLOTS: usize = 3;

/// Teto de buffers configuráveis (item 13: memória limitada).
pub const MAX_BUFFER_SLOTS: usize = 8;

/// Prévia visual: dimensões máximas do transporte binário limitado
/// (item 19). A prévia é reduzida (sem distorção — proporção preservada)
/// e servida sob demanda, nunca como fluxo contínuo de quadros completos.
pub const PREVIEW_MAX_WIDTH: u32 = 320;
pub const PREVIEW_MAX_HEIGHT: u32 = 180;

/// Teto de bytes de uma prévia (320 × 180 BGRA8).
pub const MAX_PREVIEW_BYTES: usize = (PREVIEW_MAX_WIDTH as usize) * (PREVIEW_MAX_HEIGHT as usize) * 4;

/// Taxa máxima da prévia (quadros por segundo servidos ao frontend).
pub const PREVIEW_MAX_FPS: u32 = 10;

/// Janela temporal das médias e percentis de estatísticas (item 18).
pub const STATS_WINDOW_MS: u64 = 5_000;

/// Histórico de transições retido no diagnóstico (item 11).
pub const MAX_EVENT_HISTORY: usize = 200;

/// Erros recentes retidos no diagnóstico.
pub const MAX_RECENT_ERRORS: usize = 20;

/// Estado da máquina de estados da captura (item 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CaptureState {
    Idle,
    Validating,
    Initializing,
    Capturing,
    Paused,
    Suspended,
    Reconfiguring,
    Stopping,
    Stopped,
    Error,
}

/// Transições permitidas da máquina de estados (item 11).
///
/// `Error` pode ser alcançado a partir de qualquer estado não terminal;
/// `Stopped` só a partir de `Stopping` (o encerramento sempre libera
/// recursos antes de confirmar o fim — item 25: nenhuma sessão abandonada).
pub fn can_transition(from: CaptureState, to: CaptureState) -> bool {
    use CaptureState::*;
    match (from, to) {
        (Idle, Validating) => true,
        (Validating, Initializing) | (Validating, Error) | (Validating, Idle) => true,
        (Initializing, Capturing) | (Initializing, Error) | (Initializing, Stopping) => true,
        (Capturing, Paused)
        | (Capturing, Suspended)
        | (Capturing, Reconfiguring)
        | (Capturing, Stopping)
        | (Capturing, Error) => true,
        (Paused, Capturing) | (Paused, Stopping) | (Paused, Error) => true,
        (Suspended, Capturing)
        | (Suspended, Reconfiguring)
        | (Suspended, Stopping)
        | (Suspended, Error) => true,
        (Reconfiguring, Capturing)
        | (Reconfiguring, Suspended)
        | (Reconfiguring, Stopping)
        | (Reconfiguring, Error) => true,
        (Stopping, Stopped) | (Stopping, Error) => true,
        (Stopped, Idle) => true,
        (Error, Idle) | (Error, Stopping) => true,
        (_, Error) => true,
        _ => false,
    }
}

/// Perfil de processamento de quadros (item 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureProfile {
    Minimal,
    Low,
    Balanced,
    High,
    Extreme,
    Custom,
}

/// Formato dos pixels de um quadro (item 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    Bgra8,
    Rgba8,
    Unknown,
}

impl PixelFormat {
    /// Bytes por pixel do formato (BGRA8/RGBA8 = 4).
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            PixelFormat::Bgra8 | PixelFormat::Rgba8 => 4,
            PixelFormat::Unknown => 0,
        }
    }
}

/// Disponibilidade de um quadro (item 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FrameAvailability {
    Available,
    Unavailable,
}

/// Pressão operacional do Resource Management Engine (item 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResourcePressure {
    Normal,
    Constrained,
    Degraded,
    Critical,
    Recovering,
}

impl ResourcePressure {
    /// Converte o estado operacional do backend (`NORMAL`, `CONSTRAINED`,
    /// `DEGRADED`, `CRITICAL`, `RECOVERING`) — qualquer outro valor é
    /// rejeitado pelo chamador, nunca presumido como `NORMAL`.
    pub fn from_operational_state(value: &str) -> Option<Self> {
        match value {
            "NORMAL" => Some(ResourcePressure::Normal),
            "CONSTRAINED" => Some(ResourcePressure::Constrained),
            "DEGRADED" => Some(ResourcePressure::Degraded),
            "CRITICAL" => Some(ResourcePressure::Critical),
            "RECOVERING" => Some(ResourcePressure::Recovering),
            _ => None,
        }
    }
}

/// Metadados estruturados de um quadro capturado (item 12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureFrameMetadata {
    pub frame_id: u64,
    pub session_id: String,
    pub sequence: u64,
    pub window_id: String,
    /// Horário da captura (no provedor).
    pub captured_at: String,
    /// Horário do recebimento (no Capture Manager).
    pub received_at: String,
    /// Horário do processamento (validação + buffer), quando processado.
    pub processed_at: Option<String>,
    /// Horário da apresentação (prévia servida), quando apresentado.
    pub presented_at: Option<String>,
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    /// Espaçamento REAL entre linhas da textura (item 12): pode ser maior
    /// que `width × 4` por alinhamento — nunca presumido.
    pub row_pitch: u32,
    pub buffer_size: u64,
    /// Latência observável da captura (provedor → recebimento).
    pub capture_latency_ms: Option<f64>,
    pub geometry_revision: u64,
    pub availability: FrameAvailability,
}

/// Configuração de captura (item 15).
///
/// As resoluções são LIMITES da saída processada, não garantia de captura
/// nativa nessas dimensões; a proporção original é sempre preservada
/// (`preserve_aspect_ratio`), sem distorção de janela retangular para
/// imagem quadrada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureConfig {
    pub profile: CaptureProfile,
    /// Quadros por segundo alvo de processamento/apresentação (a produção
    /// nativa do WGC não é controlada por este valor — item 15).
    pub target_fps: u32,
    /// Largura máxima da saída processada.
    pub max_width: u32,
    /// Altura máxima da saída processada.
    pub max_height: u32,
    /// Buffers de aplicação (1..=8; padrão 3, item 24).
    pub max_buffers: usize,
    /// Preservar a proporção original (sempre `true` nesta fase).
    pub preserve_aspect_ratio: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            profile: CaptureProfile::Balanced,
            target_fps: 30,
            max_width: 640,
            max_height: 640,
            max_buffers: DEFAULT_BUFFER_SLOTS,
            preserve_aspect_ratio: true,
        }
    }
}

impl CaptureConfig {
    /// Validação de uma configuração solicitada (item 19): limites do
    /// orçamento antes de qualquer alocação.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=60).contains(&self.target_fps) {
            return Err(format!("target_fps fora do intervalo 1..=60: {}.", self.target_fps));
        }
        if !(64..=1920).contains(&self.max_width) || !(64..=1920).contains(&self.max_height) {
            return Err(format!(
                "dimensões fora do intervalo 64..=1920: {}x{}.",
                self.max_width, self.max_height
            ));
        }
        if self.max_buffers == 0 || self.max_buffers > MAX_BUFFER_SLOTS {
            return Err(format!("max_buffers fora do intervalo 1..={MAX_BUFFER_SLOTS}: {}.", self.max_buffers));
        }
        if !self.preserve_aspect_ratio {
            return Err("preserve_aspect_ratio precisa ser true (sem distorção).".to_string());
        }
        Ok(())
    }
}

/// Limites de um perfil (item 15): FPS alvo e dimensões máximas da saída
/// processada. `Custom` usa a configuração solicitada (limitada pelo
/// orçamento em `CaptureConfig::validate`).
pub fn profile_limits(profile: CaptureProfile) -> (u32, u32, u32) {
    match profile {
        CaptureProfile::Minimal => (10, 320, 320),
        CaptureProfile::Low => (15, 416, 416),
        CaptureProfile::Balanced => (30, 640, 640),
        CaptureProfile::High => (45, 640, 640),
        CaptureProfile::Extreme => (60, 960, 960),
        CaptureProfile::Custom => (30, 640, 640),
    }
}

/// Redimensiona preservando a proporção (item 15): nunca amplia e nunca
/// distorce — o resultado cabe nos limites mantendo a proporção original.
pub fn scale_to_limit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    let scale_w = max_width as f64 / width as f64;
    let scale_h = max_height as f64 / height as f64;
    let scale = scale_w.min(scale_h);
    let out_w = ((width as f64 * scale).round() as u32).max(1);
    let out_h = ((height as f64 * scale).round() as u32).max(1);
    (out_w, out_h)
}

/// Bytes de um quadro BGRA8 (item 14): 4 bytes/pixel, sem contar
/// alinhamento, texturas auxiliares ou outras estruturas.
pub fn frame_buffer_bytes(width: u32, height: u32) -> u64 {
    width as u64 * height as u64 * 4
}

/// Informações de uma sessão de captura (item 11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSessionInfo {
    pub session_id: String,
    pub window_id: String,
    pub window_title: Option<String>,
    pub state: CaptureState,
    pub generation: u64,
    pub started_at: String,
    /// Revisão de geometria da origem no início da sessão.
    pub source_revision: u64,
}

/// Estatísticas operacionais (item 18).
///
/// Todo campo de taxa/latência é `Option`: `None` significa "métrica
/// indisponível" — nunca zero como substituto. Contadores são `u64` e
/// começam em zero (contagem real, não medição).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureStatistics {
    pub capture_fps: Option<f64>,
    pub processing_fps: Option<f64>,
    pub preview_fps: Option<f64>,
    pub dropped_frames: u64,
    pub invalid_frames: u64,
    pub capture_latency_ms: Option<f64>,
    pub processing_latency_ms: Option<f64>,
    /// Idade do último quadro válido recebido.
    pub frame_age_ms: Option<u64>,
    pub buffer_usage: u32,
    pub buffer_capacity: u32,
    pub allocated_memory_bytes: u64,
    pub session_uptime_ms: u64,
    pub reconfigurations: u64,
    /// Janela temporal das médias (ms).
    pub window_ms: u64,
}

impl Default for CaptureStatistics {
    fn default() -> Self {
        Self {
            capture_fps: None,
            processing_fps: None,
            preview_fps: None,
            dropped_frames: 0,
            invalid_frames: 0,
            capture_latency_ms: None,
            processing_latency_ms: None,
            frame_age_ms: None,
            buffer_usage: 0,
            buffer_capacity: DEFAULT_BUFFER_SLOTS as u32,
            allocated_memory_bytes: 0,
            session_uptime_ms: 0,
            reconfigurations: 0,
            window_ms: STATS_WINDOW_MS,
        }
    }
}

/// Capacidades de captura da plataforma (item 19: `capture_get_capabilities`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureCapabilities {
    pub supported: bool,
    pub platform: String,
    /// Motivo da indisponibilidade, quando `supported` é `false`.
    pub reason: Option<String>,
    pub wgc_available: bool,
    pub d3d11_available: bool,
    pub profiles: Vec<CaptureProfile>,
    pub max_buffers: usize,
}

/// Estado do Capture Manager (item 19: `capture_get_status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureStatus {
    pub contract_version: String,
    pub state: CaptureState,
    pub session: Option<CaptureSessionInfo>,
    pub config_requested: CaptureConfig,
    pub config_effective: CaptureConfig,
    pub resource_state: ResourcePressure,
    /// Pausa manual ativa (item 16): nunca é anulada automaticamente.
    pub manual_paused: bool,
    pub revision: u64,
}

/// Uma transição da máquina de estados (item 11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureTransition {
    pub from: Option<CaptureState>,
    pub to: CaptureState,
    pub reason: String,
    pub at: String,
    pub session_id: Option<String>,
    pub revision: u64,
}

/// Diagnóstico do Capture Manager (item 19: `capture_get_diagnostics`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureDiagnostics {
    pub contract_version: String,
    pub status: CaptureStatus,
    pub statistics: CaptureStatistics,
    pub event_history: Vec<CaptureTransition>,
    pub recent_errors: Vec<String>,
    pub resource_state: ResourcePressure,
}

/// Nome de evento Tauri emitido pelo Capture Manager (item 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureEventKind {
    StateChanged,
    StatisticsUpdated,
    ConfigurationChanged,
    SourceLost,
    Error,
    SessionEnded,
}

/// Payload de um evento `capture://*` (item 20).
///
/// Eventos carregam alterações relevantes e métricas agrupadas — nunca
/// pixels (item 19: nenhum quadro completo por evento JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureEventPayload {
    pub event: CaptureEventKind,
    pub revision: u64,
    pub session_id: Option<String>,
    pub state: Option<CaptureState>,
    pub statistics: Option<CaptureStatistics>,
    pub config: Option<CaptureConfig>,
    pub reason: Option<String>,
    pub at: String,
}

/// Quadro de prévia do transporte binário limitado (item 19).
///
/// Servido sob demanda por `capture_get_preview_frame`, já reduzido aos
/// limites de prévia e com proporção preservada. Os bytes são BGRA8 com
/// `row_pitch = width × 4` (sem padding na prévia). Não é fluxo contínuo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub metadata: CaptureFrameMetadata,
    pub width: u32,
    pub height: u32,
    pub row_pitch: u32,
    pub bytes: Vec<u8>,
}

/// Formata um `SystemTime` como RFC 3339 (UTC).
///
/// Implementação própria (sem dependência de `chrono`), igual à de
/// `windows::window_types::format_rfc3339` — duplicada aqui para manter o
/// módulo `capture/` independente do módulo `windows/`.
pub fn format_rfc3339(time: std::time::SystemTime) -> String {
    let secs = time.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let (hh, mm, ss) = (secs_of_day / 3_600, (secs_of_day % 3_600) / 60, secs_of_day % 60);
    format!("{year:04}-{month:02}-{day:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_epoch_is_known() {
        assert_eq!(format_rfc3339(std::time::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn profile_limits_match_spec() {
        // Item 15: FPS alvo e limites de saída por perfil.
        assert_eq!(profile_limits(CaptureProfile::Minimal), (10, 320, 320));
        assert_eq!(profile_limits(CaptureProfile::Low), (15, 416, 416));
        assert_eq!(profile_limits(CaptureProfile::Balanced), (30, 640, 640));
        assert_eq!(profile_limits(CaptureProfile::High), (45, 640, 640));
        assert_eq!(profile_limits(CaptureProfile::Extreme), (60, 960, 960));
    }

    #[test]
    fn scale_to_limit_preserves_aspect_ratio() {
        // Item 15: janela retangular nunca é distorcida para quadrada.
        assert_eq!(scale_to_limit(1280, 720, 640, 640), (640, 360));
        assert_eq!(scale_to_limit(800, 600, 640, 640), (640, 480));
        // Sem ampliação quando já cabe nos limites.
        assert_eq!(scale_to_limit(320, 240, 640, 640), (320, 240));
        assert_eq!(scale_to_limit(0, 720, 640, 640), (0, 0));
    }

    #[test]
    fn frame_buffer_bytes_is_four_bytes_per_pixel() {
        // Item 14: 1280×720 BGRA8 = 3,52 MiB por quadro.
        assert_eq!(frame_buffer_bytes(1280, 720), 3_686_400);
        assert_eq!(frame_buffer_bytes(1280, 720) * 3, 11_059_200);
    }

    #[test]
    fn config_validation_rejects_out_of_budget() {
        let mut config = CaptureConfig::default();
        assert!(config.validate().is_ok());
        config.target_fps = 0;
        assert!(config.validate().is_err());
        config.target_fps = 30;
        config.max_buffers = 0;
        assert!(config.validate().is_err());
        config.max_buffers = 3;
        config.preserve_aspect_ratio = false;
        assert!(config.validate().is_err());
    }

    #[test]
    fn state_machine_rejects_invalid_transitions() {
        // Item 11: sem atalho IDLE → CAPTURING; sem retorno STOPPED → CAPTURING.
        assert!(!can_transition(CaptureState::Idle, CaptureState::Capturing));
        assert!(!can_transition(CaptureState::Stopped, CaptureState::Capturing));
        assert!(!can_transition(CaptureState::Capturing, CaptureState::Idle));
        assert!(can_transition(CaptureState::Capturing, CaptureState::Paused));
        assert!(can_transition(CaptureState::Paused, CaptureState::Capturing));
        assert!(can_transition(CaptureState::Capturing, CaptureState::Error));
        assert!(can_transition(CaptureState::Error, CaptureState::Idle));
    }
}
