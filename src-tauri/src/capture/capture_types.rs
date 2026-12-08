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

/// Versão do contrato de captura (padronizada com a versão do app, 0.8.6).
pub const CAPTURE_CONTRACT_VERSION: &str = "0.8.6";

/// Buffers de aplicação por padrão (item 24: até 3 por padrão).
pub const DEFAULT_BUFFER_SLOTS: usize = 3;

/// Teto de buffers configuráveis (item 13: memória limitada).
pub const MAX_BUFFER_SLOTS: usize = 8;

/// Prévia visual: dimensões máximas do transporte binário limitado
/// (item 19). A prévia é reduzida (sem distorção — proporção preservada)
/// e servida sob demanda, nunca como fluxo contínuo de quadros completos.
///
/// Fase 08.1 (item 8 + pedido do Miguel): a prévia de 320×180 borrava o
/// texto da janela capturada. O teto sobe para 640×360 — a mesma
/// proporção da prévia 640×344 vista no print do Windows — com redução
/// por média de área (preserva texto e detalhes) em vez de amostragem de
/// um único pixel por posição.
pub const PREVIEW_MAX_WIDTH: u32 = 640;
pub const PREVIEW_MAX_HEIGHT: u32 = 360;

/// Teto de bytes de uma prévia (640 × 360 BGRA8).
pub const MAX_PREVIEW_BYTES: usize = (PREVIEW_MAX_WIDTH as usize) * (PREVIEW_MAX_HEIGHT as usize) * 4;

/// Orçamento total de uma sessão de captura (Fase 08.1, item 12):
/// quadro nativo + textura de staging + buffers processados + prévia.
/// Uma sessão cujo custo estimado exceda este teto é recusada antes de
/// qualquer alocação (`ResourceExhausted`).
pub const MAX_CAPTURE_BYTES: u64 = 256 * 1024 * 1024;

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
        // Fase 08.1 (item 9): redimensionamento durante a pausa reconfigura
        // o frame pool ANTES da retomada — Paused ↔ Reconfiguring existe.
        (Paused, Reconfiguring) | (Reconfiguring, Paused) => true,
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
///
/// Fase 08.1 (item 11): o contrato aceita TODOS os estados do motor —
/// incluindo `INITIALIZING`, `PAUSED` e `ERROR`, que antes eram
/// rejeitados. `INITIALIZING` e `PAUSED` não suspendem a captura por si
/// (o motor está iniciando ou pausou cargas opcionais P3/P4; a captura é
/// P2); `ERROR` é tratado com a política conservadora (como `CRITICAL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResourcePressure {
    Normal,
    Constrained,
    Degraded,
    Critical,
    Recovering,
    Initializing,
    Paused,
    Error,
}

impl ResourcePressure {
    /// Converte o estado operacional do backend (`NORMAL`, `CONSTRAINED`,
    /// `DEGRADED`, `CRITICAL`, `RECOVERING`, `INITIALIZING`, `PAUSED`,
    /// `ERROR`) — qualquer outro valor é rejeitado pelo chamador, nunca
    /// presumido como `NORMAL`.
    pub fn from_operational_state(value: &str) -> Option<Self> {
        match value {
            "NORMAL" => Some(ResourcePressure::Normal),
            "CONSTRAINED" => Some(ResourcePressure::Constrained),
            "DEGRADED" => Some(ResourcePressure::Degraded),
            "CRITICAL" => Some(ResourcePressure::Critical),
            "RECOVERING" => Some(ResourcePressure::Recovering),
            "INITIALIZING" => Some(ResourcePressure::Initializing),
            "PAUSED" => Some(ResourcePressure::Paused),
            "ERROR" => Some(ResourcePressure::Error),
            _ => None,
        }
    }

    /// Estados que suspendem a captura com política conservadora.
    pub fn suspends_capture(self) -> bool {
        matches!(self, ResourcePressure::Critical | ResourcePressure::Error)
    }
}

/// Disponibilidade da telemetria de recursos (Fase 08.4, item 8).
///
/// Tri-state — a ausência de dados NUNCA é tratada como disponibilidade
/// confirmada nem como normalidade confirmada:
/// - `Unknown`: nenhuma telemetria foi confirmada ainda (estado inicial
///   do manager — a política conservadora vale até a primeira
///   confirmação do frontend/backend).
/// - `Available`: telemetria fresca confirmada (o estado operacional
///   registrado é confiável).
/// - `Unavailable`: o backend avisou que está sem telemetria fresca
///   (modo degradado — limites conservadores, sem bloqueio).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetryAvailability {
    Unknown,
    Available,
    Unavailable,
}

/// Motivo de suspensão de uma sessão (Fase 08.1, item 6).
///
/// Uma sessão pode ter VÁRIOS motivos simultâneos; a retomada só ocorre
/// quando NENHUM motivo permanece. Cada motivo tem sua própria condição
/// de liberação — a pausa manual só é liberada por ação explícita do
/// usuário, a pressão crítica só pela recuperação autorizada do Resource
/// Engine, e assim por diante. A suspensão automática de um motivo NUNCA
/// anula outro motivo (ex.: a recuperação de recursos não libera uma
/// pausa manual feita durante a recuperação).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SuspensionReason {
    /// Pausa solicitada pelo usuário (só ação explícita do usuário libera).
    ManualPause,
    /// Janela minimizada (restauração + revalidação liberam).
    WindowMinimized,
    /// Janela oculta/indisponível (disponibilidade confirmada libera).
    WindowUnavailable,
    /// Pressão crítica de recursos (recuperação autorizada pelo Resource
    /// Engine libera).
    CriticalPressure,
    /// Backend desconectado (reconexão + telemetria válida liberam).
    BackendUnavailable,
    /// Autorização revogada (nova autorização explícita libera — na
    /// prática, a sessão é encerrada; o motivo fica registrado).
    AuthorizationRevoked,
    /// Falha do dispositivo gráfico (recuperação controlada ou nova sessão).
    DeviceFailure,
    /// Falha de reconfiguração do frame pool (nova tentativa com sucesso).
    ReconfigureFailed,
    /// Orçamento concedido pelo Resource Management Engine insuficiente
    /// para a configuração pedida (Fase 08.3, item 10): a sessão é
    /// suspensa até o orçamento aumentar ou a configuração ser reduzida.
    BudgetExceeded,
}

