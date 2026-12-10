//! Contratos tipados do Overlay — Fase 09 (§6.1, §9–§17, §19–§20).
//!
//! Fonte de verdade dos contratos do overlay; o frontend os espelha com
//! Zod. Todos os contratos usam `snake_case` e métricas indisponíveis são
//! `Option` (`None`), **nunca zero como substituto** — o mesmo padrão da
//! Fase 08. Nenhum contrato carrega pixels: o overlay consome apenas
//! metadados e indicadores autorizados (§13, §23).

use serde::{Deserialize, Serialize};

/// Versão do contrato do overlay (padronizada com a versão do app, 0.9.1).
///
/// Fase 09.1: o contrato muda — `DataFreshness` ganha proveniência por
/// fonte, `OverlaySession` ganha o tipo de sessão (§13.2) e a identidade
/// do processo, e `OverlaySnapshot.capture_state` passa a `Option`
/// (sessão de diagnóstico não carrega estado de captura).
pub const OVERLAY_CONTRACT_VERSION: &str = "0.9.1";

/// Rótulo da única janela overlay (§7.1).
pub const OVERLAY_WINDOW_LABEL: &str = "overlay";

/// Quantidade máxima de janelas overlay simultâneas (§25): uma.
pub const MAX_OVERLAY_WINDOWS: u32 = 1;

/// Margem padrão em pixels lógicos (§11.2, §15).
pub const DEFAULT_MARGIN_PX: i32 = 12;

/// Opacidade padrão dos painéis (§15).
pub const DEFAULT_OPACITY: f64 = 0.90;

/// Opacidade mínima efetiva (legibilidade): valores solicitados entre 0 e
/// esse mínimo são normalizados para cá, nunca para zero (§26).
pub const MIN_EFFECTIVE_OPACITY: f64 = 0.10;

/// Escala visual padrão (§15).
pub const DEFAULT_VISUAL_SCALE: f64 = 1.0;

/// Frequência máxima de atualização por perfil (§16). São tetos, não
/// frequências obrigatórias.
pub const MAX_UPDATE_HZ_EXTREME: f64 = 10.0;

/// Idade (ms) a partir da qual a telemetria de captura é considerada
/// defasada no snapshot (§13, §26).
pub const STALE_FRAME_AGE_MS: u64 = 5_000;

/// Histórico de transições retido no diagnóstico.
pub const MAX_OVERLAY_EVENT_HISTORY: usize = 200;

/// Erros recentes retidos no diagnóstico.
pub const MAX_OVERLAY_RECENT_ERRORS: usize = 20;

/// Estado da máquina de estados do overlay (§9).
///
/// Máquina INDEPENDENTE: o estado do Capture Manager nunca é usado como
/// substituto (§9). `Stopped` é terminal para a sessão (uma sessão
/// encerrada nunca volta); uma nova sessão começa um novo ciclo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OverlayState {
    Unavailable,
    Idle,
    Validating,
    Initializing,
    Visible,
    Interactive,
    Hidden,
    Suspended,
    Repositioning,
    Stopping,
    Stopped,
    Error,
}

impl OverlayState {
    /// Estados em que a janela existe e pode estar visível.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            OverlayState::Visible
                | OverlayState::Interactive
                | OverlayState::Hidden
                | OverlayState::Suspended
                | OverlayState::Repositioning
        )
    }

    /// Estados em que snapshots são emitidos ao frontend (§16, §18).
    pub fn emits_snapshots(self) -> bool {
        matches!(self, OverlayState::Visible | OverlayState::Interactive)
    }
}

/// Modo de funcionamento da interface (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayMode {
    Informative,
    Interactive,
    Compact,
}

impl Default for OverlayMode {
    fn default() -> Self {
        OverlayMode::Informative
    }
}

/// Tema visual (§15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayTheme {
    Dark,
    Light,
}

impl Default for OverlayTheme {
    fn default() -> Self {
        OverlayTheme::Dark
    }
}

/// Âncora da grade 3×3 (§11.2) mais a posição personalizada.
///
/// O Rust armazena âncora + deslocamento relativo à origem da área útil
/// do monitor, nunca só coordenadas absolutas (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    Custom,
}