impl SuspensionReason {
    pub fn label(self) -> &'static str {
        match self {
            SuspensionReason::ManualPause => "pausa manual",
            SuspensionReason::WindowMinimized => "janela minimizada",
            SuspensionReason::WindowUnavailable => "janela indisponível",
            SuspensionReason::CriticalPressure => "pressão crítica de recursos",
            SuspensionReason::BackendUnavailable => "backend indisponível",
            SuspensionReason::AuthorizationRevoked => "autorização revogada",
            SuspensionReason::DeviceFailure => "falha do dispositivo gráfico",
            SuspensionReason::ReconfigureFailed => "falha de reconfiguração",
            SuspensionReason::BudgetExceeded => "orçamento concedido insuficiente",
        }
    }
}

/// Orçamento de recursos CONCEDIDO pelo Resource Management Engine
/// (Fase 08.3, item 10; identidade Fase 08.4, item 7.2; Fase 08.5,
/// itens 6 e 7).
///
/// É o limite DINÂMICO que o Capture Manager deve respeitar na admissão
/// — diferente do teto global de segurança `MAX_CAPTURE_BYTES`, que
/// continua valendo como limite absoluto. `None` significa "desconhecido
/// / sem concessão informada": a VRAM desconhecida NUNCA é tratada como
/// zero (o frontend hoje informa VRAM zero porque não a mede) — sem
/// concessão conhecida, só o teto global limita a admissão, e a
/// validação daquele recurso fica registrada como não realizada.
///
/// Fase 08.4 (item 7.2): a concessão carrega a IDENTIDADE da sessão
/// beneficiada e uma revisão monotônica, para que respostas antigas não
/// sejam aplicadas à sessão errada:
/// - `session_id` / `session_generation`: a sessão de captura
///   beneficiada (a concessão só vale para ela).
/// - `budget_revision`: ordena concessões da mesma sessão — uma revisão
///   menor ou igual à última aplicada é obsoleta e descartada.
/// - `backend_session_id`: o motor (sessão do backend) que concedeu os
///   recursos — registrado para diagnóstico; a ordenação e o descarte
///   usam sessão + revisão, não o motor.
/// - Identidade AUSENTE = chamada legada: aplica-se apenas quando não
///   há conflito com uma concessão identificada já aplicada à sessão
///   ativa (nunca sobrescreve uma concessão identificada).
///
/// Fase 08.5 (item 6): `backend_session_id` passa a PARTICIPAR da
/// validação (`check_grant_identity`): quando a instância do backend
/// muda, a nova instância é validada e a ordenação por revisão
/// REINICIA (a sequência de revisões recomeça a cada reinício do
/// backend — comparar só a revisão descartaria a concessão nova).
/// Uma concessão sem `backend_session_id` NÃO prova troca de instância:
/// a ordenação por revisão continua valendo (comportamento conservador).
///
/// Fase 08.5 (item 7): `admission_id` vincula a concessão PRÉ-SESSÃO
/// a UMA tentativa única de admissão (a negociação antes de
/// `capture_start`, quando ainda não existe sessão). A concessão fica
/// pendente até a sessão ser criada (a reserva é transferida para ela)
/// ou o início ser cancelado (a reserva é invalidada). Uma concessão
/// com `admission_id` nunca é aplicada diretamente a uma sessão ativa
/// — ela pertence à tentativa, não à sessão.
///
/// A struct não é mais `Copy` (carrega `String`s de identidade).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResourceBudget {
    /// RAM concedida em bytes (`None` = desconhecida).
    pub ram_bytes: Option<u64>,
    /// VRAM concedida em bytes (`None` = desconhecida, nunca zero).
    pub vram_bytes: Option<u64>,
    /// Sessão de captura beneficiada (`None` = concessão legada, sem
    /// identidade).
    pub session_id: Option<String>,
    /// Geração da sessão beneficiada (`None` = não informada).
    pub session_generation: Option<u64>,
    /// Revisão monotônica da concessão (`None` = não informada; sem
    /// ordenação por revisão).
    pub budget_revision: Option<u64>,
    /// Sessão do backend que concedeu os recursos (`None` = não
    /// informada). Fase 08.5 (item 6): participa da validação — a
    /// troca de instância reinicia a ordenação por revisão.
    pub backend_session_id: Option<String>,
    /// Tentativa única de admissão a que a concessão pré-sessão está
    /// vinculada (Fase 08.5, item 7; `None` = concessão de sessão
    /// ativa ou legada, sem vínculo de tentativa).
    pub admission_id: Option<String>,
}

impl ResourceBudget {
    /// Sem concessão conhecida: só o teto global de segurança limita.
    pub fn unknown() -> Self {
        Self { ram_bytes: None, vram_bytes: None, session_id: None, session_generation: None, budget_revision: None, backend_session_id: None, admission_id: None }
    }

    /// `true` quando a concessão carrega identidade de sessão.
    pub fn is_identified(&self) -> bool {
        self.session_id.is_some()
    }