impl Default for OverlayAnchor {
    fn default() -> Self {
        OverlayAnchor::TopLeft
    }
}

/// Posição configurável do overlay (§11.2): âncora + deslocamento em
/// pixels lógicos relativo à origem da âncora + margem.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OverlayPosition {
    pub anchor: OverlayAnchor,
    /// Deslocamento horizontal em pixels lógicos a partir da âncora.
    pub offset_x: i32,
    /// Deslocamento vertical em pixels lógicos a partir da âncora.
    pub offset_y: i32,
    /// Margem em pixels lógicos (padrão 12).
    pub margin_px: i32,
}

impl Default for OverlayPosition {
    fn default() -> Self {
        Self { anchor: OverlayAnchor::TopLeft, offset_x: 0, offset_y: 0, margin_px: DEFAULT_MARGIN_PX }
    }
}

impl OverlayPosition {
    /// Validação de campos e limites (§19): margem 0..=64, deslocamentos
    /// dentro de ±8192 px lógicos.
    pub fn validate(&self) -> Result<(), String> {
        if !(0..=64).contains(&self.margin_px) {
            return Err(format!("margin_px fora do intervalo 0..=64: {}.", self.margin_px));
        }
        if !(-8192..=8192).contains(&self.offset_x) || !(-8192..=8192).contains(&self.offset_y) {
            return Err(format!(
                "deslocamento fora do intervalo ±8192 px lógicos: ({}, {}).",
                self.offset_x, self.offset_y
            ));
        }
        Ok(())
    }
}

/// Geometria nativa efetiva da janela overlay (§11.1, §12).
///
/// Coordenadas lógicas na tela global (podem ser negativas — monitor à
/// esquerda/acima do principal), com o monitor e a escala DPI aplicados.
/// O Rust é o responsável por esta geometria; o frontend cuida só da
/// disposição visual interna (§12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub monitor_id: Option<String>,
    pub dpi: u32,
    pub scale_factor: f64,
    /// Revisão monotônica: eventos de geometria com revisão menor são
    /// descartados (§10, §26).
    pub geometry_revision: u64,
}

impl Default for OverlayGeometry {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            monitor_id: None,
            dpi: 96,
            scale_factor: 1.0,
            geometry_revision: 0,
        }
    }
}

/// Configuração do overlay (§15). Só preferências visuais são persistidas
/// — **nunca autorização de captura como preferência** (§15, §23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayConfig {
    pub theme: OverlayTheme,
    /// Opacidade dos painéis, 0.0..=1.0 (padrão 0.90; efetiva ≥ 0.10).
    pub opacity: f64,
    pub position: OverlayPosition,
    /// Escala visual, 0.5..=2.0 (padrão 1.0).
    pub visual_scale: f64,
    pub mode: OverlayMode,
    pub capture_panel: bool,
    pub hardware_panel: bool,
    pub resource_panel: bool,
    pub diagnostics_panel: bool,
    /// Animações: "minimal" (padrão) ou "none".
    pub animations: String,
    /// Ativação automática no startup: desabilitada por padrão (§15).
    pub auto_start: bool,
    /// Teto opcional de atualização (Hz) imposto pelo usuário; `None` =
    /// usar o teto do perfil efetivo (§16).
    pub max_update_hz: Option<f64>,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            theme: OverlayTheme::Dark,
            opacity: DEFAULT_OPACITY,
            position: OverlayPosition::default(),
            visual_scale: DEFAULT_VISUAL_SCALE,
            mode: OverlayMode::Informative,
            capture_panel: true,
            hardware_panel: true,
            resource_panel: true,
            diagnostics_panel: false,
            animations: "minimal".to_string(),
            auto_start: false,
            max_update_hz: None,
        }
    }
}

impl OverlayConfig {
    /// Validação de campos e limites (§19, §26). Opacidade fora de
    /// 0.0..=1.0, escala fora de 0.5..=2.0 e `max_update_hz` fora de
    /// 0.5..=10 Hz são rejeitadas; a normalização para o mínimo de
    /// opacidade efetiva acontece na configuração efetiva, não aqui.
    pub fn validate(&self) -> Result<(), String> {
        if !self.opacity.is_finite() || !(0.0..=1.0).contains(&self.opacity) {
            return Err(format!("opacity fora do intervalo 0.0..=1.0: {}.", self.opacity));
        }
        if !self.visual_scale.is_finite() || !(0.5..=2.0).contains(&self.visual_scale) {
            return Err(format!("visual_scale fora do intervalo 0.5..=2.0: {}.", self.visual_scale));
        }
        self.position.validate()?;
        if !matches!(self.animations.as_str(), "minimal" | "none") {
            return Err(format!("animations inválido (minimal | none): {}.", self.animations));
        }
        if let Some(hz) = self.max_update_hz {
            if !hz.is_finite() || !(0.5..=MAX_UPDATE_HZ_EXTREME).contains(&hz) {
                return Err(format!("max_update_hz fora do intervalo 0.5..=10: {hz}."));
            }
        }
        Ok(())
    }

    /// Opacidade efetiva: nunca abaixo do mínimo de legibilidade (§26).
    pub fn effective_opacity(&self) -> f64 {
        self.opacity.max(MIN_EFFECTIVE_OPACITY).min(1.0)
    }
}

/// Sessão do overlay (§10): identidade própria associada à origem
/// autorizada. A sessão nunca é transferida silenciosamente para outra
/// origem — qualquer troca exige nova associação explícita.
///
/// Fase 09.1 (§13.2): o tipo de sessão é explícito. `Diagnostic` não
/// possui captura associada e NUNCA adota uma captura iniciada depois
/// (sem associação implícita); `CaptureBound` exige a identidade da
/// captura e a revalida continuamente — captura encerrada ou trocada
/// encerra o overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlaySessionKind {
    Diagnostic,
    CaptureBound,
}

impl Default for OverlaySessionKind {
    fn default() -> Self {
        OverlaySessionKind::Diagnostic
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlaySession {
    pub session_id: String,
    /// Geração do overlay: invalida operações e eventos anteriores.
    pub generation: u64,
    pub window_id: String,
    pub window_title: Option<String>,
    /// Geração da seleção no momento da associação.
    pub selection_generation: u64,
    /// Tipo de sessão (§13.2): diagnóstico ou vinculado à captura.
    pub kind: OverlaySessionKind,
    /// Horário de criação do processo dono da origem (FILETIME), parte
    /// da identidade: PID reutilizado por outro processo não confirma a
    /// mesma janela (§13.1).
    pub process_start_time: u64,
    /// Captura correspondente (pode ser `None` quando não há captura
    /// ativa — o overlay mostra origem/recursos mesmo sem captura).
    pub capture_session_id: Option<String>,
    pub capture_session_generation: Option<u64>,
    pub geometry_revision: u64,
    pub configuration_revision: u64,
    pub created_at: String,
    pub state: OverlayState,
}

/// Identidade de autorização VIGENTE do overlay (integração da Fase 09):
/// o snapshot leve da sessão ativa, sem pixels — espelho de
/// `ConsumerFrameIdentity` / `vision_get_capture_identity` da Fase 08.6.
/// O frontend revalida a identidade CARREGADA por cada evento
/// (`overlay://*`) contra esta identidade antes de aceitá-lo — eventos em
/// trânsito cuja origem deixou de ser válida são descartados na entrega.
/// `None` sem sessão ativa ou com a autorização vigente revogada; a
/// ausência já significa "não autorizado". Comando só de LEITURA.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayAuthorizationIdentity {
    pub overlay_session_id: String,
    pub generation: u64,
    pub window_id: String,
    pub selection_generation: u64,
    /// Tipo da sessão (§13.2).
    pub kind: OverlaySessionKind,
    pub capture_session_id: Option<String>,
    pub capture_session_generation: Option<u64>,
    pub authorized: bool,
}

/// Capacidades do overlay (§19: `overlay_get_capabilities`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayCapabilities {
    pub supported: bool,
    pub platform: String,
    pub reason: Option<String>,
    pub modes: Vec<OverlayMode>,
    pub max_windows: u32,
    pub max_update_hz: f64,
}