    /// `true` quando a concessão NÃO tem identidade (legada) ou quando
    /// a identidade corresponde à sessão informada (Fase 08.4,
    /// item 7.2). `false` = concessão de outra sessão (ou de outra
    /// geração da mesma sessão) — deve ser descartada.
    pub fn matches_session(&self, session_id: &str, session_generation: u64) -> bool {
        match &self.session_id {
            None => true,
            Some(id) => {
                if id != session_id {
                    return false;
                }
                match self.session_generation {
                    None => true,
                    Some(generation) => generation == session_generation,
                }
            }
        }
    }
}

/// Custo estimado de uma sessão de captura, com RAM e VRAM separadas
/// (Fase 08.3, item 10; Fase 08.5, item 8).
///
/// - RAM (CPU): buffers processados + prévia + VETOR DE PIXELS NATIVOS
///   na CPU (o WGC copia a textura nativa para um vetor de memória
///   antes do processamento — esse vetor também é RAM).
/// - RAM DE PICO (`ram_peak_bytes`): RAM + margem para alocações
///   temporárias e picos durante transferências e redimensionamentos
///   (ver `TRANSIENT_PEAK_NATIVE_FRAMES`). É o valor usado na admissão
///   (`check_budget`) — a admissão nunca admite um custo cujo pico
///   exceda o orçamento concedido.
/// - VRAM (GPU): frame pool do provedor (2 buffers nativos) + textura
///   de staging (1 quadro nativo).
///
/// Exemplo do PDF (Fase 08.5, item 8) — nativa 1920×1080, processada
/// 640×360, 3 buffers: frame pool 15,82 MiB; staging 7,91 MiB; vetor
/// de pixels nativos 7,91 MiB; buffers processados 2,64 MiB; prévia
/// 0,88 MiB; RAM 11,43 MiB; total 35,16 MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionCostEstimate {
    /// RAM estimada (buffers processados + prévia + vetor de pixels
    /// nativos na CPU).
    pub ram_bytes: u64,
    /// RAM estimada de PICO (RAM + margem transitória): o valor
    /// comparado ao orçamento concedido na admissão.
    pub ram_peak_bytes: u64,
    /// VRAM estimada (frame pool + staging).
    pub vram_bytes: u64,
    /// Bytes do frame pool do provedor (2 quadros nativos).
    pub frame_pool_bytes: u64,
    /// Bytes da textura de staging (1 quadro nativo).
    pub staging_bytes: u64,
    /// Bytes do vetor de pixels nativos na CPU (1 quadro nativo —
    /// cópia GPU→CPU do WGC antes do processamento).
    pub native_pixel_vector_bytes: u64,
    /// Margem para alocações temporárias e picos durante transferências
    /// e redimensionamentos (ver `TRANSIENT_PEAK_NATIVE_FRAMES`).
    pub transient_peak_bytes: u64,
    /// Bytes dos buffers processados (`max_buffers` × quadro processado).
    pub processed_buffers_bytes: u64,
    /// Bytes da prévia (`MAX_PREVIEW_BYTES`).
    pub preview_bytes: u64,
}

impl SessionCostEstimate {
    /// Custo total (RAM + VRAM) — só para diagnóstico; a admissão
    /// compara RAM e VRAM separadamente contra o orçamento concedido.
    pub fn total_bytes(&self) -> u64 {
        self.ram_bytes.saturating_add(self.vram_bytes)
    }

    /// Custo total de PICO (RAM de pico + VRAM) — só para diagnóstico.
    pub fn total_peak_bytes(&self) -> u64 {
        self.ram_peak_bytes.saturating_add(self.vram_bytes)
    }
}

/// Margem de pico transitório na estimativa de admissão (Fase 08.5,
/// item 8): quantos quadros nativos extras a RAM de pico reserva para
/// alocações temporárias e picos durante transferências e
/// redimensionamentos.
///
/// O valor é uma MARGEM EXPLÍCITA DE POLÍTICA, não uma medição real:
/// durante um redimensionamento, o vetor de pixels nativos antigo e o
/// novo podem coexistir transitoriamente (a cópia GPU→CPU do quadro
/// anterior ainda está viva quando a do novo começa), e a transferência
/// GPU→CPU retém um quadro nativo por vez. Reserva-se 1 quadro nativo
/// extra para cobrir esse pico — nunca se admite uma sessão cujo pico
/// estimado exceda o orçamento, mesmo que o custo em regime caiba nele.
/// Nenhum número de desempenho real é afirmado aqui: a margem é
/// conservadora por construção, não medida.
pub const TRANSIENT_PEAK_NATIVE_FRAMES: u64 = 1;

/// Resultado EXPLÍCITO da aplicação de uma concessão de orçamento
/// (Fase 08.5, item 6).
///
/// O comando IPC `capture_set_resource_budget` NUNCA mais devolve
/// sucesso genérico quando descarta uma concessão: o frontend SÓ
/// registra aplicação quando `outcome` é `applied`. Os valores
/// serializam em `snake_case` (`applied` / `discarded` / `rejected`),
/// conforme o contrato do frontend (`BudgetApplicationResultSchema`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantOutcomeKind {
    /// Concessão aceita: aplicada à sessão ativa ou vinculada à
    /// admissão pendente (pré-sessão).
    Applied,
    /// Concessão descartada: obsoleta (revisão antiga, sessão ou
    /// geração errada, backend anterior) — o orçamento anterior é
    /// mantido e `reason` explica o motivo.
    Discarded,
    /// Concessão recusada: não pode ser aceita em nenhuma forma
    /// (ex.: vinculada a uma tentativa de admissão desconhecida ou já
    /// invalidada) — nada foi armazenado.
    Rejected,
}