/// Estado consultável do overlay (§19: `overlay_get_status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayStatus {
    pub contract_version: String,
    pub state: OverlayState,
    pub session: Option<OverlaySession>,
    pub config_requested: OverlayConfig,
    pub config_effective: OverlayConfig,
    /// Pressão operacional vigente (§17.1).
    pub resource_pressure: String,
    /// Telemetria de recursos indisponível/defasada (§17.1).
    pub telemetry_unavailable: bool,
    /// Ocultação manual ativa: a recuperação de recursos NÃO restaura a
    /// interface sozinha (§17.1).
    pub manual_hidden: bool,
    pub revision: u64,
}

/// Disponibilidade da origem autorizada no snapshot (§13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OverlaySourceStatus {
    Available,
    Minimized,
    Hidden,
    Unavailable,
    Lost,
    NotSelected,
}

/// Métricas de hardware (§13, §14.2). Tudo `Option`: métrica
/// indisponível é `None` e o frontend apresenta N/D — nunca 0%.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HardwareMetricsSnapshot {
    pub cpu_percent: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub ram_used_mb: Option<f64>,
    pub ram_total_mb: Option<f64>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub temperature_celsius: Option<f64>,
    pub cpu_name: Option<String>,
    pub gpu_name: Option<String>,
}

/// Métricas da captura (§13, §14.1). Tudo `Option` quando taxa/latência.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureMetricsSnapshot {
    pub capture_fps: Option<f64>,
    pub processing_fps: Option<f64>,
    pub preview_fps: Option<f64>,
    pub capture_latency_ms: Option<f64>,
    pub processing_latency_ms: Option<f64>,
    pub frame_age_ms: Option<u64>,
    pub buffer_usage: u32,
    pub buffer_capacity: u32,
    pub dropped_frames: u64,
    pub requested_profile: Option<String>,
    pub effective_profile: Option<String>,
    /// Captura pausada: os painéis de captura são ocultados ou indicam
    /// pausa (§10.1).
    pub paused: bool,
}

/// Atualidade de UM conjunto de métricas (§17, Fase 09.1).
///
/// Cada fonte possui proveniência, idade e disponibilidade
/// independentes: uma leitura local de RAM nunca comprova que o backend
/// está conectado, nem que a GPU, a VRAM ou a captura estão atuais.
/// `source`: "bridge-cache" (telemetria do backend Python), "native"
/// (coleta nativa do Windows), "capture-manager", "resource-engine",
/// "mock" (testes) ou "none" (sem dados). `age_ms`: `None` quando a
/// idade não é conhecida (nunca inventada).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricFreshness {
    pub source: String,
    pub available: bool,
    pub stale: bool,
    pub age_ms: Option<u64>,
}

impl MetricFreshness {
    /// Dado atual, com idade conhecida quando houver.
    pub fn fresh(source: &str, age_ms: Option<u64>) -> Self {
        Self { source: source.to_string(), available: true, stale: false, age_ms }
    }

    /// Fonte sem dados: indisponível e defasada.
    pub fn unavailable(source: &str) -> Self {
        Self { source: source.to_string(), available: false, stale: true, age_ms: None }
    }

    /// Fonte não associada a esta sessão (ex.: captura numa sessão de
    /// diagnóstico): sem dados, mas NÃO defasada — a ausência é
    /// esperada, não uma falha.
    pub fn not_applicable(source: &str) -> Self {
        Self { source: source.to_string(), available: false, stale: false, age_ms: None }
    }
}

/// Atualidade dos dados do snapshot (§13, §14.4).
///
/// Fase 09.1 (§17): além dos agregados legados (`telemetry_available`,
/// `stale`), cada conjunto de métricas carrega sua própria
/// proveniência/idade/disponibilidade em `hardware`, `capture` e
/// `resource`. Os agregados passam a derivar SÓ do canal do backend
/// (Resource Engine): `telemetry_available` é verdadeiro apenas quando
/// o backend está conectado e a telemetria não está indisponível — uma
/// leitura local de RAM não o comprova.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataFreshness {
    pub telemetry_available: bool,
    pub capture_frame_age_ms: Option<u64>,
    /// `true` quando a telemetria está indisponível ou o quadro mais
    /// recente está defasado (§26).
    pub stale: bool,
    /// Hardware (CPU/RAM/GPU/VRAM): proveniência "bridge-cache",
    /// "native" ou "mock".
    pub hardware: MetricFreshness,
    /// Captura: só associada quando a sessão é `CaptureBound` e a
    /// captura vigente é a vinculada; sessão de diagnóstico tem
    /// `not_applicable`.
    pub capture: MetricFreshness,
    /// Resource Engine / backend Python: disponibilidade do canal, não
    /// de leitura local.
    pub resource: MetricFreshness,
}

/// Snapshot agregado (§13). Somente metadados e indicadores autorizados —
/// sem pixels.
///
/// Fase 09.1 (§13.2): `capture_state` é `None` quando a sessão não está
/// vinculada a uma captura (diagnóstico) ou a captura vinculada não é a
/// vigente — nunca o estado de uma captura de outra origem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlaySnapshot {
    pub session_id: String,
    pub generation: u64,
    /// Sequência monotônica do snapshot (ordenação).
    pub sequence: u64,
    pub timestamp: String,
    pub source_status: OverlaySourceStatus,
    pub capture_state: Option<String>,
    pub resource_pressure: String,
    pub hardware: HardwareMetricsSnapshot,
    pub capture: CaptureMetricsSnapshot,
    pub freshness: DataFreshness,
    pub warnings: Vec<String>,
    /// Frequência efetiva de atualização (Hz) aplicada a este snapshot.
    pub effective_update_hz: f64,
}

/// Uma transição da máquina de estados (§9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayTransition {
    pub from: Option<OverlayState>,
    pub to: OverlayState,
    pub reason: String,
    pub at: String,
    pub session_id: Option<String>,
    pub revision: u64,
}

/// Diagnóstico do overlay (§19: `overlay_get_diagnostics`; §14.4).
///
/// Detalhes completos dos erros permanecem na janela principal; aqui vão
/// só indicadores essenciais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayDiagnostics {
    pub contract_version: String,
    pub status: OverlayStatus,
    /// Idade do snapshot mais recente (ms); `None` = nenhum snapshot.
    pub snapshot_age_ms: Option<u64>,
    pub snapshots_emitted: u64,
    pub snapshots_coalesced: u64,
    /// Snapshots CONSTRUÍDOS (Fase 09.2, §11): construídos ≠ emitidos —
    /// a dedução semântica pode emitir menos que a frequência
    /// configurada (2 Hz configurados não significam 2 snapshots
    /// emitidos por segundo).
    pub snapshots_built: u64,
    /// Consultas servidas pelo cache autorizado (Fase 09.2, §10.2/§11).
    pub cache_hits: u64,
    /// Leituras nativas de hardware realizadas (Fase 09.2, §11).
    pub native_hardware_reads: u64,
    /// Snapshots rejeitados (identidade/autorização inválida — Fase 09.2, §11).
    pub rejected_snapshots: u64,
    /// Verificações de autorização realizadas (Fase 09.2, §11).
    pub authorization_checks: u64,
    /// Taxa de atualização CONFIGURADA (teto efetivo — perfil ×
    /// configuração × política) em Hz (Fase 09.2, §11).
    pub configured_update_hz: f64,
    /// Taxa de atualização OBSERVADA (snapshots emitidos / tempo desde
    /// a primeira emissão) em Hz; `0.0` sem emissões (Fase 09.2, §11).
    pub observed_update_hz: f64,
    pub events_discarded: u64,
    pub restarts: u64,
    pub window_created: bool,
    pub backend_connected: bool,
    pub telemetry_unavailable: bool,
    pub current_monitor_id: Option<String>,
    pub dpi: u32,
    pub scale_factor: f64,
    pub effective_update_hz: f64,
    pub consumer: OverlayConsumerRegistration,
    /// Última posição aplicada foi validada contra a posição real da
    /// janela (§11, Fase 09.1): `false` quando nenhuma validação ocorreu
    /// ainda ou a última divergiu do solicitado.
    pub geometry_validated: bool,
    /// Estado do encerramento (§19, Fase 09.1): "running" | "stopping" |
    /// "stopped" | "stop_timeout" | "stop_failed". "stop_timeout" mantém
    /// o handle da thread de fundo para nova tentativa — nunca é
    /// registrado como limpo.
    pub shutdown_state: String,
    /// Quantas vezes o join da thread de fundo atingiu o timeout.
    pub shutdown_timeouts: u64,
    pub last_error: Option<String>,
    pub event_history: Vec<OverlayTransition>,
    pub recent_errors: Vec<String>,
}