/// Resposta do comando de concessão de orçamento (Fase 08.5, item 6):
/// o resultado explícito MAIS o estado atual, para o frontend decidir
/// sem presumir aplicação a partir da conclusão do IPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrantOutcome {
    pub outcome: GrantOutcomeKind,
    pub status: CaptureStatus,
    pub reason: Option<String>,
}

/// Tentativa única de admissão pré-sessão (Fase 08.5, item 7).
///
/// Criada pela negociação antes de `capture_start`: a solicitação de
/// captura autorizada gera um Admission ID, a concessão negociada é
/// vinculada a ele, e a sessão criada a seguir herda a reserva — ou,
/// cancelado o início, a reserva é invalidada. `ram_bytes` /
/// `vram_bytes` são o custo estimado da configuração SOLICITADA nas
/// dimensões nativas da origem (o dado de entrada da negociação).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdmissionInfo {
    pub admission_id: String,
    pub window_id: String,
    pub requested: CaptureConfig,
    pub ram_bytes: u64,
    pub vram_bytes: u64,
}

/// Identidade LEVE do quadro mais recente para um consumidor
/// (Fase 08.6, item 8 — interface do Vision Manager).
///
/// É a identidade SEM pixels: o consumidor (Vision Manager) valida a
/// identidade do quadro que já tem em mãos sem clonar outro quadro
/// inteiro só para verificar se ele ainda é o vigente. Os campos são
/// os da sessão ativa + o quadro mais recente retido no buffer:
/// - `capture_session_id` / `session_generation`: a sessão que produziu
///   o quadro;
/// - `processed_generation`: a geração do pipeline de processamento
///   (resolução de saída) do quadro — uma mudança só na resolução de
///   saída invalida o quadro anterior sem recriar o frame pool;
/// - `frame_sequence`: a sequência do quadro mais recente retido;
/// - `authorized`: a autorização VIGENTE segundo o portão central
///   (`authorize_frame_delivery`): `true` só quando a sessão está em
///   CAPTURING, sem revogação e com a seleção ainda válida. Uma
///   identidade com `authorized: false` continua identificando o
///   quadro — para que o consumidor invalide resultados pendentes —
///   mas nenhum resultado derivado dela pode ser publicado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsumerFrameIdentity {
    pub capture_session_id: String,
    pub session_generation: u64,
    pub processed_generation: u64,
    pub frame_sequence: u64,
    pub authorized: bool,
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
    ///
    /// Fase 08.1 (item 13): o WGC não expõe o timestamp de produção
    /// nativa (T0), então esta latência NÃO é observável e permanece
    /// `None` — nunca zero como substituto. A latência observável da
    /// transferência GPU→CPU é `transfer_latency_ms`.
    pub capture_latency_ms: Option<f64>,
    /// Latência da chamada ao provedor (leitura da textura GPU→CPU, T1→T2).
    pub transfer_latency_ms: Option<f64>,
    /// Quadros recebidos do provedor nesta sessão (contagem real).
    pub received_frames: u64,
    /// Quadros apresentados na prévia nesta sessão (contagem real).
    pub presented_frames: u64,
    pub geometry_revision: u64,
    pub availability: FrameAvailability,
}

/// Configuração de captura (item 15).
///
/// As resoluções são LIMITES da saída processada, não garantia de captura
/// nativa nessas dimensões; a proporção original é sempre preservada
/// (`preserve_aspect_ratio`), sem distorção de janela retangular para
/// imagem quadrada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    checked_frame_buffer_bytes(width, height).unwrap_or(u64::MAX)
}

pub fn checked_frame_buffer_bytes(width: u32, height: u32) -> Option<u64> {
    (width as u64).checked_mul(height as u64)?.checked_mul(4)
}

/// Redução por média de área (Fase 08.1 — nitidez da prévia).
///
/// Cada pixel de saída é a média de TODOS os pixels de origem do bloco
/// correspondente (não a amostragem de um único pixel, que borra e cria
/// aliasing em texto e detalhes). Lê cada linha pelo `row_pitch` real da
/// origem. A saída tem `row_pitch = dst_w × 4` (sem padding). Preserva a
/// proporção quando combinada com `scale_to_limit` — o chamador calcula
/// as dimensões de destino.
///
/// Retorna `None` quando as dimensões são inválidas ou a origem não tem
/// bytes suficientes para o `row_pitch` declarado.
pub fn downscale_area_average(
    src_width: u32,
    src_height: u32,
    src_row_pitch: u32,
    src_bytes: &[u8],
    dst_width: u32,
    dst_height: u32,
) -> Option<Vec<u8>> {
    if src_width == 0 || src_height == 0 || dst_width == 0 || dst_height == 0 {
        return None;
    }
    if (src_row_pitch as u64) < (src_width as u64) * 4 {
        return None;
    }
    let needed = (src_row_pitch as u64).checked_mul(src_height as u64)?;
    if (src_bytes.len() as u64) < needed {
        return None;
    }
    let src_w = src_width as usize;
    let src_h = src_height as usize;
    let dst_w = dst_width as usize;
    let dst_h = dst_height as usize;
    let pitch = src_row_pitch as usize;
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
                    if idx + 3 < src_bytes.len() {
                        b_sum += src_bytes[idx] as u32;
                        g_sum += src_bytes[idx + 1] as u32;
                        r_sum += src_bytes[idx + 2] as u32;
                        a_sum += src_bytes[idx + 3] as u32;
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
    Some(out)
}

/// Estima o custo de memória de uma sessão de captura (Fase 08.1,
/// item 12; Fase 08.5, item 8): quadro nativo + textura de staging
/// (mesmo tamanho) + VETOR DE PIXELS NATIVOS na CPU (a cópia GPU→CPU
/// do WGC antes do processamento) + buffers processados + prévia.
/// Retorna `None` em overflow (a sessão é recusada) ou quando o total
/// excede `MAX_CAPTURE_BYTES`.
pub fn estimate_session_bytes(source_width: u32, source_height: u32, effective: &CaptureConfig) -> Option<u64> {
    let native = frame_buffer_bytes(source_width, source_height);
    let staging = native;
    // Fase 08.5 (item 8): o vetor de pixels nativos na CPU também é
    // consumo de RAM — entra no total, como na estimativa separada.
    let native_vector = native;
    let (out_w, out_h) = scale_to_limit(source_width, source_height, effective.max_width, effective.max_height);
    let processed_frame = checked_frame_buffer_bytes(out_w, out_h)?;
    let processed = (effective.max_buffers as u64).checked_mul(processed_frame)?;
    let total = native
        .checked_add(staging)?
        .checked_add(native_vector)?
        .checked_add(processed)?
        .checked_add(MAX_PREVIEW_BYTES as u64)?;
    if total > MAX_CAPTURE_BYTES {
        None
    } else {
        Some(total)
    }
}

/// Estima o custo de uma sessão com RAM e VRAM SEPARADAS (Fase 08.3,
/// item 10; Fase 08.5, item 8), para validação contra o orçamento
/// CONCEDIDO pelo Resource Management Engine (não só contra o teto global).
///
/// Matemática com checagem de overflow (como `estimate_session_bytes`):
/// retorna `None` quando qualquer multiplicação/soma estoura `u64`.
/// O teto global (`MAX_CAPTURE_BYTES`) NÃO é aplicado aqui — a admissão
/// continua verificando-o separadamente com `estimate_session_bytes`.
///
/// Fase 08.5 (item 8): a RAM inclui o VETOR DE PIXELS NATIVOS na CPU
/// (1 quadro nativo — a cópia GPU→CPU do WGC antes do processamento),
/// e `ram_peak_bytes` soma a margem transitória
/// (`TRANSIENT_PEAK_NATIVE_FRAMES` quadros nativos) para picos durante
/// transferências e redimensionamentos. A admissão compara o PICO.
pub fn estimate_session_cost(
    source_width: u32,
    source_height: u32,
    effective: &CaptureConfig,
) -> Option<SessionCostEstimate> {
    let native = checked_frame_buffer_bytes(source_width, source_height)?;
    // Frame pool do provedor: 2 buffers nativos (WGC `CreateFreeThreaded`
    // com 2; o mock usa o mesmo tamanho).
    let frame_pool = native.checked_mul(2)?;
    let staging = native;
    // Fase 08.5 (item 8): o vetor de pixels nativos na CPU é RAM — o
    // WGC copia a textura nativa para um vetor de memória antes do
    // processamento (1 quadro nativo, retido durante o processamento).
    let native_pixel_vector = native;
    let (out_w, out_h) = scale_to_limit(source_width, source_height, effective.max_width, effective.max_height);
    let processed = (effective.max_buffers as u64).checked_mul(checked_frame_buffer_bytes(out_w, out_h)?)?;
    let preview = MAX_PREVIEW_BYTES as u64;
    let ram = processed.checked_add(preview)?.checked_add(native_pixel_vector)?;
    // Pico transitório: margem explícita de política (não medição) —
    // 1 quadro nativo extra para a coexistência transitória do vetor
    // antigo com o novo durante transferências/redimensionamentos.
    let transient_peak = native.checked_mul(TRANSIENT_PEAK_NATIVE_FRAMES)?;
    let ram_peak = ram.checked_add(transient_peak)?;
    let vram = frame_pool.checked_add(staging)?;
    Some(SessionCostEstimate {
        ram_bytes: ram,
        ram_peak_bytes: ram_peak,
        vram_bytes: vram,
        frame_pool_bytes: frame_pool,
        staging_bytes: staging,
        native_pixel_vector_bytes: native_pixel_vector,
        transient_peak_bytes: transient_peak,
        processed_buffers_bytes: processed,
        preview_bytes: preview,
    })
}

/// Estima o custo de uma sessão a partir de dimensões explícitas
/// (Fase 08.4, item 7.1): a estimativa PRINCIPAL de custo é produzida
/// pelo Rust, que conhece as dimensões nativas, o frame pool e os
/// recursos efetivos — o frontend chama este cálculo (via
/// `capture_estimate_session_cost`) ANTES de criar a sessão, em vez de
/// manter um modelo próprio de VRAM.
///
/// - VRAM sobre as DIMENSÕES NATIVAS: frame pool (2 buffers nativos) +
///   staging (1 quadro nativo).
/// - RAM sobre as dimensões PROCESSADAS (`max_width`/`max_height`) +
///   prévia + VETOR DE PIXELS NATIVOS na CPU (Fase 08.5, item 8), com
///   pico transitório incluído na validação contra o orçamento.
/// - Matemática com checagem de overflow: `None` em overflow (o
///   comando IPC devolve erro) — nunca saturação silenciosa.
/// - O teto global (`MAX_CAPTURE_BYTES`) NÃO é aplicado aqui — a
///   admissão continua verificando-o separadamente.
pub fn estimate_session_cost_for_dimensions(
    native_width: u32,
    native_height: u32,
    max_width: u32,
    max_height: u32,
    max_buffers: u32,
) -> Option<SessionCostEstimate> {
    if native_width == 0 || native_height == 0 || max_width == 0 || max_height == 0 || max_buffers == 0 {
        return None;
    }
    let effective = CaptureConfig {
        profile: CaptureProfile::Custom,
        target_fps: 30,
        max_width,
        max_height,
        max_buffers: max_buffers as usize,
        preserve_aspect_ratio: true,
    };
    estimate_session_cost(native_width, native_height, &effective)
}

/// Verifica um custo estimado contra o orçamento concedido (Fase 08.3,
/// item 10; Fase 08.5, item 8).
///
/// Retorna `Ok(())` quando o custo cabe no orçamento; `Err(mensagem)`
/// quando excede um limite CONCEDIDO conhecido. Um recurso com concessão
/// desconhecida (`None`) NÃO é validado — e nunca é tratado como zero.
///
/// Fase 08.5 (item 8): a RAM é comparada pelo PICO (`ram_peak_bytes`),
/// não pelo custo em regime — uma sessão cujo pico transitório exceda
/// o orçamento é recusada mesmo que o custo em regime caiba nele.
pub fn check_budget(cost: &SessionCostEstimate, budget: &ResourceBudget) -> Result<(), String> {
    if let Some(limit) = budget.ram_bytes {
        if cost.ram_peak_bytes > limit {
            return Err(format!(
                "RAM estimada de pico ({}) excede o orçamento concedido ({}).",
                cost.ram_peak_bytes, limit
            ));
        }
    }
    if let Some(limit) = budget.vram_bytes {
        if cost.vram_bytes > limit {
            return Err(format!(
                "VRAM estimada ({}) excede o orçamento concedido ({}).",
                cost.vram_bytes, limit
            ));
        }
    }
    Ok(())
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
    /// Latência média da chamada ao provedor (GPU→CPU, T1→T2).
    pub transfer_latency_ms: Option<f64>,
    /// Quadros recebidos do provedor (produção observável).
    pub received_frames: u64,
    /// Quadros apresentados na prévia (T4, confirmados pelo frontend).
    ///
    /// Fase 08.3 (item 13): esta contagem mede o DESENHO confirmado no
    /// canvas pelo frontend (`capture_note_preview_presented`) — NÃO a
    /// apresentação física efetiva pelo compositor do Windows, que o
    /// sistema não consegue medir (não há callback do compositor). Não
    /// existe métrica de apresentação física neste contrato: onde ela
    /// seria necessária, o valor é a ausência da métrica, nunca um
    /// número com precisão que o sistema não tem.
    pub presented_frames: u64,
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
            transfer_latency_ms: None,
            received_frames: 0,
            presented_frames: 0,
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
    /// Telemetria de recursos indisponível (v0.8.2, modo degradado;
    /// Fase 08.4, item 8): `true` quando a telemetria NÃO está
    /// confirmada como disponível — isto é, desconhecida (nenhuma
    /// confirmação recebida desde a inicialização) OU confirmada como
    /// indisponível. A captura NÃO é bloqueada por isso — o espelhamento
    /// continua, mas sem monitoramento de pressão de recursos; a
    /// interface deve exibir o aviso. O bloqueio de novas capturas
    /// continua valendo apenas para pressão crítica confirmada
    /// (`resource_state`) e autorização inválida. A ausência de dados
    /// nunca é apresentada como disponibilidade confirmada.
    pub telemetry_unavailable: bool,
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

/// Metadados do cabeçalho da prévia binária (Fase 08.1, item 8).
///
/// É o que trafega no cabeçalho JSON da resposta binária de
/// `capture_get_preview_frame` (`[u32 LE tamanho][header JSON][pixels]`),
/// espelhando `PreviewFrameMetadataSchema` do frontend
/// (`src/shared/captureContracts.ts`). Diferente de
/// `CaptureFrameMetadata` (identidade do quadro no buffer), o cabeçalho
/// carrega a geração da sessão e da configuração (para o frontend validar
/// sessão e configuração antes de apresentar) e as métricas vivas no
/// momento da publicação (FPS, descartes, latências, memória). Os
/// timestamps são os do quadro servido; `presented_at` é preenchido
/// quando a prévia é servida.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewHeaderMetadata {
    pub sequence: u64,
    pub session_id: String,
    pub session_generation: u64,
    pub config_generation: u64,
    pub captured_at: String,
    pub received_at: String,
    pub processed_at: Option<String>,
    pub presented_at: Option<String>,
    pub dropped_frames: u64,
    pub invalid_frames: u64,
    pub capture_fps: Option<f64>,
    pub processing_fps: Option<f64>,
    pub capture_latency_ms: Option<f64>,
    pub processing_latency_ms: Option<f64>,
    pub allocated_memory_bytes: u64,
    pub transfer_latency_ms: Option<f64>,
    pub received_frames: u64,
    pub presented_frames: u64,
}

/// Cabeçalho JSON completo da prévia binária (Fase 08.1, item 8):
/// `{ metadata, width, height, row_pitch }` — os pixels seguem o
/// cabeçalho no mesmo corpo, sem JSON. Espelha
/// `PreviewFrameHeaderSchema` do frontend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewFrameHeader {
    pub metadata: PreviewHeaderMetadata,
    pub width: u32,
    pub height: u32,
    pub row_pitch: u32,
}