/// Registro do overlay como consumidor do Resource Management Engine
/// (§17). Não existe registro tipado de consumidores no lado Rust: o
/// registro canônico vive no backend Python e chega ao Rust como
/// `ConsumerModuleEntry` desserializada (`backend_bridge.rs`); este
/// registro local espelha a inscrição do overlay e é o que o diagnóstico
/// expõe. A concessão (RAM/VRAM) é informada pelo canal de estado de
/// recursos já usado pelo Capture Manager (`capture_apply_resource_state`
/// / `capture_set_resource_budget`) — ver `overlay_resource.rs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayConsumerRegistration {
    pub consumer_id: String,
    pub priority: String,
    pub state: String,
    pub requested_ram_bytes: u64,
    pub granted_ram_bytes: Option<u64>,
    pub requested_vram_bytes: Option<u64>,
    pub granted_vram_bytes: Option<u64>,
    /// Estado da concessão conhecida: "UNKNOWN" | "NEGOTIATED" |
    /// "LOCAL_FALLBACK" (Fase 09.2, §7.2/§8.2) — um limite local nunca
    /// pode ser apresentado como concessão real do backend.
    pub grant_state: String,
}

/// Payload de um evento `overlay://*` (§20).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayEventPayload {
    pub event: OverlayEventKind,
    pub session_id: Option<String>,
    pub generation: Option<u64>,
    pub revision: u64,
    pub state: Option<OverlayState>,
    pub at: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub detail: serde_json::Value,
}

/// Eventos do overlay (§20). Eventos de segurança (`authorization-revoked`,
/// `session-ended`, `error`) nunca são descartados por agrupamento de
/// métricas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayEventKind {
    StateChanged,
    SnapshotUpdated,
    GeometryChanged,
    ConfigurationChanged,
    AuthorizationRevoked,
    ResourceConstrained,
    SessionEnded,
    Error,
}

/// Nome de evento Tauri de um `OverlayEventKind` (§20).
pub fn overlay_event_name(kind: OverlayEventKind) -> &'static str {
    match kind {
        OverlayEventKind::StateChanged => "overlay://state-changed",
        OverlayEventKind::SnapshotUpdated => "overlay://snapshot-updated",
        OverlayEventKind::GeometryChanged => "overlay://geometry-changed",
        OverlayEventKind::ConfigurationChanged => "overlay://configuration-changed",
        OverlayEventKind::AuthorizationRevoked => "overlay://authorization-revoked",
        OverlayEventKind::ResourceConstrained => "overlay://resource-constrained",
        OverlayEventKind::SessionEnded => "overlay://session-ended",
        OverlayEventKind::Error => "overlay://error",
    }
}

impl OverlayEventKind {
    /// Eventos de segurança: emissão imediata, sem coalescência (§20).
    pub fn is_security_event(self) -> bool {
        matches!(
            self,
            OverlayEventKind::AuthorizationRevoked
                | OverlayEventKind::SessionEnded
                | OverlayEventKind::Error
        )
    }
}

/// Evento de origem observado pelo overlay (§10.1). A detecção vem da
/// revalidação periódica da origem (mesmo padrão de reconciliação do
/// Capture Manager) e das notificações explícitas do IPC; nenhum evento
/// atrasado de sessão encerrada reaparece a janela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlaySourceEvent {
    SelectionRemoved,
    SourceClosed,
    SourceIdentityChanged,
    SourceMinimized,
    SourceRestored,
    CapturePaused,
    CaptureResumed,
    CaptureEnded,
    AuthorizationRevoked,
    GeometryChanged,
    MonitorChanged,
}