/// Quadro de prévia do transporte binário limitado (item 19).
///
/// Servido sob demanda por `capture_get_preview_frame`, já reduzido aos
/// limites de prévia e com proporção preservada. Os bytes são BGRA8 com
/// `row_pitch = width × 4` (sem padding na prévia). Não é fluxo contínuo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub metadata: PreviewHeaderMetadata,
    pub width: u32,
    pub height: u32,
    pub row_pitch: u32,
    pub bytes: Vec<u8>,
}

impl PreviewFrame {
    /// Cabeçalho JSON da resposta binária (metadados + dimensões, sem
    /// os pixels) — o que `capture_get_preview_frame` serializa.
    pub fn header(&self) -> PreviewFrameHeader {
        PreviewFrameHeader {
            metadata: self.metadata.clone(),
            width: self.width,
            height: self.height,
            row_pitch: self.row_pitch,
        }
    }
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

    #[test]
    fn paused_state_can_reconfigure_for_resize() {
        // Fase 08.1 (item 9): redimensionamento durante a pausa reconfigura
        // o frame pool antes da retomada.
        assert!(can_transition(CaptureState::Paused, CaptureState::Reconfiguring));
        assert!(can_transition(CaptureState::Reconfiguring, CaptureState::Paused));
    }

    #[test]
    fn resource_pressure_accepts_all_engine_states() {
        // Fase 08.1 (item 11): INITIALIZING, PAUSED e ERROR são aceitos.
        assert_eq!(ResourcePressure::from_operational_state("INITIALIZING"), Some(ResourcePressure::Initializing));
        assert_eq!(ResourcePressure::from_operational_state("PAUSED"), Some(ResourcePressure::Paused));
        assert_eq!(ResourcePressure::from_operational_state("ERROR"), Some(ResourcePressure::Error));
        assert_eq!(ResourcePressure::from_operational_state("DESCONHECIDO"), None);
        assert!(ResourcePressure::Error.suspends_capture());
        assert!(ResourcePressure::Critical.suspends_capture());
        assert!(!ResourcePressure::Paused.suspends_capture());
        assert!(!ResourcePressure::Initializing.suspends_capture());
    }

    #[test]
    fn area_average_preserves_sharp_edges_instead_of_aliasing() {
        // Fase 08.1 (nitidez): um bloco 2×2 com borda nítida (0/255) vira
        // cinza médio (127), não um único pixel amostrado (0 ou 255).
        // Origem 4×2, BGRA8, row_pitch = 16.
        let mut src = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            for x in 0..4 {
                let idx = (y * 4 + x) * 4;
                // Borda vertical: x ímpar = branco, x par = preto.
                let v = if x % 2 == 1 { 255 } else { 0 };
                src[idx] = v;
                src[idx + 1] = v;
                src[idx + 2] = v;
                src[idx + 3] = 255;
            }
        }
        let out = downscale_area_average(4, 2, 16, &src, 2, 1).expect("downscale");
        assert_eq!(out.len(), 2 * 1 * 4);
        // Cada pixel de saída cobre 2×1 pixels de origem (0 e 255) → 127.
        assert_eq!(out[0], 127);
        assert_eq!(out[4], 127);
    }

    #[test]
    fn area_average_rejects_short_source() {
        let src = vec![0u8; 10];
        assert!(downscale_area_average(4, 2, 16, &src, 2, 1).is_none());
        assert!(downscale_area_average(0, 2, 16, &vec![0u8; 32], 2, 1).is_none());
    }

    #[test]
    fn session_cost_estimate_rejects_huge_sources() {
        // Fase 08.1 (item 12): fonte 8K excede o orçamento de 256 MiB.
        let effective = CaptureConfig::default();
        assert!(estimate_session_bytes(1920, 1080, &effective).is_some());
        assert!(estimate_session_bytes(7680, 4320, &effective).is_none());
    }

    #[test]
    fn session_cost_splits_ram_and_vram() {
        // Fase 08.3 (item 10) + Fase 08.5 (item 8): 800×600, Balanced
        // (3 buffers de 640×480).
        // RAM = 3 × 640×480×4 + prévia 640×360×4 + vetor de pixels
        // nativos na CPU (800×600×4) = 6.528.000.
        // Pico de RAM = RAM + 1 quadro nativo (margem transitória).
        // VRAM = frame pool (2 × 800×600×4) + staging (800×600×4).
        let effective = CaptureConfig::default();
        let cost = estimate_session_cost(800, 600, &effective).expect("custo");
        assert_eq!(cost.processed_buffers_bytes, 3 * 640 * 480 * 4);
        assert_eq!(cost.preview_bytes, 640 * 360 * 4);
        assert_eq!(cost.native_pixel_vector_bytes, 800 * 600 * 4);
        assert_eq!(cost.ram_bytes, 3 * 640 * 480 * 4 + 640 * 360 * 4 + 800 * 600 * 4);
        assert_eq!(cost.transient_peak_bytes, 800 * 600 * 4);
        assert_eq!(cost.ram_peak_bytes, cost.ram_bytes + 800 * 600 * 4);
        assert_eq!(cost.frame_pool_bytes, 2 * 800 * 600 * 4);
        assert_eq!(cost.staging_bytes, 800 * 600 * 4);
        assert_eq!(cost.vram_bytes, 3 * 800 * 600 * 4);
    }

    #[test]
    fn session_cost_rejects_overflow() {
        // Fase 08.3 (item 10): dimensões com overflow → None, nunca
        // um custo inventado.
        let effective = CaptureConfig::default();
        assert!(estimate_session_cost(u32::MAX, u32::MAX, &effective).is_none());
    }

    #[test]
    fn budget_check_treats_unknown_vram_as_unknown_not_zero() {
        // Fase 08.3 (item 10): VRAM desconhecida (None) NÃO é zero — a
        // admissão não é bloqueada por falta de medição; só o teto
        // global e os limites conhecidos valem.
        // Fase 08.5 (item 8): a comparação de RAM usa o PICO — o
        // orçamento precisa cobrir `ram_peak_bytes`, não só `ram_bytes`.
        let effective = CaptureConfig::default();
        let cost = estimate_session_cost(800, 600, &effective).expect("custo");
        // Sem concessão conhecida: passa.
        assert!(check_budget(&cost, &ResourceBudget::unknown()).is_ok());
        // Só RAM concedida (VRAM desconhecida): a RAM decide — pelo pico.
        let ram_only = ResourceBudget { ram_bytes: Some(cost.ram_peak_bytes), vram_bytes: None, ..Default::default() };
        assert!(check_budget(&cost, &ram_only).is_ok());
        // Orçamento que cobre o custo em regime mas NÃO o pico: recusado.
        let ram_steady_only = ResourceBudget { ram_bytes: Some(cost.ram_bytes), vram_bytes: None, ..Default::default() };
        assert!(check_budget(&cost, &ram_steady_only).is_err());
        let ram_short = ResourceBudget { ram_bytes: Some(cost.ram_peak_bytes - 1), vram_bytes: None, ..Default::default() };
        assert!(check_budget(&cost, &ram_short).is_err());
        // VRAM concedida abaixo do custo: rejeitada (zero concedido
        // também rejeita — zero É um limite, diferente de desconhecido).
        let vram_zero = ResourceBudget { ram_bytes: None, vram_bytes: Some(0), ..Default::default() };
        assert!(check_budget(&cost, &vram_zero).is_err());
        let vram_ok = ResourceBudget { ram_bytes: None, vram_bytes: Some(cost.vram_bytes), ..Default::default() };
        assert!(check_budget(&cost, &vram_ok).is_ok());
    }

    #[test]
    fn session_cost_matches_pdf_example() {
        // Fase 08.5 (item 8): exemplo do PDF — nativa 1920×1080,
        // processada 640×360, 3 buffers.
        // VRAM = frame pool (2 × 1920×1080×4) + staging (1920×1080×4)
        //      = 24.883.200 bytes (15,82 + 7,91 MiB).
        // RAM = processados (3 × 640×360×4 = 2.764.800) + prévia
        //      (921.600) + vetor de pixels nativos (8.294.400)
        //      = 11.980.800 bytes (11,43 MiB).
        // Total (RAM + VRAM) = 36.864.000 bytes (35,16 MiB).
        // Pico de RAM = RAM + 1 quadro nativo (8.294.400).
        let cost = estimate_session_cost_for_dimensions(1920, 1080, 640, 360, 3).expect("custo");
        assert_eq!(cost.vram_bytes, 3 * 1920 * 1080 * 4);
        assert_eq!(cost.frame_pool_bytes, 2 * 1920 * 1080 * 4);
        assert_eq!(cost.staging_bytes, 1920 * 1080 * 4);
        assert_eq!(cost.native_pixel_vector_bytes, 1920 * 1080 * 4);
        assert_eq!(cost.ram_bytes, 3 * 640 * 360 * 4 + 640 * 360 * 4 + 1920 * 1080 * 4);
        assert_eq!(cost.ram_bytes, 11_980_800);
        assert_eq!(cost.ram_peak_bytes, 11_980_800 + 1920 * 1080 * 4);
        assert_eq!(cost.processed_buffers_bytes, 3 * 640 * 360 * 4);
        assert_eq!(cost.total_bytes(), 36_864_000);
    }

    #[test]
    fn session_cost_for_dimensions_uses_native_vram() {
        // Fase 08.4 (item 7.1): exemplo do PDF — janela nativa
        // 1920×1080, saída processada 640×360, 3 buffers.
        // VRAM = frame pool (2 × 1920×1080×4) + staging (1920×1080×4)
        //      = 3 × 8.294.400 = 24.883.200 bytes (sobre as dimensões
        //      NATIVAS, não as processadas).
        // RAM = 3 × 640×360×4 + prévia 640×360×4 + vetor de pixels
        // nativos 1920×1080×4 = 11.980.800 (Fase 08.5, item 8).
        let cost = estimate_session_cost_for_dimensions(1920, 1080, 640, 360, 3).expect("custo");
        assert_eq!(cost.vram_bytes, 3 * 1920 * 1080 * 4);
        assert_eq!(cost.frame_pool_bytes, 2 * 1920 * 1080 * 4);
        assert_eq!(cost.staging_bytes, 1920 * 1080 * 4);
        assert_eq!(cost.ram_bytes, 3 * 640 * 360 * 4 + 640 * 360 * 4 + 1920 * 1080 * 4);
        assert_eq!(cost.processed_buffers_bytes, 3 * 640 * 360 * 4);
        // Dimensões zero ou overflow → None (erro no comando IPC, nunca
        // saturação silenciosa).
        assert!(estimate_session_cost_for_dimensions(0, 1080, 640, 360, 3).is_none());
        assert!(estimate_session_cost_for_dimensions(1920, 1080, 640, 360, 0).is_none());
        assert!(estimate_session_cost_for_dimensions(u32::MAX, u32::MAX, 640, 360, 3).is_none());
    }

    #[test]
    fn identified_budget_matches_only_its_session() {
        // Fase 08.4 (item 7.2): concessão identificada só vale para a
        // sessão (e geração) que nomeia; concessão legada (sem
        // identidade) não carrega restrição de sessão.
        let identified = ResourceBudget {
            session_id: Some("cap-1".to_string()),
            session_generation: Some(2),
            budget_revision: Some(5),
            ..Default::default()
        };
        assert!(identified.is_identified());
        assert!(identified.matches_session("cap-1", 2));
        assert!(!identified.matches_session("cap-2", 2));
        assert!(!identified.matches_session("cap-1", 3));
        let legacy = ResourceBudget::unknown();
        assert!(!legacy.is_identified());
        assert!(legacy.matches_session("cap-qualquer", 99));
        // Sem geração informada, só o id da sessão restringe.
        let no_generation = ResourceBudget {
            session_id: Some("cap-1".to_string()),
            ..Default::default()
        };
        assert!(no_generation.matches_session("cap-1", 99));
        assert!(!no_generation.matches_session("cap-2", 1));
    }
}
