//! Native Capture Manager — Fase 08 (itens 7, 10–20); consolidação
//! Fase 08.1 (itens 5–15).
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
//!   `start_with_admission` exige `authorized: true` (ação explícita do usuário, item 10).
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
//!
//! Fase 08.1:
//! - Suspensão por MOTIVOS separados (item 6): a retomada só ocorre
//!   quando nenhum motivo permanece — a pressão crítica não é mais
//!   anulada pelo tick seguinte.
//! - Recepção de quadros separada da manutenção (item 7): ciclo de 5 ms
//!   com scheduler de avanço de fase — 30 FPS (Balanced) e 60 FPS
//!   (Extreme) sustentados, sem loop de CPU.
//! - Autorização vinculada à geração da seleção (item 10): remover a
//!   seleção e selecionar novamente a mesma janela invalida a sessão.
//! - Reconfiguração com geração de configuração própria (item 9) e
//!   estado seguro em falha, com backoff de nova tentativa.
//! - Memória total contabilizada (item 12/13): buffers + prévia + bytes
//!   nativos do provedor; custo da sessão validado antes da criação.

use super::capture_engine::{CaptureProvider, CaptureSessionHandle, CaptureSessionRequest, RawCaptureFrame};
use super::capture_errors::{CaptureError, CaptureErrorKind, CaptureResult};
use super::capture_session::{new_admission_id, CaptureSession};
use super::capture_statistics::{CaptureStatisticsEngine, PresentedConfirmation};
use super::capture_types::{
    check_budget, downscale_area_average, estimate_session_bytes, estimate_session_cost, format_rfc3339,
    frame_buffer_bytes, scale_to_limit, AdmissionInfo, CaptureCapabilities, CaptureConfig, CaptureDiagnostics,
    CaptureEventKind, CaptureEventPayload, CaptureSessionInfo, CaptureState, CaptureStatistics,
    CaptureStatus, CaptureTransition, ConsumerFrameIdentity, FrameAvailability, GrantOutcome, GrantOutcomeKind, PixelFormat,
    PreviewFrame, ResourceBudget, ResourcePressure, SessionCostEstimate, SuspensionReason,
    TelemetryAvailability, MAX_EVENT_HISTORY, MAX_RECENT_ERRORS,
};
use super::capture_validator::{
    revalidate_source, revalidate_source_native, snapshot_matches, validate_source, AuthorizedSource, SourceCheck,
};
use super::capture_wgc::WgcCaptureProvider;
use super::frame_buffer::{FrameBuffer, PushOutcome};
use super::frame_scheduler::{resolve_effective_config, EffectiveConfigDecision, FrameScheduler};
use super::frame_transport::FrameTransport;
use crate::backend_bridge::BackendBridge;
use crate::windows::window_types::WindowTrackingState;
use crate::windows::WindowManager;
use std::collections::{HashSet, VecDeque};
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

/// Intervalo do tick de manutenção do manager (revalidação, estatísticas
/// e administração da sessão — item 7).
const TICK_INTERVAL_MS: u64 = 50;

/// Intervalo do ciclo de recepção de quadros (Fase 08.1, item 7).
///
/// A recepção é SEPARADA da manutenção: a thread de fundo chama
/// `poll_cycle()` a cada 5 ms e o `tick()` de manutenção a cada 50 ms.
/// O teto estrutural de ~20 FPS do tick de 50 ms não existe mais — o
/// scheduler (com avanço de fase) sustenta 30 FPS (Balanced) e 60 FPS
/// (Extreme). NÃO é um loop de CPU: o ciclo dorme entre chamadas e o
/// scheduler limita o trabalho ao ritmo do perfil.
const POLL_INTERVAL_MS: u64 = 5;

/// Intervalo mínimo entre emissões de `statistics-updated`.
const STATS_EMIT_INTERVAL_MS: u64 = 1_000;

/// Atraso entre novas tentativas de reconfiguração após falha (item 9).
const RECONFIGURE_RETRY_MS: u64 = 1_000;

/// Limite do join da thread de fundo no encerramento (item 15).
const SHUTDOWN_JOIN_TIMEOUT_SECS: u64 = 5;

/// Janela de recuperação GRADUAL após o retorno da telemetria
/// (Fase 08.3, item 5): durante 1 s após a telemetria voltar, o FPS
/// efetivo fica limitado a 15 (política RECOVERING) em vez de saltar
/// direto ao perfil cheio.
const TELEMETRY_RECOVERY_WINDOW_MS: u64 = 1_000;

/// Falhas persistentes do frame pool (Fase 08.3, item 12): diagnóstico
/// após 1 s de erros consecutivos do pool e UMA tentativa de
/// recuperação (recriação do pool) após 3 s de erros consecutivos.
/// Ausência de quadro (`Ok(None)`, janela estática) NÃO conta — só
/// erros reais do pool (`PoolError`).
const POOL_ERROR_DIAGNOSTIC_AFTER_MS: u64 = 1_000;
const POOL_ERROR_RECOVERY_AFTER_MS: u64 = 3_000;
/// Janela mínima entre tentativas de recuperação do pool (30 s): a
/// recuperação é LIMITADA — sem recriação do pool em loop.
const POOL_RECOVERY_COOLDOWN_MS: u64 = 30_000;

/// Graça após uma reconfiguração guiada pelo provedor (Fase 08.3,
/// item 11): quando o ContentSize diverge da geometria externa, o
/// provedor é a fonte da verdade — o tick NÃO reconfigura de volta para
/// a geometria (defasada) do Window Manager por 500 ms, dando tempo ao
/// Window Manager de alcançar o tamanho nativo real.
const PROVIDER_SIZE_GRACE_MS: u64 = 500;

/// Estado de encerramento do Capture Manager (Fase 08.3, item 12).
///
/// O handle da thread de fundo NUNCA é descartado por timeout: em
/// `StopTimeout` ele permanece acompanhado pelo gerenciador, para
/// diagnóstico e nova tentativa de encerramento (`shutdown()` pode ser
/// chamado novamente — o join é retomado, não reiniciado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownState {
    /// Thread operacional.
    Running,
    /// Cancelamento solicitado (a thread foi avisada).
    StopRequested,
    /// Liberação dos recursos (thread encerrada, sessão sendo parada).
    Stopping,
    /// Encerramento confirmado.
    Stopped,
    /// Encerramento ainda não confirmado (timeout) — o handle da thread
    /// permanece acompanhado para nova tentativa.
    StopTimeout,
    /// Falha identificada no encerramento.
    StopFailed,
}

/// Confirmação de prévia apresentada no canvas (Fase 08.3, item 13;
/// Fase 08.4, item 13; Fase 08.5, item 9).
///
/// A identificação completa (sessão, gerações, sequência) é OBRIGATÓRIA
/// no caminho de produção: os três campos de identidade NÃO são mais
/// `Option` — o comando IPC `capture_note_preview_presented` exige
/// `session_id`, `session_generation` e `config_generation`, e uma
/// chamada sem eles é rejeitada pelo Tauri antes de chegar aqui. Uma
/// confirmação parcial, portanto, não existe mais neste tipo: qualquer
/// divergência de identidade descarta a confirmação silenciosamente
/// (`Ok`, sem contar).
///
/// Fase 08.5 (item 9): `config_generation` aqui é a geração
/// PROCESSADA (a da prévia servida, que é um quadro processado) — não
/// a geração nativa do frame pool, validada no quadro bruto.
///
/// A contagem mede o DESENHO confirmado no canvas pelo frontend — NÃO a
/// apresentação física efetiva pelo compositor do Windows, que o sistema
/// não consegue medir (não há callback do compositor). Não existe
/// métrica de apresentação física neste contrato: onde ela seria
/// necessária, o valor é a ausência da métrica, nunca um número com
/// precisão que o sistema não tem.
#[derive(Debug, Clone, Default)]
pub struct PreviewConfirmation {
    pub session_id: String,
    pub session_generation: u64,
    pub config_generation: u64,
    pub sequence: u64,
}

/// Decisão de aplicabilidade de uma concessão de orçamento
/// (Fase 08.4, item 7.2).
enum GrantDecision {
    /// A concessão pode ser aplicada à sessão ativa.
    Apply,
    /// A concessão deve ser descartada (o motivo vai para o diagnóstico).
    Discard(String),
    /// A concessão deve ser descartada porque o backend que a concedeu
    /// foi perdido — desconectado ou substituído pela instância vigente,
    /// confirmada pelo Backend Bridge: além do descarte, a confirmação
    /// anterior da telemetria é invalidada (auditoria de encerramento
    /// da Fase 08, seção 4.2 — política conservadora após desconexão).
    DiscardAfterBackendLoss(String),
}

/// Classificação de uma concessão quanto à instância do backend
/// (Fase 08.5, item 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackendInstance {
    /// Mesma instância da última concessão aplicada — a ordenação por
    /// revisão continua valendo.
    Current,
    /// Instância nunca vista — backend reiniciado; a ordenação por
    /// revisão reinicia e a concessão é validada.
    New,
    /// Instância JÁ VISTA antes, mas não é a atual — concessão atrasada
    /// do backend anterior; descartada.
    Stale,
}

/// Instância do backend VIGENTE, segundo o Backend Bridge
/// (Fase 08.6, item 7).
///
/// A distinção entre "sem fonte" e "fonte sem instância vigente" é
/// deliberada: sem fonte configurada (testes / caminho legado), o
/// histórico de instâncias vistas é a única proteção (anti flip-flop);
/// com fonte configurada mas sem instância vigente, o backend está
/// DESCONECTADO (ou sem identidade confirmada) e nenhuma concessão com
/// identidade de backend pode ser validada — ela é descartada, nunca
/// tratada como "nova instância".
#[derive(Debug, Clone, PartialEq, Eq)]
enum CurrentBackendInstance {
    /// Nenhuma fonte de instância vigente configurada (testes, caminho
    /// legado sem Backend Bridge).
    NoSource,
    /// Fonte configurada, mas sem instância vigente (backend
    /// desconectado, reconectando ou sem identidade confirmada).
    Disconnected,
    /// Instância vigente, confirmada pelo ciclo de conexão do backend.
    Connected(String),
}

/// Classifica a instância do backend de uma concessão (Fase 08.5,
/// item 6): `current` é a instância da última concessão aplicada no
/// escopo (sessão ativa ou tentativa de admissão) e `seen` são as
/// instâncias já vistas. Sem instância registrada, qualquer id é novo.
fn classify_backend_instance(
    current: &Option<String>,
    seen: &HashSet<String>,
    backend: &str,
) -> BackendInstance {
    match current.as_deref() {
        Some(current) if current == backend => BackendInstance::Current,
        _ if seen.contains(backend) => BackendInstance::Stale,
        _ => BackendInstance::New,
    }
}

/// Diagnóstico de encerramento sem bloqueio (Fase 08.4, item 11).
///
/// O registro de diagnóstico após um timeout de encerramento NÃO pode
/// depender do bloqueio interno (`inner`), que pode estar retido pela
/// operação gráfica que causou o timeout. Este canal é separado:
/// - `timeout_count` é um contador ATÔMICO (lock-free) — o sinal
///   primário de que o encerramento atingiu o timeout.
/// - `notes` usa um bloqueio PRÓPRIO, que NUNCA é adquirido pela thread
///   de fundo nem por nenhuma operação gráfica (só pelo caminho de
///   encerramento) e é acessado com `try_lock` — nunca com espera.
///   Se o `try_lock` falhar, o contador atômico ainda registra o evento.
#[derive(Debug, Default)]
struct ShutdownDiagnostics {
    timeout_count: AtomicU64,
    notes: Mutex<Vec<String>>,
}

impl ShutdownDiagnostics {
    /// Registra um timeout de encerramento sem aguardar nenhum bloqueio
    /// da operação que causou o timeout.
    fn record_timeout(&self, message: String) {
        self.timeout_count.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut notes) = self.notes.try_lock() {
            notes.push(message);
            while notes.len() > MAX_RECENT_ERRORS {
                notes.remove(0);
            }
        }
    }

    fn timeout_count(&self) -> u64 {
        self.timeout_count.load(Ordering::SeqCst)
    }

    fn notes(&self) -> Vec<String> {
        self.notes.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

/// Identidade COMPLETA de uma concessão (Fase 08.6, item 7): quem
/// concedeu (`backend_session_id`, não vazio) + para quem — a sessão
/// beneficiada (id + geração) ou a tentativa de admissão. A revisão
/// (`budget_revision`) é ordenada quando presente, mas NÃO faz parte
/// da exigência: o backend pode conceder legitimamente sem revisão
/// (primeira concessão), e a ausência dela só desliga a ordenação.
fn has_full_grant_identity(budget: &ResourceBudget) -> bool {
    let backend = budget
        .backend_session_id
        .as_deref()
        .is_some_and(|id| !id.trim().is_empty());
    if !backend {
        return false;
    }
    let session_bound = budget
        .session_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
        && budget.session_generation.is_some();
    let admission_bound = budget
        .admission_id
        .as_deref()
        .is_some_and(|id| !id.is_empty());
    session_bound || admission_bound
}

/// Resultado da validação de admissão contra o orçamento (Fase 08.3,
/// item 10; Fase 08.4, item 6: a admissão usa a política central —
/// `Admitted` já carrega a configuração autorizada, que pode ser a
/// reduzida quando o orçamento só admite ela).
enum Admission {
    /// Custo cabe no orçamento concedido (ou não há concessão conhecida),
    /// com a configuração autorizada e o custo admitido.
    Admitted(CaptureConfig, SessionCostEstimate),
    /// Custo excede o orçamento (global ou concedido) mesmo reduzido.
    Rejected(String),
}

/// Tentativa única de admissão pré-sessão (Fase 08.5, item 7).
///
/// A negociação acontece ANTES de existir sessão: a solicitação
/// autorizada cria a tentativa (Admission ID), a concessão negociada é
/// vinculada a ela (`budget`) e, criada a sessão, a reserva é
/// transferida para a sessão — ou, cancelado o início, a reserva é
/// invalidada (`cancel_admission`). Só existe UMA tentativa pendente por
/// vez: uma nova tentativa substitui a anterior (registrado no
/// diagnóstico), nunca coexistem duas reservas pré-sessão.
struct PendingAdmission {
    admission_id: String,
    window_id: String,
    /// Configuração SOLICITADA da tentativa — dado de entrada da
    /// política central, preservado como solicitado (nunca sobrescrito
    /// pela configuração efetiva degradada).
    ///
    /// Fase 08.6 (item 6): TODA tentativa é criada por
    /// `request_admission`, com a solicitada registrada — NÃO existe
    /// mais tentativa criada implicitamente por concessão externa (uma
    /// concessão com Admission ID desconhecido é REJEITADA, nunca
    /// armazena uma tentativa nova).
    requested: CaptureConfig,
    /// Concessão vinculada à tentativa (`None` = tentativa registrada,
    /// negociação ainda sem concessão).
    budget: Option<ResourceBudget>,
}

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
    /// Geração da configuração gráfica atual (Fase 08.1, item 9):
    /// começa na revisão de geometria da origem e incrementa a cada
    /// reconfiguração bem-sucedida. Quadros com geração diferente são
    /// descartados — a revisão global do inventário não substitui esta
    /// geração específica da configuração gráfica.
    ///
    /// Fase 08.5 (item 9): esta é a geração NATIVA — dimensões do
    /// frame pool e superfícies gráficas. A geração do pipeline de
    /// processamento vive em `processed_generation`: uma mudança só na
    /// resolução de saída invalida os quadros processados anteriores
    /// SEM recriar o frame pool.
    config_generation: u64,
    /// Geração do pipeline de processamento (Fase 08.5, item 9):
    /// resolução de saída e compatibilidade dos quadros entregues.
    /// Começa igual à geração nativa e incrementa a cada mudança REAL
    /// da configuração efetiva (`apply_effective_config`) e a cada
    /// recriação do frame pool (`reconfigure_to`, que também invalida
    /// os quadros processados). Consumidores validam ESTA geração
    /// antes de publicar resultados processados (prévia e
    /// `latest_processed_frame_for_consumer`); o provedor valida a
    /// geração NATIVA em cada quadro bruto (`validate_frame`).
    processed_generation: u64,
    /// Próxima tentativa de reconfiguração após falha (backoff, item 9).
    next_reconfigure_retry: Option<Instant>,
    last_stats_emit: Option<Instant>,
    /// Falhas consecutivas do frame pool (Fase 08.3, item 12): erros
    /// reais do pool (`PoolError`), com o instante do primeiro erro da
    /// sequência. Ausência de quadro (`Ok(None)`) zera a sequência.
    pool_error_since: Option<Instant>,
    /// Diagnóstico de falha persistente do pool já registrado nesta
    /// sequência (evita spam de diagnóstico a cada poll).
    pool_error_diagnosed: bool,
    /// Próxima tentativa de recuperação do pool permitida (cooldown de
    /// 30 s — a recuperação é limitada, sem recriação em loop).
    pool_recovery_cooldown_until: Option<Instant>,
    /// Instante da última reconfiguração guiada pelo provedor
    /// (Fase 08.3, item 11): durante a graça, o tick não reconfigura de
    /// volta para a geometria externa (defasada).
    provider_reconfigured_at: Option<Instant>,
}

struct CaptureInner {
    active: Option<ActiveSession>,
    config_requested: CaptureConfig,
    /// Último estado operacional REPORTADO pelo Resource Management
    /// Engine. Este valor SÓ é confiável quando a telemetria está
    /// confirmada (`telemetry == Available`): antes da primeira
    /// confirmação, o valor inicial `Normal` é uma ausência de dados,
    /// nunca normalidade confirmada — a política central aplica os
    /// limites conservadores até a confirmação (Fase 08.4, item 8).
    /// `last_confirmed_pressure` é a fonte da verdade sobre o que foi
    /// confirmado.
    resource_state: ResourcePressure,
    /// Última pressão CONFIRMADA pelo Resource Management Engine
    /// (Fase 08.3, item 5): `None` até a primeira telemetria válida.
    /// O manager nasce com `resource_state = Normal`, mas esse valor
    /// SÓ é confiável quando veio de telemetria — sem confirmação, a
    /// configuração efetiva usa os limites conservadores, nunca um
    /// perfil alto sem informação confiável de pressão.
    last_confirmed_pressure: Option<ResourcePressure>,
    /// Instante em que a telemetria voltou após indisponibilidade
    /// (Fase 08.3, item 5): durante a janela de recuperação, a
    /// configuração efetiva é limitada (FPS ≤ 15) — recuperação gradual.
    telemetry_recovered_at: Option<Instant>,
    /// Disponibilidade da telemetria de recursos (Fase 08.4, item 8):
    /// nasce `Unknown` — DESCONHECIDA até a primeira confirmação do
    /// frontend/backend. A ausência de dados nunca é tratada como
    /// disponível: enquanto desconhecida, a política conservadora vale
    /// (como indisponível). `Available` só após confirmação explícita
    /// (`report_backend_unavailable(false)`); `Unavailable` quando o
    /// backend avisa que está sem telemetria fresca.
    telemetry: TelemetryAvailability,
    /// Orçamento CONCEDIDO pelo Resource Management Engine (Fase 08.3,
    /// item 10; identidade Fase 08.4, item 7.2): limites dinâmicos de
    /// RAM/VRAM para a admissão, com identidade da sessão beneficiada e
    /// revisão. Sem concessão conhecida (`ResourceBudget::unknown`), só
    /// o teto global de segurança limita — VRAM desconhecida nunca é
    /// tratada como zero.
    granted_budget: ResourceBudget,
    /// Última revisão de orçamento APLICADA à sessão ativa
    /// (Fase 08.4, item 7.2): concessões com revisão menor ou igual a
    /// esta são obsoletas e descartadas. Zerada a cada nova sessão —
    /// a revisão é ordenada POR SESSÃO, nunca entre sessões.
    last_budget_revision: u64,
    /// Última instância do backend (sessão do backend) cuja concessão
    /// foi aplicada (Fase 08.5, item 6): a ordenação por revisão é
    /// DENTRO da instância — quando a instância muda, a ordenação
    /// reinicia (`last_budget_revision` zera) e a concessão da nova
    /// instância é validada, nunca descartada só por ter revisão menor
    /// que a da instância anterior. `None` = nenhuma concessão com
    /// instância identificada aplicada ainda.
    last_backend_session_id: Option<String>,
    /// Instâncias do backend JÁ VISTAS (Fase 08.5, item 6): uma
    /// concessão de instância vista antes, mas que NÃO é a atual, é uma
    /// resposta ATRASADA do backend anterior — descartada, nunca
    /// tratada como "nova instância" (o que reiniciaria a ordenação a
    /// cada resposta atrasada e aceitaria concessões obsoletas).
    seen_backend_session_ids: HashSet<String>,
    /// Tentativa única de admissão pré-sessão pendente (Fase 08.5,
    /// item 7): negociação antes de `start_with_admission`, com a concessão vinculada
    /// à tentativa. Transferida para a sessão no `start_with_admission` ou invalidada
    /// por `cancel_admission` — nunca reutilizada por outra tentativa.
    pending_admission: Option<PendingAdmission>,
    /// Reserva da sessão ativa (Fase 08.3, item 10; Fase 08.4,
    /// item 7.2): custo estimado admitido — atualizado SEMPRE que a
    /// configuração efetiva ou as dimensões nativas mudam (não só na
    /// inicialização). Liberada (`None`) em todo encerramento da sessão.
    active_reservation: Option<SessionCostEstimate>,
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
    /// Estado de encerramento (Fase 08.3, item 12): o handle da thread
    /// é mantido em `background_thread` mesmo após timeout — nunca
    /// descartado sem acompanhamento.
    shutdown_state: Mutex<ShutdownState>,
    /// Diagnóstico de encerramento sem bloqueio (Fase 08.4, item 11):
    /// registra timeouts sem depender do bloqueio interno.
    shutdown_diagnostics: ShutdownDiagnostics,
    session_generation: AtomicU64,
    frame_id_counter: AtomicU64,
    /// Fonte da instância do backend VIGENTE (Fase 08.6, item 7): um
    /// acessor para `BackendBridge::current_backend_session_id()` —
    /// a instância autenticada atualmente conectada. `None` = nenhuma
    /// fonte configurada (testes / caminho legado sem Backend Bridge):
    /// nesse caso a validação de instância usa só o histórico de
    /// instâncias vistas (proteção anti flip-flop), nunca como prova
    /// de que uma instância desconhecida é a vigente. A fonte é um
    /// acessor (e não o `Arc<BackendBridge>` direto) para que os testes
    /// injetem uma instância vigente controlada sem conexão real.
    backend_session_source: Mutex<Option<Arc<dyn Fn() -> Option<String> + Send + Sync>>>,
    /// Exige identidade COMPLETA das concessões no caminho de produção
    /// (Fase 08.6, item 7): quando `true`, `set_granted_budget`
    /// REJEITA concessões sem `backend_session_id` ou sem vínculo
    /// (sessão + geração, ou tentativa de admissão). `false` por
    /// padrão — os contratos simplificados (sem identidade) continuam
    /// valendo nos testes. A produção liga este flag em `main.rs`.
    require_full_grant_identity: AtomicBool,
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
/// propagado: formato diferente de BGRA8, geração de configuração
/// diferente da atual (quadro de configuração anterior), dimensões
/// incompatíveis com a configuração atual, `row_pitch` menor que
/// `width × 4` ou tamanho de buffer incompatível com `row_pitch × height`.
fn validate_frame(
    raw: &RawCaptureFrame,
    expected_width: u32,
    expected_height: u32,
    config_generation: u64,
) -> CaptureResult<()> {
    if raw.pixel_format != PixelFormat::Bgra8 {
        return Err(CaptureError::invalid_frame(format!(
            "formato de pixel inválido: {:?} (esperado BGRA8).",
            raw.pixel_format
        )));
    }
    if raw.width == 0 || raw.height == 0 {
        return Err(CaptureError::invalid_frame("quadro com dimensão zero."));
    }
    // Fase 08.1 (item 9): a geração de configuração é a fonte da verdade
    // — um quadro de configuração anterior é descartado mesmo que as
    // dimensões coincidam com a configuração atual.
    if raw.geometry_revision != config_generation {
        return Err(CaptureError::invalid_frame(format!(
            "quadro da geração de configuração {} (atual: {}) — quadro de configuração anterior descartado.",
            raw.geometry_revision, config_generation
        )));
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
/// linha pelo `row_pitch` real da origem (item 12). A redução usa média
/// de área (Fase 08.1 — nitidez: preserva texto e detalhes).
fn downscale_to_limit(raw: &RawCaptureFrame, max_width: u32, max_height: u32) -> (u32, u32, u32, Vec<u8>) {
    let (out_w, out_h) = scale_to_limit(raw.width, raw.height, max_width, max_height);
    if (out_w, out_h) == (raw.width, raw.height) {
        return (out_w, out_h, raw.row_pitch, raw.bytes.clone());
    }
    match downscale_area_average(raw.width, raw.height, raw.row_pitch, &raw.bytes, out_w, out_h) {
        Some(out) => (out_w, out_h, out_w * 4, out),
        // Origem inconsistente (não deve ocorrer após `validate_frame`):
        // devolve o quadro sem redução, sem inventar pixels.
        None => (raw.width, raw.height, raw.row_pitch, raw.bytes.clone()),
    }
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
                last_confirmed_pressure: None,
                telemetry_recovered_at: None,
                telemetry: TelemetryAvailability::Unknown,
                granted_budget: ResourceBudget::unknown(),
                last_budget_revision: 0,
                last_backend_session_id: None,
                seen_backend_session_ids: HashSet::new(),
                pending_admission: None,
                active_reservation: None,
                transitions: VecDeque::new(),
                recent_errors: VecDeque::new(),
                last_ended: None,
            }),
            app: Mutex::new(None),
            revision: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            background_thread: Mutex::new(None),
            shutdown_state: Mutex::new(ShutdownState::Running),
            shutdown_diagnostics: ShutdownDiagnostics::default(),
            session_generation: AtomicU64::new(0),
            frame_id_counter: AtomicU64::new(0),
            backend_session_source: Mutex::new(None),
            require_full_grant_identity: AtomicBool::new(false),
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(app);
        }
    }

    /// Liga o Backend Bridge ao Capture Manager (Fase 08.6, item 7):
    /// a instância vigente passa a ser lida de
    /// `BackendBridge::current_backend_session_id()` — a instância
    /// autenticada atualmente conectada, confirmada pelo ciclo de
    /// conexão do backend. A troca de instância é confirmada por esse
    /// ciclo, nunca pela chegada de uma concessão com outro
    /// identificador. Chamado em `main.rs`, na inicialização.
    pub fn set_backend_bridge(&self, bridge: Arc<BackendBridge>) {
        let source: Arc<dyn Fn() -> Option<String> + Send + Sync> =
            Arc::new(move || bridge.current_backend_session_id());
        if let Ok(mut guard) = self.backend_session_source.lock() {
            *guard = Some(source);
        }
    }

    /// Injeta uma fonte controlada de instância vigente (testes,
    /// Fase 08.6 item 7): simula o Backend Bridge sem conexão real —
    /// `None` = backend desconectado / sem instância vigente.
    #[cfg(test)]
    pub fn set_backend_session_source_for_tests(
        &self,
        source: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    ) {
        if let Ok(mut guard) = self.backend_session_source.lock() {
            *guard = Some(source);
        }
    }

    /// Liga/desliga a exigência de identidade COMPLETA das concessões
    /// no caminho de produção (Fase 08.6, item 7): com o flag ligado,
    /// `set_granted_budget` REJEITA concessões sem
    /// `backend_session_id` ou sem vínculo (sessão + geração, ou
    /// tentativa de admissão). A produção liga em `main.rs`; os testes
    /// mantêm o padrão desligado (contratos simplificados).
    pub fn set_require_full_grant_identity(&self, required: bool) {
        self.require_full_grant_identity.store(required, Ordering::SeqCst);
    }

    /// Instância do backend VIGENTE, segundo a fonte configurada
    /// (Fase 08.6, item 7): `NoSource` sem Backend Bridge ligado;
    /// `Disconnected` com bridge ligado mas sem instância vigente;
    /// `Connected(id)` com a instância confirmada pelo ciclo de conexão.
    fn current_backend_instance(&self) -> CurrentBackendInstance {
        let source = self
            .backend_session_source
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        match source {
            None => CurrentBackendInstance::NoSource,
            Some(source) => match source() {
                Some(id) => CurrentBackendInstance::Connected(id),
                None => CurrentBackendInstance::Disconnected,
            },
        }
    }

    /// Auditoria Fase 08.6 (item 7.1) — a concessão vinculada à
    /// tentativa foi validada quando chegou (`store_admission_grant`),
    /// mas o backend pode ter desconectado (ou reiniciado com outra
    /// instância) durante a negociação. Esta é a ÚLTIMA revalidação,
    /// feita no momento do uso (`start_inner`): a concessão só vale
    /// se a instância que a cunhou AINDA é a vigente —
    /// - instância vigente divergente → concessão de outro backend
    ///   (resposta atrasada do backend anterior): descartada;
    /// - sem instância vigente (backend desconectado) → não há contra
    ///   o que validar a concessão: descartada;
    /// - sem fonte configurada (testes / caminho simplificado) ou
    ///   concessão sem `backend_session_id` → não há divergência
    ///   provável: a concessão segue o comportamento anterior.
    fn grant_from_disconnected_backend(&self, grant: &ResourceBudget) -> bool {
        let Some(granted_by) = &grant.backend_session_id else {
            return false;
        };
        match self.current_backend_instance() {
            CurrentBackendInstance::Connected(current) => granted_by != &current,
            CurrentBackendInstance::Disconnected => true,
            CurrentBackendInstance::NoSource => false,
        }
    }

    /// Invalida a confirmação anterior da telemetria quando o backend
    /// que a sustentava é perdido (auditoria de encerramento da
    /// Fase 08, seção 4.2 — condição prévia à integração da Fase 09):
    /// a concessão descartada não é o único dado que perde a validade —
    /// a pressão registrada (`resource_state`) só é confiável enquanto
    /// a telemetria está confirmada. Sem confirmação válida, a política
    /// central aplica os limites conservadores (10 FPS, 416×416,
    /// 2 buffers) até receber dados confiáveis. A perda é registrada
    /// como `Unavailable` (e não `Unknown`): houve confirmação antes
    /// e ela foi perdida — quando a telemetria voltar
    /// (`report_backend_unavailable(false)`), a janela de recuperação
    /// gradual vale. A pressão CONFIRMADA (`last_confirmed_pressure`)
    /// é preservada de propósito: uma pressão crítica confirmada antes
    /// da perda continua bloqueando o início — a falta de telemetria
    /// nunca apaga uma suspensão confirmada.
    fn invalidate_telemetry_after_backend_loss(inner: &mut CaptureInner) {
        inner.telemetry = TelemetryAvailability::Unavailable;
        inner.telemetry_recovered_at = None;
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

    /// Memória total da captura (Fase 08.1, itens 12–13): Frame Buffer +
    /// prévia + bytes nativos do provedor (staging). `allocated_memory_bytes`
    /// agora representa TODAS as alocações da captura, não só o buffer.
    fn allocated_bytes(&self, active: &ActiveSession) -> u64 {
        active
            .buffer
            .allocated_bytes()
            .saturating_add(active.transport.allocated_bytes())
            .saturating_add(active.handle.native_bytes())
    }

    /// Estado de encerramento atual (Fase 08.3, item 12).
    pub fn shutdown_state(&self) -> ShutdownState {
        self.shutdown_state.lock().map(|g| *g).unwrap_or(ShutdownState::Running)
    }

    fn set_shutdown_state(&self, state: ShutdownState) {
        if let Ok(mut guard) = self.shutdown_state.lock() {
            *guard = state;
        }
    }

    /// Reserva de recursos da sessão ativa (Fase 08.3, item 10):
    /// custo estimado admitido — `None` sem sessão ativa (a reserva é
    /// liberada em todo encerramento).
    pub fn reserved_cost(&self) -> Option<SessionCostEstimate> {
        self.inner.lock().map(|g| g.active_reservation).unwrap_or(None)
    }

    /// Quantas vezes o encerramento atingiu o timeout (Fase 08.4,
    /// item 11): contador atômico, legível sem nenhum bloqueio.
    pub fn shutdown_timeout_count(&self) -> u64 {
        self.shutdown_diagnostics.timeout_count()
    }

    /// Configuração efetiva resolvida pela POLÍTICA CENTRAL
    /// (Fase 08.4, item 6): solicitada + pressão + telemetria +
    /// orçamento concedido + dimensões nativas — a MESMA política usada
    /// por `start_with_admission`, `set_granted_budget`, `tick`, `apply_resource_state`
    /// e `report_backend_unavailable`. Nenhum caminho recalcula a
    /// configuração por conta própria.
    ///
    /// A pressão registrada (`resource_state`) SÓ é confiável quando a
    /// telemetria está confirmada; sem confirmação, os limites
    /// conservadores valem qualquer que seja o estado registrado.
    fn resolve_effective(
        &self,
        inner: &CaptureInner,
        requested: &CaptureConfig,
        native_width: u32,
        native_height: u32,
    ) -> EffectiveConfigDecision {
        let recovering = inner.telemetry == TelemetryAvailability::Available
            && inner
                .telemetry_recovered_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(TELEMETRY_RECOVERY_WINDOW_MS));
        resolve_effective_config(
            requested,
            inner.resource_state,
            inner.telemetry,
            recovering,
            &inner.granted_budget,
            native_width,
            native_height,
        )
    }

    /// Configuração efetiva para exibição (sem sessão ativa): a política
    /// central com as dimensões solicitadas como aproximação das
    /// dimensões nativas (não há origem para medir). Um orçamento que
    /// nem a reduzida admite devolve a reduzida para exibição.
    fn effective_for_display(&self, inner: &CaptureInner, requested: &CaptureConfig) -> CaptureConfig {
        match self.resolve_effective(inner, requested, requested.max_width, requested.max_height) {
            EffectiveConfigDecision::Authorized(config) | EffectiveConfigDecision::OverBudget(config) => config,
        }
    }

    /// Reserva de recursos de uma sessão ativa (Fase 08.4, item 7.2):
    /// custo estimado da configuração efetiva ATUAL com as dimensões
    /// NATIVAS ATUAIS (`expected_width/height`, a superfície real do
    /// provedor — não a geometria externa da janela) — recalculada
    /// sempre que a configuração ou as dimensões mudam, nunca só na
    /// inicialização.
    fn reservation_for(active: &ActiveSession) -> Option<SessionCostEstimate> {
        estimate_session_cost(
            active.expected_width,
            active.expected_height,
            &active.session.config_effective,
        )
    }

    /// Custo das superfícies gráficas MANTIDAS quando a VRAM concedida
    /// não as comporta (Fase 08.6, item 9).
    ///
    /// Devolve `Some(custo_vram)` quando a VRAM concedida é conhecida
    /// e MENOR que o custo das superfícies mantidas (frame pool +
    /// staging, nas dimensões nativas atuais — o custo NÃO depende da
    /// resolução processada, então a redução da configuração efetiva
    /// nunca o diminui); `None` quando o orçamento comporta as
    /// superfícies, quando a VRAM concedida é desconhecida (nunca
    /// tratada como zero) ou quando o custo não pode ser estimado.
    /// O chamador encerra a sessão de forma controlada quando há valor.
    fn surfaces_cost_over_budget(granted: &ResourceBudget, active: &ActiveSession) -> Option<u64> {
        let granted_vram = granted.vram_bytes?;
        let cost = estimate_session_cost(
            active.expected_width,
            active.expected_height,
            &active.session.config_effective,
        )?;
        if cost.vram_bytes > granted_vram {
            Some(cost.vram_bytes)
        } else {
            None
        }
    }

    /// Libera a concessão transferida de uma tentativa quando o início
    /// FALHA (Fase 08.6, item 6 — "falha de inicialização → liberar
    /// reserva"): a tentativa já foi consumida, e o orçamento dela não
    /// pode ficar retido como concessão vigente para um próximo início
    /// — um início posterior negocia o seu próprio orçamento.
    fn release_failed_start_grant(inner: &mut CaptureInner) {
        inner.granted_budget = ResourceBudget::unknown();
    }

    /// Aplica a decisão da política central a uma sessão ativa
    /// (Fase 08.4, item 6) — sem decidir transições de estado (o
    /// chamador suspende/retoma conforme o contexto):
    /// - `Authorized`: limpa o motivo `BudgetExceeded` (orçamento
    ///   recuperado — NUNCA anula outros motivos de suspensão) e aplica
    ///   a configuração autorizada (que pode ser MAIOR que a anterior,
    ///   quando o orçamento se recuperou).
    /// - `OverBudget`: aplica a configuração reduzida (para operar
    ///   dentro do orçamento enquanto suspensa) e adiciona o motivo
    ///   `BudgetExceeded`.
    ///
    /// Política de recursos na SUSPENSÃO por orçamento insuficiente
    /// (Fase 08.5, item 8; Fase 08.6, item 9): mudar o estado para
    /// SUSPENDED, por si só, NÃO libera memória — a liberação é
    /// explícita e seletiva:
    /// - LIBERADOS na suspensão: os buffers processados excedentes
    ///   (`FrameBuffer::resize` + `clear` em `apply_effective_config`)
    ///   e a prévia publicada (`FrameTransport::clear`) — quadros de
    ///   outra resolução processada nunca são reutilizados, e a RAM
    ///   processada volta ao teto da configuração reduzida.
    /// - MANTIDOS na suspensão: o handle da sessão gráfica — frame pool
    ///   (2 superfícies nativas) + textura de staging (1 quadro
    ///   nativo) — mantidos para a retomada ser imediata, sem recriar
    ///   a sessão WGC. A reserva (`active_reservation`) continua
    ///   registrada com o custo dessas superfícies.
    /// - LIMITE da manutenção (Fase 08.6, item 9): a suspensão só é
    ///   suficiente enquanto a VRAM concedida cobrir o custo das
    ///   superfícies MANTIDAS. Quando a VRAM concedida cai ABAIXO
    ///   desse custo (ex.: nativa 1920×1080, superfícies 23,73 MiB,
    ///   orçamento 20 MiB), a suspensão NÃO basta — o orçamento NÃO é
    ///   considerado atendido só porque o processamento parou: o
    ///   chamador (`set_granted_budget`, `tick`) encerra a sessão de
    ///   forma controlada (`finish_session`: provedor parado → frame
    ///   pool + staging liberados, buffers/transporte limpos, reserva
    ///   liberada). A sessão suspensa por VRAM insuficiente só retoma
    ///   quando o orçamento voltar a cobrir as superfícies nativas ou
    ///   a janela encolher; enquanto suspensa COM orçamento suficiente
    ///   para as superfícies, ela NÃO é encerrada automaticamente — o
    ///   encerramento é decisão explícita (o usuário pode retomar sem
    ///   recriar a sessão quando o orçamento se recuperar).
    fn apply_budget_decision(active: &mut ActiveSession, decision: EffectiveConfigDecision) {
        match decision {
            EffectiveConfigDecision::Authorized(config) => {
                active.session.clear_suspension(SuspensionReason::BudgetExceeded);
                Self::apply_effective_config(active, config);
            }
            EffectiveConfigDecision::OverBudget(reduced) => {
                Self::apply_effective_config(active, reduced);
                active.session.add_suspension(SuspensionReason::BudgetExceeded);
            }
        }
    }

    /// Valida a identidade de uma concessão de orçamento contra a sessão
    /// ativa (Fase 08.4, item 7.2; Fase 08.5, item 6; Fase 08.6, item 7).
    /// Sem sessão ativa, a concessão fica armazenada e é validada no
    /// `start_inner` contra a sessão nova.
    ///
    /// Fase 08.6 (item 7): a instância do backend que concedeu é
    /// validada contra a instância VIGENTE (`current_backend_instance`,
    /// lida do Backend Bridge) — ANTES de qualquer outra validação:
    /// - a concessão é da instância vigente → a revisão é ordenada
    ///   DENTRO dela; uma troca de instância CONFIRMADA pelo ciclo de
    ///   conexão (o bridge diz que ESTA é a vigente, e ela difere da
    ///   última aplicada) reinicia a ordenação;
    /// - a concessão é de outra instância → DESCARTADA (resposta
    ///   atrasada do backend anterior ou instância desconhecida — uma
    ///   instância desconhecida NÃO é a vigente só por nunca ter sido
    ///   vista);
    /// - sem instância vigente (backend desconectado ou sem identidade
    ///   confirmada) → a concessão com identidade de backend é
    ///   DESCARTADA (não há instância contra a qual validá-la);
    /// - sem fonte configurada (testes / caminho legado), o histórico
    ///   de instâncias vistas continua como proteção anti flip-flop
    ///   (instância nova aceita, vista-não-atual descartada), mas
    ///   nunca como prova de que uma instância desconhecida é a vigente.
    /// Uma concessão SEM `backend_session_id` segue o caminho legado
    /// (ordenação por revisão, sem prova de instância) — a identidade
    /// completa só é OBRIGATÓRIA com o flag de produção ligado
    /// (`set_require_full_grant_identity`, ver `set_granted_budget`).
    ///
    /// A revisão é ordenada DENTRO da instância do backend: quando a
    /// instância muda (backend reiniciado — a sequência de revisões
    /// recomeça), a nova instância é validada, a ordenação reinicia
    /// (`last_budget_revision` zera) e a concessão é aplicada — nunca
    /// descartada só por ter revisão menor que a da instância anterior.
    /// Sem `backend_session_id` na concessão, a troca de instância NÃO
    /// pode ser provada e a ordenação por revisão continua valendo
    /// (comportamento conservador: revisão menor ou igual é obsoleta).
    /// Recebe `&mut inner` porque a troca de instância reinicia a
    /// ordenação — efeito aplicado aqui, antes de qualquer aplicação.
    fn check_grant_identity(&self, inner: &mut CaptureInner, budget: &ResourceBudget) -> GrantDecision {
        // Fase 08.6 (item 7): a instância concedente é validada contra
        // a instância VIGENTE antes de qualquer outra validação — a
        // concessão de outra instância (ou sem instância vigente para
        // validá-la) nunca chega à validação de sessão/revisão.
        let mut backend_changed = false;
        if let Some(backend) = &budget.backend_session_id {
            match self.current_backend_instance() {
                CurrentBackendInstance::Connected(current) => {
                    if backend != &current {
                        // Auditoria de encerramento da Fase 08
                        // (seção 4.2): a instância concedente foi
                        // SUBSTITUÍDA — a confirmação anterior da
                        // telemetria também perde a validade.
                        return GrantDecision::DiscardAfterBackendLoss(format!(
                            "concessão da instância {backend}, divergente da instância vigente {current} — descartada."
                        ));
                    }
                    if inner.last_backend_session_id.as_deref() != Some(backend.as_str()) {
                        // Troca de instância CONFIRMADA pelo ciclo de
                        // conexão do backend (o bridge afirma que ESTA
                        // é a vigente): a ordenação por revisão reinicia.
                        if let Some(previous) = inner.last_backend_session_id.replace(backend.clone()) {
                            self.record_error(
                                inner,
                                format!(
                                    "backend reiniciado (instância {previous} → {backend}): ordenação de revisões reiniciada; a concessão da nova instância será validada."
                                ),
                            );
                            inner.seen_backend_session_ids.insert(previous);
                        }
                        inner.seen_backend_session_ids.insert(backend.clone());
                        inner.last_budget_revision = 0;
                        backend_changed = true;
                    }
                }
                CurrentBackendInstance::Disconnected => {
                    // Auditoria de encerramento da Fase 08 (seção 4.2):
                    // backend DESCONECTADO — a confirmação anterior da
                    // telemetria também perde a validade.
                    return GrantDecision::DiscardAfterBackendLoss(format!(
                        "backend sem instância vigente (desconectado ou sem identidade confirmada): concessão da instância {backend} descartada."
                    ));
                }
                CurrentBackendInstance::NoSource => {
                    // Sem fonte configurada (testes / legado): o
                    // histórico de vistos é só proteção anti flip-flop.
                    match classify_backend_instance(
                        &inner.last_backend_session_id,
                        &inner.seen_backend_session_ids,
                        backend,
                    ) {
                        BackendInstance::Current => {}
                        BackendInstance::Stale => {
                            // Resposta atrasada sem fonte viva: NÃO é
                            // perda do backend — sem Backend Bridge não
                            // há prova de desconexão ou substituição, só
                            // ordenação anti flip-flop pelo histórico. O
                            // descarte é simples (`Discard`): a
                            // telemetria confirmada via sincronização do
                            // frontend não é invalidada por uma resposta
                            // atrasada sem fonte (auditoria de
                            // encerramento da Fase 08, seção 4.2: a
                            // invalidação vale para a perda DETECTADA
                            // pela fonte — divergente ou desconectado).
                            return GrantDecision::Discard(format!(
                                "concessão da instância anterior do backend ({backend}) — concessão atrasada descartada."
                            ));
                        }
                        BackendInstance::New => {
                            if let Some(previous) = inner.last_backend_session_id.replace(backend.clone()) {
                                self.record_error(
                                    inner,
                                    format!(
                                        "backend reiniciado (instância {previous} → {backend}): ordenação de revisões reiniciada; a concessão da nova instância será validada."
                                    ),
                                );
                                inner.seen_backend_session_ids.insert(previous);
                            }
                            inner.seen_backend_session_ids.insert(backend.clone());
                            inner.last_budget_revision = 0;
                            backend_changed = true;
                        }
                    }
                }
            }
        }
        // Identidade da sessão ativa copiada antes de qualquer mutação
        // (a troca de instância do backend reinicia a ordenação abaixo).
        let Some((active_session_id, active_generation, stored_session_id)) =
            inner.active.as_ref().map(|active| {
                (
                    active.session.session_id.clone(),
                    active.session.generation,
                    inner.granted_budget.session_id.clone(),
                )
            })
        else {
            return GrantDecision::Apply;
        };
        if let Some(session_id) = &budget.session_id {
            if session_id != &active_session_id {
                return GrantDecision::Discard(format!(
                    "concessão da sessão {session_id} (sessão ativa: {active_session_id})."
                ));
            }
            if let Some(generation) = budget.session_generation {
                if generation != active_generation {
                    return GrantDecision::Discard(format!(
                        "concessão da geração {generation} (geração ativa: {active_generation})."
                    ));
                }
            }
        } else {
            // Chamada legada, sem identidade: só aplica se NÃO houver
            // conflito com uma concessão identificada já aplicada a esta
            // sessão — uma concessão sem identidade nunca sobrescreve
            // uma concessão identificada (pode ser uma resposta antiga
            // de outra sessão).
            if let Some(stored) = &stored_session_id {
                if stored == &active_session_id {
                    return GrantDecision::Discard(
                        "concessão sem identidade não substitui a concessão identificada da sessão ativa.".to_string(),
                    );
                }
            }
        }
        if !backend_changed {
            if let Some(revision) = budget.budget_revision {
                if revision <= inner.last_budget_revision {
                    return GrantDecision::Discard(format!(
                        "revisão {revision} obsoleta (última revisão aplicada: {}).",
                        inner.last_budget_revision
                    ));
                }
            }
        }
        GrantDecision::Apply
    }

    /// Aplica uma configuração efetiva a uma sessão ativa (Fase 08.3,
    /// item 5; Fase 08.4, itens 8 e 12; Fase 08.5, item 9): só toca no
    /// scheduler/buffer quando a configuração REALMENTE mudou —
    /// `set_target_fps` reinicia a fase do scheduler, e reiniciá-la a
    /// cada tick quebraria a taxa de FPS.
    ///
    /// Fase 08.4 (item 8): além do teto de bytes, a CAPACIDADE efetiva
    /// do `FrameBuffer` (número de posições) também é atualizada —
    /// limitar só em bytes não garante no máximo 2 quadros quando as
    /// imagens são menores que a resolução máxima.
    ///
    /// Fase 08.4 (item 12): a mudança efetiva da configuração processada
    /// invalida os quadros anteriores — buffer e prévia publicada são
    /// descartados, mesmo com o frame pool nativo inalterado (buffers
    /// antigos, de outras dimensões processadas, nunca são reutilizados).
    ///
    /// Fase 08.5 (item 9): a invalidação dos quadros processados agora
    /// tem geração PRÓPRIA — `processed_generation` incrementa aqui,
    /// SEM tocar na geração NATIVA (`config_generation`), que acompanha
    /// o frame pool. Uma mudança só na resolução de saída invalida a
    /// geração processada anterior (consumidores assíncronos que já
    /// receberam cópia do quadro anterior validam a geração processada
    /// antes de publicar e descartam o resultado) sem exigir recriação
    /// do frame pool. A geração nativa só muda em `reconfigure_to`.
    fn apply_effective_config(active: &mut ActiveSession, effective: CaptureConfig) {
        if effective == active.session.config_effective {
            return;
        }
        active.session.config_effective = effective.clone();
        active.processed_generation += 1;
        active.scheduler.set_target_fps(effective.target_fps);
        active.buffer.set_max_bytes(
            effective.max_buffers as u64 * frame_buffer_bytes(effective.max_width, effective.max_height),
        );
        let _ = active.buffer.resize(effective.max_buffers);
        active.buffer.clear();
        active.transport.clear();
    }

    /// Portão CENTRAL de autorização para TODOS os consumidores de
    /// quadros (Fase 08.4, item 9): identidade · sessão · geração ·
    /// estado · revogação. `get_preview_frame` e
    /// `latest_frame_for_consumer` passam por ele — nenhum consumidor
    /// tem caminho alternativo que contorne as verificações.
    fn authorize_frame_delivery(&self, active: &ActiveSession) -> CaptureResult<()> {
        if active.session.state != CaptureState::Capturing {
            return Err(CaptureError::invalid_state(format!(
                "entrega de quadros exige captura em andamento (estado atual: {:?}).",
                active.session.state
            )));
        }
        if active.session.has_suspension(SuspensionReason::AuthorizationRevoked) {
            return Err(CaptureError::unauthorized(
                "autorização revogada — entrega de quadros bloqueada.",
            ));
        }
        if self.authorization_revoked(&active.source) {
            return Err(CaptureError::unauthorized(
                "autorização revogada — seleção alterada; entrega de quadros bloqueada.",
            ));
        }
        Ok(())
    }

    /// Revalidação COMPLETA da autorização contra um snapshot atômico
    /// atual (Fase 08.3, item 8): identidade completa + geração da
    /// seleção + estado TRACKING. Usada imediatamente antes da criação
    /// e da confirmação da sessão gráfica — uma seleção trocada no
    /// intervalo invalida a operação antes de qualquer quadro.
    fn authorization_check(&self, source: &AuthorizedSource) -> CaptureResult<()> {
        let snapshot = self
            .window_manager
            .selected_source_snapshot()
            .map_err(|err| CaptureError::invalid_source(format!("não foi possível revalidar a origem: {err}")))?
            .ok_or_else(|| {
                CaptureError::unauthorized("autorização revogada: nenhuma janela selecionada.")
            })?;
        if !snapshot_matches(source, &snapshot) {
            return Err(CaptureError::unauthorized(
                "identidade ou seleção alterada — autorização invalidada.",
            ));
        }
        if snapshot.state != WindowTrackingState::Tracking {
            return Err(CaptureError::invalid_source(format!(
                "origem em estado {:?} — a captura exige uma janela válida e disponível.",
                snapshot.state
            )));
        }
        Ok(())
    }

    /// Revalidação NATIVA da origem (Fase 08.5, item 9): consulta
    /// FRESCA ao Windows via Window Manager (`revalidate_selected_native`
    /// — releitura nativa por HWND + atualização do inventário) ANTES de
    /// comparar com a autorização armazenada. O snapshot interno sozinho
    /// não basta antes de criar a sessão gráfica: ele pode estar
    /// defasado (janela encerrada ou processo recriado depois da última
    /// descoberta, sem que o inventário saiba). Identidade nativa
    /// alterada (HWND reutilizado, PID ou horário de criação do processo
    /// divergente, janela encerrada) → captura REJEITADA, antes de
    /// qualquer alocação gráfica. Usada em `start_inner`, imediatamente
    /// antes da criação e da confirmação da sessão gráfica.
    fn authorization_check_native(&self, source: &AuthorizedSource) -> CaptureResult<()> {
        match revalidate_source_native(&self.window_manager, source) {
            SourceCheck::Ok { .. } => Ok(()),
            SourceCheck::Minimized => Err(CaptureError::invalid_source(
                "janela minimizada na revalidação nativa: a captura está suspensa até a restauração.",
            )),
            SourceCheck::Unavailable => Err(CaptureError::invalid_source(
                "janela indisponível na revalidação nativa: a superfície ou a geometria não pode ser capturada.",
            )),
            SourceCheck::Lost => Err(CaptureError::unauthorized(
                "janela encerrada na revalidação nativa: selecione e autorize novamente.",
            )),
            SourceCheck::IdentityChanged => Err(CaptureError::unauthorized(
                "identidade nativa alterada antes da criação da sessão gráfica — captura rejeitada.",
            )),
            SourceCheck::Revoked => Err(CaptureError::unauthorized(
                "autorização revogada na revalidação nativa: nenhuma janela selecionada.",
            )),
        }
    }

    /// Revogação por mudança de seleção (Fase 08.3, item 8): mecanismo
    /// interno de revogação associado às mudanças de seleção, sem
    /// depender do próximo tick — uma única leitura atômica da geração
    /// da seleção. Usado no caminho quente (`poll_frame`,
    /// `get_preview_frame`): a entrega de quadros é impedida assim que
    /// a autorização deixa de ser válida.
    fn authorization_revoked(&self, source: &AuthorizedSource) -> bool {
        self.window_manager.selection_generation() != source.selection_generation
    }

    /// Portão CENTRAL de autorização das transições para CAPTURING
    /// (Fase 08.3, item 9): UM único ponto de decisão usado por
    /// `resume`, `tick` (retomada automática) e `resume_if_recovered` —
    /// sem critérios diferentes por método.
    ///
    /// Exige: nenhum motivo de suspensão restante, pressão operacional
    /// sem suspensão, pressão crítica previamente confirmada preservada
    /// sob perda de telemetria, e autorização ainda válida (snapshot
    /// completo). A pausa manual é liberada PELO chamador (`resume`)
    /// antes do portão — aqui ela ainda conta como bloqueio, para que
    /// nenhuma retomada automática a anule.
    fn authorize_capturing(
        &self,
        inner: &CaptureInner,
        session: &CaptureSession,
        source: &AuthorizedSource,
    ) -> CaptureResult<()> {
        if !session.can_resume() {
            let mut reasons: Vec<&str> =
                session.suspension_reasons.iter().map(|r| r.label()).collect();
            reasons.sort_unstable();
            return Err(CaptureError::invalid_state(format!(
                "transição para CAPTURING bloqueada: motivos de suspensão ativos ({}).",
                reasons.join(", ")
            )));
        }
        if inner.resource_state.suspends_capture() {
            return Err(CaptureError::invalid_state(format!(
                "transição para CAPTURING bloqueada: pressão operacional {:?}.",
                inner.resource_state
            )));
        }
        if inner.telemetry != TelemetryAvailability::Available {
            if let Some(last) = inner.last_confirmed_pressure {
                if last.suspends_capture() {
                    return Err(CaptureError::invalid_state(
                        "transição para CAPTURING bloqueada: pressão crítica confirmada antes da perda de telemetria.",
                    ));
                }
            }
        }
        self.authorization_check(source)
    }

    /// Valida a admissão de uma configuração contra o teto global e
    /// contra o orçamento CONCEDIDO (Fase 08.3, item 10; Fase 08.4,
    /// item 6: a admissão usa a POLÍTICA CENTRAL — a configuração
    /// efetiva já nasce validada contra o orçamento, e a redução por
    /// orçamento acontece dentro da política, não aqui).
    ///
    /// Ordem: política central (perfil + pressão + telemetria +
    /// orçamento concedido + dimensões nativas) → teto global de
    /// segurança (256 MiB) sobre a configuração autorizada → admissão.
    /// O custo inclui frame pool, staging, buffers processados e prévia,
    /// com matemática com checagem de overflow.
    fn admission_for(
        &self,
        inner: &CaptureInner,
        width: u32,
        height: u32,
        requested: &CaptureConfig,
    ) -> Admission {
        let effective = match self.resolve_effective(inner, requested, width, height) {
            EffectiveConfigDecision::Authorized(config) => config,
            EffectiveConfigDecision::OverBudget(_) => {
                return Admission::Rejected(
                    "orçamento concedido insuficiente para a sessão (nem a configuração reduzida cabe no orçamento)."
                        .to_string(),
                );
            }
        };
        if estimate_session_bytes(width, height, &effective).is_none() {
            return Admission::Rejected(format!(
                "custo estimado da captura ({}x{} + buffers) excede o orçamento de {} MiB.",
                width,
                height,
                super::capture_types::MAX_CAPTURE_BYTES / (1024 * 1024)
            ));
        }
        let Some(cost) = estimate_session_cost(width, height, &effective) else {
            return Admission::Rejected(
                "custo estimado da captura com overflow — admissão recusada.".to_string(),
            );
        };
        Admission::Admitted(effective, cost)
    }

    /// Encerra uma sessão ativa com erro controlado, sem abandoná-la
    /// (Fase 08.3, item 12): transição para Error, parada do provedor,
    /// limpeza de buffers/transporte, LIBERAÇÃO DA RESERVA de recursos
    /// e eventos `error` + `session-ended`. O chamador (`tick` /
    /// `poll_cycle`) não restaura a sessão em `inner.active` quando o
    /// poll devolve `Ended`.
    fn end_active_with_error(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        reason: &str,
        events: &mut Vec<CaptureEventPayload>,
    ) {
        self.record_error(inner, reason.to_string());
        self.apply_transition(inner, &mut active.session, CaptureState::Error, reason, events);
        if let Err(stop_err) = active.handle.stop() {
            self.record_error(inner, format!("falha ao parar provedor de captura: {stop_err}"));
        }
        active.buffer.clear();
        active.transport.clear();
        inner.active_reservation = None;
        inner.last_ended = Some(session_info(&active.session));
        let revision = self.revision();
        events.push(CaptureEventPayload {
            event: CaptureEventKind::Error,
            revision,
            session_id: Some(active.session.session_id.clone()),
            state: Some(CaptureState::Error),
            statistics: None,
            config: None,
            reason: Some(reason.to_string()),
            at: format_rfc3339(SystemTime::now()),
        });
        events.push(CaptureEventPayload {
            event: CaptureEventKind::SessionEnded,
            revision,
            session_id: Some(active.session.session_id.clone()),
            state: Some(CaptureState::Error),
            statistics: None,
            config: None,
            reason: Some(reason.to_string()),
            at: format_rfc3339(SystemTime::now()),
        });
    }

    /// Tenta retomar uma sessão suspensa sem motivos restantes (item 6).
    ///
    /// Revalida a autorização fora do bloqueio e verifica (id, geração)
    /// após o bloqueio — uma sessão substituída no intervalo descarta a
    /// operação antiga. A decisão final usa o portão central
    /// (`authorize_capturing`, Fase 08.3 item 9): TODOS os motivos de
    /// suspensão, a pressão operacional e a autorização são revalidados
    /// juntos, imediatamente antes da transição para CAPTURING.
    /// Retorna `true` quando retomou.
    fn resume_if_recovered(&self) -> bool {
        let (session_id, generation, authorization) = {
            let inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return false,
            };
            let Some(active) = inner.active.as_ref() else {
                return false;
            };
            if active.session.state != CaptureState::Suspended || !active.session.can_resume() {
                return false;
            }
            (
                active.session.session_id.clone(),
                active.session.generation,
                active.source.clone(),
            )
        };
        if !matches!(
            revalidate_source(&self.window_manager, &authorization),
            SourceCheck::Ok { .. }
        ) {
            return false;
        }
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let Some(active) = inner.active.as_ref() else {
            return false;
        };
        if active.session.session_id != session_id || active.session.generation != generation {
            return false;
        }
        if active.session.state != CaptureState::Suspended {
            return false;
        }
        // Portão central (item 9): revalida TODOS os motivos de
        // suspensão, a pressão e a autorização antes de aplicar CAPTURING.
        if self
            .authorize_capturing(&inner, &active.session, &active.source)
            .is_err()
        {
            return false;
        }
        let mut events = Vec::new();
        self.apply_active_transition(
            &mut inner,
            CaptureState::Capturing,
            "retomada gradual após recuperação de recursos.",
            &mut events,
        );
        drop(inner);
        self.emit_all(events);
        true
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
        // Fase 08.3 (item 10): o encerramento libera a reserva de RAM/VRAM.
        inner.active_reservation = None;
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

    /// Inicia uma sessão autorizada SEM vínculo de admissão.
    ///
    /// Exige `authorized: true` — a seleção de uma janela NUNCA inicia
    /// captura automaticamente. Uma única sessão ativa por vez.
    ///
    /// Auditoria Fase 08.6 (item 7.1) — USO EXCLUSIVO DE TESTES E DO
    /// BENCHMARK NATIVO. Este método simplificado NÃO faz parte do
    /// caminho de produção: o IPC de produção (`capture_start`, em
    /// `main.rs`) REJEITA o início sem Admission ID válido e nunca
    /// chama este método — o caminho de produção é
    /// `start_with_admission`, via `capture_start` com o `admission_id`
    /// da tentativa registrada por `request_admission`. Este método NÃO
    /// consome a tentativa pendente, quando existe, e NÃO transfere
    /// nenhuma concessão pré-sessão (o consumo implícito enfraquecia
    /// a vinculação entre concessão e tentativa).
    pub fn start_without_admission_for_tests(
        &self,
        window_id: &str,
        config: Option<CaptureConfig>,
        authorized: bool,
    ) -> CaptureResult<CaptureSessionInfo> {
        self.start_inner(window_id, config, authorized, None)
    }

    /// Inicia uma sessão a partir de uma tentativa de admissão
    /// (Fase 08.5, item 7; Fase 08.6, item 6): a tentativa precisa
    /// existir, ser da mesma janela e ainda estar pendente — a
    /// configuração SOLICITADA da tentativa é usada (nunca a efetiva
    /// degradada de outra tentativa) e a concessão vinculada à tentativa
    /// é transferida para a sessão criada. A tentativa é consumida
    /// (sucesso ou falha do início). Tentativa desconhecida, cancelada,
    /// consumida ou de outra janela → erro, nunca consumo silencioso:
    /// o cancelamento é verificado novamente no intervalo entre a
    /// aplicação da concessão e esta chamada (a tentativa é retirada
    /// sob o bloqueio interno e o bloqueio é mantido por todo o início
    /// — ver `start_inner`).
    pub fn start_with_admission(
        &self,
        admission_id: &str,
        window_id: &str,
        authorized: bool,
    ) -> CaptureResult<CaptureSessionInfo> {
        self.start_inner(window_id, None, authorized, Some(admission_id))
    }

    /// Registra uma tentativa única de admissão pré-sessão
    /// (Fase 08.5, item 7; Fase 08.6, item 6): solicitação autorizada →
    /// Admission ID → negociação de recursos (a concessão chega depois,
    /// via `set_granted_budget` com o `admission_id`) → sessão criada
    /// (`start_with_admission`, que transfere a reserva) ou início
    /// cancelado (`cancel_admission`, que invalida a reserva).
    /// Só existe UMA tentativa pendente por vez: uma nova tentativa
    /// substitui a anterior (registrado no diagnóstico). O custo
    /// devolvido é o da configuração SOLICITADA nas dimensões nativas
    /// da origem — o dado de entrada da negociação.
    pub fn request_admission(
        &self,
        window_id: &str,
        config: Option<CaptureConfig>,
        authorized: bool,
    ) -> CaptureResult<AdmissionInfo> {
        if !authorized {
            return Err(CaptureError::unauthorized(
                "a admissão exige autorização explícita do usuário. Selecione uma janela na página Janelas e autorize a captura antes de iniciar.",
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
        let cost = estimate_session_cost(source.width, source.height, &requested).ok_or_else(|| {
            CaptureError::new(
                CaptureErrorKind::ResourceExhausted,
                "custo estimado da captura com overflow — admissão recusada.",
            )
        })?;
        if estimate_session_bytes(source.width, source.height, &requested).is_none() {
            return Err(CaptureError::new(
                CaptureErrorKind::ResourceExhausted,
                format!(
                    "custo estimado da captura ({}x{} + buffers) excede o orçamento de {} MiB.",
                    source.width,
                    source.height,
                    super::capture_types::MAX_CAPTURE_BYTES / (1024 * 1024)
                ),
            ));
        }
        let admission_id = new_admission_id();
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        if let Some(previous) = inner.pending_admission.replace(PendingAdmission {
            admission_id: admission_id.clone(),
            window_id: window_id.to_string(),
            requested: requested.clone(),
            budget: None,
        }) {
            self.record_error(
                &mut inner,
                format!(
                    "tentativa de admissão anterior ({}) substituída pela nova tentativa ({}).",
                    previous.admission_id, admission_id
                ),
            );
        }
        Ok(AdmissionInfo {
            admission_id,
            window_id: window_id.to_string(),
            requested,
            ram_bytes: cost.ram_bytes,
            vram_bytes: cost.vram_bytes,
        })
    }

    /// Cancela uma tentativa de admissão pendente (Fase 08.5, item 7):
    /// a reserva negociada para a tentativa é INVALIDADA — a concessão
    /// vinculada não pode mais ser transferida para nenhuma sessão.
    /// Tentativa desconhecida ou já consumida/invalidada → erro.
    pub fn cancel_admission(&self, admission_id: &str) -> CaptureResult<()> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let matches = inner
            .pending_admission
            .as_ref()
            .is_some_and(|pending| pending.admission_id == admission_id);
        if !matches {
            return Err(CaptureError::invalid_argument(format!(
                "tentativa de admissão {admission_id} desconhecida ou já invalidada."
            )));
        }
        inner.pending_admission = None;
        self.record_error(
            &mut inner,
            format!("tentativa de admissão {admission_id} cancelada: reserva pré-sessão invalidada."),
        );
        Ok(())
    }

    /// Admission ID da tentativa pendente, quando existe (Fase 08.5,
    /// item 7) — diagnóstico e testes.
    pub fn pending_admission_id(&self) -> Option<String> {
        self.inner
            .lock()
            .map(|g| g.pending_admission.as_ref().map(|p| p.admission_id.clone()))
            .unwrap_or(None)
    }

    /// Núcleo do início de sessão, compartilhado por
    /// `start_without_admission_for_tests` (sem vínculo de admissão —
    /// exclusivo de testes/benchmark) e `start_with_admission`
    /// (tentativa explícita — caminho de produção).
    ///
    /// Fase 08.6 (item 6): a tentativa é resolvida SOMENTE pelo
    /// Admission ID explícito. `start_without_admission_for_tests` sem id NUNCA consome a tentativa
    /// pendente (não há consumo implícito); `start_with_admission`
    /// exige a tentativa registrada, da mesma janela, ainda pendente —
    /// tentativa desconhecida, cancelada, consumida ou de outra janela
    /// é erro, nunca consumo silencioso. A tentativa é consumida aqui
    /// (sucesso ou falha do início): uma tentativa é UMA tentativa,
    /// nunca reutilizada.
    ///
    /// O cancelamento é verificado novamente por construção: a tentativa
    /// é retirada (`take`) sob o bloqueio interno no início desta função
    /// e o bloqueio é mantido por TODO o início (criação e confirmação
    /// da sessão gráfica) — `cancel_admission` precisa do mesmo bloqueio
    /// e nunca se interpõe entre a retirada e a confirmação. Um
    /// cancelamento anterior à chamada encontra a tentativa já ausente
    /// e o início é rejeitado; um cancelamento posterior encontra a
    /// tentativa já consumida. Uma tentativa cancelada nunca é consumida
    /// por chamada posterior.
    fn start_inner(
        &self,
        window_id: &str,
        config: Option<CaptureConfig>,
        authorized: bool,
        admission_id: Option<&str>,
    ) -> CaptureResult<CaptureSessionInfo> {
        if !authorized {
            return Err(CaptureError::unauthorized(
                "a captura exige autorização explícita do usuário. Selecione uma janela na página Janelas e autorize a captura antes de iniciar.",
            ));
        }
        if window_id.trim().is_empty() {
            return Err(CaptureError::invalid_argument("window_id não pode ser vazio."));
        }
        // Validação da origem ANTES de travar o manager (o validador só
        // trava o Window Manager — sem dependência reversa).
        let source = validate_source(&self.window_manager, window_id)?;
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        // Fase 08.6 (item 6): resolve a tentativa de admissão SOMENTE
        // pelo Admission ID explícito. Tentativa EXPLÍCITA precisa
        // existir e ser da mesma janela (senão, erro — a tentativa de
        // outra janela não é consumida). Sem id
        // (`start_without_admission_for_tests`), NENHUMA
        // tentativa é tocada: uma tentativa pendente continua pendente
        // (cancelável por `cancel_admission`, substituível por um novo
        // `request_admission`) e nenhuma concessão pré-sessão vaza para
        // esta sessão. A tentativa é consumida aqui (sucesso ou falha
        // do início): uma tentativa é UMA tentativa, nunca reutilizada.
        let mut pending: Option<PendingAdmission> = None;
        if let Some(id) = admission_id {
            let matches = inner.pending_admission.as_ref().is_some_and(|p| {
                p.admission_id == id && p.window_id == window_id
            });
            if !matches {
                return Err(CaptureError::invalid_argument(format!(
                    "tentativa de admissão {id} desconhecida, já consumida, cancelada ou de outra janela."
                )));
            }
            pending = inner.pending_admission.take();
        }
        // A configuração SOLICITADA da tentativa é o dado de entrada da
        // política central — preservada como solicitada, nunca
        // sobrescrita pela configuração efetiva (degradada) de outra
        // tentativa ou de uma sessão anterior.
        let requested = match &pending {
            Some(attempt) => attempt.requested.clone(),
            None => config.unwrap_or_default(),
        };
        requested.validate().map_err(CaptureError::invalid_argument)?;
        // Fase 08.1 (item 6/11): o orçamento não permite iniciar novas
        // capturas sob pressão crítica ou com o motor de recursos em erro
        // — política conservadora.
        if inner.resource_state.suspends_capture() {
            return Err(CaptureError::new(
                CaptureErrorKind::ResourceExhausted,
                format!(
                    "orçamento de recursos não permite iniciar a captura (estado operacional {:?}).",
                    inner.resource_state
                ),
            ));
        }
        // Fase 08.3 (item 5): telemetria indisponível OU DESCONHECIDA
        // NÃO bloqueia o início (modo degradado), MAS uma pressão
        // crítica previamente confirmada permanece bloqueada até
        // recuperação confiável — a falta de telemetria nunca apaga uma
        // suspensão confirmada.
        if inner.telemetry != TelemetryAvailability::Available {
            if let Some(last) = inner.last_confirmed_pressure {
                if last.suspends_capture() {
                    return Err(CaptureError::new(
                        CaptureErrorKind::ResourceExhausted,
                        format!(
                            "orçamento de recursos não permite iniciar a captura (pressão crítica {:?} confirmada antes da perda de telemetria).",
                            last
                        ),
                    ));
                }
            }
        }
        // v0.8.2 (modo degradado): a falta de telemetria NÃO bloqueia o
        // início — o espelhamento é nativo (WGC) e funciona sem o
        // backend Python; a interface exibe o aviso. O bloqueio acima
        // continua valendo para pressão crítica confirmada.
        if let Some(active) = inner.active.as_ref() {
            if !active.session.is_terminal() {
                return Err(CaptureError::already_active(&active.session.session_id));
            }
        }
        // Fase 08.4 (item 7.2): uma concessão IDENTIFICADA armazenada
        // pertence SEMPRE a uma sessão anterior — o id de uma sessão nova
        // é único e nunca coincide com ela. O orçamento antigo NÃO é
        // reutilizado: é descartado antes da admissão (a revisão
        // aplicada também zera — a ordenação é por sessão). Concessões
        // legadas (sem identidade) seguem valendo para a sessão nova.
        if inner.granted_budget.is_identified() {
            self.record_error(
                &mut inner,
                "concessão de orçamento de sessão anterior descartada: o orçamento antigo não é reutilizado pela nova sessão.".to_string(),
            );
            inner.granted_budget = ResourceBudget::unknown();
        }
        // Fase 08.5 (item 7): a concessão vinculada à tentativa de
        // admissão consumida passa a ser o orçamento da sessão — a
        // admissão abaixo já é avaliada contra ela.
        //
        // Auditoria Fase 08.6 (item 7.1) — ÚLTIMA revalidação da
        // concessão ANTES de utilizá-la: entre o armazenamento da
        // concessão e este ponto o backend pode ter desconectado ou
        // reiniciado com outra instância. A concessão é comparada AQUI
        // com a instância vigente NESTE momento: divergente, ou sem
        // instância vigente para validá-la, → DESCARTADA (nunca
        // transferida para a sessão) e o início segue contra o teto
        // global / política conservadora, sem presumir recursos que o
        // backend que a cunhou não pode mais garantir. O descarte é
        // registrado no diagnóstico; a tentativa continua consumida
        // (uma tentativa é UMA tentativa).
        //
        // Auditoria de encerramento da Fase 08 (seção 4.2): o descarte
        // por perda do backend invalida TAMBÉM a confirmação anterior
        // da telemetria — sem ela, a admissão abaixo resolve pela
        // política central com os limites conservadores (10 FPS, até
        // 2 buffers) até receber dados confiáveis, em vez de manter o
        // perfil cheio (30 FPS) com dados que o backend desconectado
        // não pode mais confirmar. Não se reconstrói a negociação de
        // recursos: só a concessão é descartada e a telemetria é
        // invalidada.
        let pending_grant = pending.and_then(|attempt| attempt.budget);
        let pending_grant = match &pending_grant {
            Some(grant) if self.grant_from_disconnected_backend(grant) => {
                let reason = format!(
                    "concessão da tentativa descartada no início: instância concedente {} divergente da instância vigente do backend (ou backend desconectado) — início segue sem a concessão, com a telemetria invalidada (política conservadora).",
                    grant.backend_session_id.as_deref().unwrap_or("desconhecida"),
                );
                self.record_error(&mut inner, reason);
                Self::invalidate_telemetry_after_backend_loss(&mut inner);
                None
            }
            grant => grant.clone(),
        };
        if let Some(grant) = &pending_grant {
            inner.granted_budget = grant.clone();
        }
        inner.last_budget_revision = 0;
        let generation = self.session_generation.fetch_add(1, Ordering::SeqCst) + 1;
        // Fase 08.3 (item 10) + Fase 08.4 (item 6): o custo da captura
        // nativa é validado ANTES de criar a sessão — contra o teto
        // global de segurança E contra o orçamento CONCEDIDO (RAM/VRAM
        // separadas), pela POLÍTICA CENTRAL. Orçamento insuficiente →
        // configuração reduzida, ou rejeição.
        let (effective, admitted_cost) =
            match self.admission_for(&inner, source.width, source.height, &requested) {
                Admission::Admitted(config, cost) => (config, cost),
                Admission::Rejected(reason) => {
                    // Fase 08.6 (item 6): admissão rejeitada → a reserva
                    // da tentativa é liberada (não fica retida).
                    Self::release_failed_start_grant(&mut inner);
                    return Err(CaptureError::new(CaptureErrorKind::ResourceExhausted, reason));
                }
            };
        // O buffer é criado ANTES de qualquer sessão nativa: se a
        // configuração fosse inválida aqui, nenhuma sessão seria iniciada
        // (e nenhum handle ficaria abandonado). O teto de bytes é a
        // memória dos buffers processados (item 12).
        let buffer_bytes =
            effective.max_buffers as u64 * frame_buffer_bytes(effective.max_width, effective.max_height);
        let buffer = match FrameBuffer::with_budget(effective.max_buffers, buffer_bytes) {
            Ok(buffer) => buffer,
            Err(err) => {
                // Fase 08.6 (item 6): falha na criação do buffer → a
                // reserva da tentativa é liberada.
                Self::release_failed_start_grant(&mut inner);
                return Err(CaptureError::invalid_argument(err.to_string()));
            }
        };
        let mut session = CaptureSession::new(
            source.window_id.clone(),
            Some(source.title.clone()),
            generation,
            effective.clone(),
            source.revision,
        );
        let mut events = Vec::new();
        self.apply_transition(&mut inner, &mut session, CaptureState::Validating, "origem autorizada validada.", &mut events);
        // Fase 08.3 (item 8) + Fase 08.5 (item 9): revalidação NATIVA
        // imediatamente antes da criação da sessão gráfica — consulta
        // fresca ao Windows, não só o snapshot interno. Uma troca de
        // seleção ou identidade nativa alterada entre a validação
        // inicial e este ponto invalida o início.
        if let Err(err) = self.authorization_check_native(&source) {
            let reason = format!("autorização alterada antes da criação da sessão gráfica: {err}");
            self.record_error(&mut inner, reason.clone());
            self.apply_transition(&mut inner, &mut session, CaptureState::Error, &reason, &mut events);
            self.emit_all(events);
            // Fase 08.6 (item 6): falha de inicialização → a reserva da
            // tentativa é liberada.
            Self::release_failed_start_grant(&mut inner);
            return Err(err);
        }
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
                // Fase 08.6 (item 6): falha de inicialização → a reserva
                // da tentativa é liberada.
                Self::release_failed_start_grant(&mut inner);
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
            // Fase 08.6 (item 6): falha de inicialização → a reserva da
            // tentativa é liberada.
            Self::release_failed_start_grant(&mut inner);
            return Err(CaptureError::initialization_failed(reason));
        }
        // Fase 08.3 (itens 8–9) + Fase 08.5 (item 9): revalidação NATIVA
        // imediatamente antes da CONFIRMAÇÃO da sessão gráfica + portão
        // central de autorização da transição para CAPTURING (os mesmos
        // critérios de `resume`/`tick`/`resume_if_recovered`).
        if let Err(err) = self.authorization_check_native(&source) {
            let reason = format!("autorização alterada antes da confirmação da sessão gráfica: {err}");
            self.record_error(&mut inner, reason.clone());
            let _ = handle.stop();
            self.apply_transition(&mut inner, &mut session, CaptureState::Error, &reason, &mut events);
            self.emit_all(events);
            // Fase 08.6 (item 6): falha de inicialização → a reserva da
            // tentativa é liberada.
            Self::release_failed_start_grant(&mut inner);
            return Err(err);
        }
        if let Err(err) = self.authorize_capturing(&inner, &session, &source) {
            let reason = format!("início bloqueado pelo portão central de autorização: {err}");
            self.record_error(&mut inner, reason.clone());
            let _ = handle.stop();
            self.apply_transition(&mut inner, &mut session, CaptureState::Error, &reason, &mut events);
            self.emit_all(events);
            // Fase 08.6 (item 6): falha de inicialização → a reserva da
            // tentativa é liberada.
            Self::release_failed_start_grant(&mut inner);
            return Err(err);
        }
        self.apply_transition(&mut inner, &mut session, CaptureState::Capturing, "recebendo quadros válidos.", &mut events);
        let mut stats = CaptureStatisticsEngine::new(effective.max_buffers as u32);
        stats.set_session_start(Instant::now());
        let info = session_info(&session);
        let session_id = session.session_id.clone();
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
            config_generation: request.geometry_revision,
            // Fase 08.5 (item 9): a geração processada nasce igual à
            // nativa — o primeiro quadro processado pertence às duas.
            processed_generation: request.geometry_revision,
            next_reconfigure_retry: None,
            last_stats_emit: None,
            pool_error_since: None,
            pool_error_diagnosed: false,
            pool_recovery_cooldown_until: None,
            provider_reconfigured_at: None,
        });
        // Fase 08.5 (item 7): a reserva da tentativa é TRANSFERIDA para
        // a sessão criada — a concessão passa a identificar a sessão
        // (id + geração) e deixa de identificar a tentativa.
        if let Some(grant) = pending_grant {
            if let Some(revision) = grant.budget_revision {
                inner.last_budget_revision = revision;
            }
            if let Some(backend) = &grant.backend_session_id {
                inner.seen_backend_session_ids.insert(backend.clone());
                inner.last_backend_session_id = Some(backend.clone());
            }
            inner.granted_budget = ResourceBudget {
                session_id: Some(session_id),
                session_generation: Some(generation),
                admission_id: None,
                ..grant
            };
        }
        // Fase 08.3 (item 10): a reserva admitida fica registrada até o
        // encerramento da sessão.
        inner.active_reservation = Some(admitted_cost);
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
        active.session.add_suspension(SuspensionReason::ManualPause);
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
        // Fase 08.1 (item 6): a retomada manual é bloqueada quando o
        // orçamento não permite (pressão crítica confirmada) — a pausa
        // manual não fura a política conservadora. v0.8.2: a falta de
        // telemetria NÃO bloqueia a retomada (modo degradado).
        if active.session.has_suspension(SuspensionReason::CriticalPressure) {
            return Err(CaptureError::invalid_state(
                "retomada bloqueada: pressão crítica de recursos.",
            ));
        }
        // Retomada autorizada (item 25): a origem é revalidada — uma
        // autorização revogada ou identidade alterada não retoma.
        // Captura (id, geração, autorização) ANTES de liberar o bloqueio:
        // outra sessão pode ter sido iniciada no intervalo (item 10) e a
        // operação antiga deve ser descartada.
        let session_id = active.session.session_id.clone();
        let generation = active.session.generation;
        let authorization = active.source.clone();
        drop(inner);
        let check = revalidate_source(&self.window_manager, &authorization);
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(mut active) = inner.active.take() else {
            return Err(CaptureError::session_not_found());
        };
        // A sessão pode ter sido substituída enquanto a revalidação rodava:
        // a operação antiga é descartada, nunca aplicada à sessão nova.
        if active.session.session_id != session_id || active.session.generation != generation {
            let state = active.session.state;
            inner.active = Some(active);
            return Err(CaptureError::invalid_state(format!(
                "retomada descartada: a sessão foi substituída durante a revalidação (estado atual: {state:?})."
            )));
        }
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
        // Fase 08.1 (item 9): a geometria pode ter mudado durante a
        // pausa — a reconfiguração acontece ANTES da retomada. O bloqueio
        // nunca é liberado aqui, então a sessão em mãos continua sendo a
        // mesma após a reconfiguração.
        if let SourceCheck::Ok { width, height, revision } = check {
            if (width, height) != (active.source.width, active.source.height) {
                let mut events = Vec::new();
                let ok = self.reconfigure_for_geometry(&mut inner, &mut active, width, height, revision, &mut events);
                if !ok {
                    // Falha: permanece Paused, com o motivo registrado.
                    inner.active = Some(active);
                    drop(inner);
                    self.emit_all(events);
                    return Err(CaptureError::device_failed(
                        "reconfiguração antes da retomada falhou; a captura permanece pausada.",
                    ));
                }
                self.emit_all(events);
            }
        }
        // Fase 08.3 (item 9): a retomada explícita do usuário libera a
        // pausa manual — mas TODOS os demais motivos de suspensão são
        // revalidados pelo portão central IMEDIATAMENTE antes de aplicar
        // CAPTURING (cenário do PDF: o Resource Engine entra em CRITICAL
        // durante a revalidação → a retomada é impedida). Se o portão
        // negar, a pausa manual é restaurada e a sessão continua Paused;
        // se a autorização foi revogada, a sessão é encerrada com erro.
        active.session.manual_paused = false;
        active.session.clear_suspension(SuspensionReason::ManualPause);
        if let Err(err) = self.authorize_capturing(&inner, &active.session, &active.source) {
            if matches!(err.kind, CaptureErrorKind::Unauthorized) {
                let reason = err.message.clone();
                let mut events = Vec::new();
                self.finish_session_with_error(&mut inner, active, &reason, true, &mut events);
                drop(inner);
                self.emit_all(events);
                return Err(err);
            }
            active.session.manual_paused = true;
            active.session.add_suspension(SuspensionReason::ManualPause);
            inner.active = Some(active);
            return Err(err);
        }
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
                    telemetry_unavailable: true,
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
                self.effective_for_display(&inner, &inner.config_requested),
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
            // Fase 08.4 (item 8): `true` = telemetria NÃO confirmada
            // como disponível (desconhecida ou indisponível).
            telemetry_unavailable: inner.telemetry != TelemetryAvailability::Available,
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
                let allocated = self.allocated_bytes(&active);
                active.stats.set_buffer(usage, capacity, allocated);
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
            None => self.effective_for_display(&inner, &inner.config_requested),
        };
        (inner.config_requested.clone(), effective)
    }

    /// Atualiza parâmetros permitidos (item 19).
    ///
    /// A configuração efetiva é recalculada pela POLÍTICA CENTRAL
    /// (Fase 08.4, item 6) com a pressão atual, a telemetria e o
    /// orçamento concedido; FPS e buffers passam a valer imediatamente.
    /// As dimensões efetivas valem para a saída processada — o frame
    /// pool do provedor só é reconfigurado quando a GEOMETRIA da origem
    /// muda (item 17).
    pub fn update_config(&self, config: CaptureConfig) -> CaptureResult<CaptureConfig> {
        config.validate().map_err(CaptureError::invalid_argument)?;
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let requested = config.clone();
        // Fase 08.3 (item 10) + Fase 08.4 (item 6): a nova configuração
        // também é validada contra o orçamento concedido (com redução
        // ou rejeição) pela política central.
        let effective = match inner.active.as_ref() {
            Some(active) => {
                match self.admission_for(&inner, active.expected_width, active.expected_height, &requested)
                {
                    Admission::Admitted(config, _) => config,
                    Admission::Rejected(reason) => {
                        return Err(CaptureError::new(CaptureErrorKind::ResourceExhausted, reason));
                    }
                }
            }
            None => self.effective_for_display(&inner, &requested),
        };
        inner.config_requested = config;
        if let Some(active) = inner.active.as_mut() {
            Self::apply_effective_config(active, effective.clone());
            // Fase 08.1 (item 12): o teto de bytes acompanha a nova
            // configuração efetiva (aplicado em `apply_effective_config`).
            active.buffer.resize(effective.max_buffers)?;
            // Fase 08.4 (item 7.2): a reserva acompanha a nova
            // configuração efetiva.
            let reservation = Self::reservation_for(active);
            let allocated = self.allocated_bytes(active);
            active.stats.set_buffer(active.buffer.usage().0, active.buffer.usage().1, allocated);
            inner.active_reservation = reservation;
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
        // Fase 08.4 (item 11): as notas de encerramento registradas sem
        // bloqueio (timeouts) aparecem no diagnóstico junto com os erros
        // recentes — o timeout de encerramento é verificável sem depender
        // do bloqueio interno.
        let mut recent_errors: Vec<String> = inner.recent_errors.iter().cloned().collect();
        recent_errors.extend(self.shutdown_diagnostics.notes());
        CaptureDiagnostics {
            contract_version: super::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
            status,
            statistics,
            event_history: inner.transitions.iter().cloned().collect(),
            recent_errors,
            resource_state: inner.resource_state,
        }
    }

    /// Quadro mais recente para um consumidor (prévia visual, Vision
    /// Manager, futuros consumidores).
    ///
    /// Fase 08.4 (item 9): passa pelo PORTÃO CENTRAL de autorização —
    /// os MESMOS critérios da prévia visual (estado CAPTURING,
    /// revogação, identidade). Verificar só CAPTURING não basta: um
    /// consumidor com autorização revogada não recebe quadros por
    /// nenhum caminho.
    ///
    /// Fase 08.5 (item 9): a geração devolvida é a NATIVA (frame pool).
    /// Consumidores de quadros PROCESSADOS devem usar
    /// `latest_processed_frame_for_consumer`, que devolve as duas
    /// gerações para validar a correspondente antes de publicar.
    pub fn latest_frame_for_consumer(&self) -> Option<(u64, super::frame_buffer::FrameSlot)> {
        let inner = self.inner.lock().ok()?;
        let active = inner.active.as_ref()?;
        self.authorize_frame_delivery(active).ok()?;
        let slot = active.buffer.latest()?.clone();
        Some((active.config_generation, slot))
    }

    /// Quadro processado mais recente para um consumidor (Fase 08.5,
    /// item 9): devolve `(geração nativa, geração processada, quadro)`.
    /// O consumidor valida a geração PROCESSADA antes de publicar
    /// qualquer resultado derivado do quadro — um resultado calculado
    /// sobre um quadro de geração processada anterior (resolução de
    /// saída mudada no intervalo) é descartado, sem exigir recriação
    /// do frame pool. Passa pelo mesmo portão central de autorização.
    pub fn latest_processed_frame_for_consumer(
        &self,
    ) -> Option<(u64, u64, super::frame_buffer::FrameSlot)> {
        let inner = self.inner.lock().ok()?;
        let active = inner.active.as_ref()?;
        self.authorize_frame_delivery(active).ok()?;
        let slot = active.buffer.latest()?.clone();
        Some((active.config_generation, active.processed_generation, slot))
    }

    /// Identidade LEVE do quadro mais recente, SEM clonar pixels
    /// (Fase 08.6, item 8 — interface do Vision Manager).
    ///
    /// O Vision Manager valida a identidade do quadro que já tem em
    /// mãos sem clonar outro quadro inteiro só para verificar se ele
    /// ainda é o vigente: sessão, gerações, sequência do quadro mais
    /// recente retido e a autorização vigente segundo o portão central
    /// (`authorized`). `None` sem sessão ativa ou sem nenhum quadro
    /// retido ainda. Uma identidade com `authorized: false` continua
    /// identificando o quadro (para invalidar resultados pendentes),
    /// mas nenhum resultado derivado dela pode ser publicado.
    pub fn consumer_frame_identity(&self) -> Option<ConsumerFrameIdentity> {
        let inner = self.inner.lock().ok()?;
        let active = inner.active.as_ref()?;
        let slot = active.buffer.latest()?;
        Some(ConsumerFrameIdentity {
            capture_session_id: active.session.session_id.clone(),
            session_generation: active.session.generation,
            processed_generation: active.processed_generation,
            frame_sequence: slot.metadata.sequence,
            authorized: self.authorize_frame_delivery(active).is_ok(),
        })
    }

    /// Gerações da sessão ativa (Fase 08.5, item 9): `(nativa,
    /// processada)`. `None` sem sessão ativa.
    pub fn frame_generations(&self) -> Option<(u64, u64)> {
        self.inner.lock().ok()?.active.as_ref().map(|active| {
            (active.config_generation, active.processed_generation)
        })
    }

    /// Geração processada da sessão ativa (Fase 08.5, item 9). `None`
    /// sem sessão ativa.
    pub fn processed_generation(&self) -> Option<u64> {
        self.frame_generations().map(|(_, processed)| processed)
    }

    /// Prévia visual do transporte binário limitado (item 19).
    ///
    /// `None` quando não há sessão ou não há quadro novo (o frontend não
    /// redesenha à toa). Limitada a `PREVIEW_MAX_FPS` e às dimensões de
    /// prévia — nunca um fluxo contínuo de quadros completos.
    ///
    /// Fase 08.4 (item 9): a entrega passa pelo PORTÃO CENTRAL de
    /// autorização (o mesmo de `latest_frame_for_consumer`) — estado,
    /// revogação e identidade são verificados juntos antes de servir.
    pub fn get_preview_frame(&self) -> CaptureResult<Option<PreviewFrame>> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.as_mut() else {
            return Ok(None);
        };
        if self.authorize_frame_delivery(active).is_err() {
            return Ok(None);
        }
        let now = Instant::now();
        let preview = active.transport.take_preview(now);
        if let Some(served) = &preview {
            // Fase 08.3 (item 13): só um quadro SERVIDO pode ser
            // confirmado depois (`note_preview_presented` valida a
            // sequência contra este registro).
            active.stats.note_preview_served(served.metadata.sequence);
            active.stats.record_preview(now);
        }
        Ok(preview)
    }

    /// Aplica o estado operacional do Resource Management Engine (item 16).
    ///
    /// Fase 08.1 (item 6): os motivos de suspensão são SEPARADOS.
    /// - `CRITICAL`/`ERROR`: adicionam o motivo `CriticalPressure` e
    ///   suspendem a captura. O motivo só é liberado por `RECOVERING` —
    ///   o tick seguinte NUNCA retoma sozinho uma sessão sob pressão
    ///   crítica (o bug da Fase 08).
    /// - `RECOVERING`: libera o motivo de pressão crítica; a retomada
    ///   gradual só ocorre quando NENHUM motivo permanece e a
    ///   autorização continua válida (`resume_if_recovered`).
    /// - Uma pausa manual ou revogação de autorização NUNCA é anulada
    ///   automaticamente — nem pela recuperação de recursos.
    pub fn apply_resource_state(&self, state: ResourcePressure) -> CaptureResult<CaptureStatus> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        inner.resource_state = state;
        // Fase 08.3 (item 5): a pressão CONFIRMADA é registrada — é o
        // último estado confiável, usado quando a telemetria se perde.
        inner.last_confirmed_pressure = Some(state);
        let mut events = Vec::new();
        if inner.active.is_some() {
            let mut transition_reason: Option<&'static str> = None;
            if let Some(active) = inner.active.as_mut() {
                if state.suspends_capture() {
                    active.session.add_suspension(SuspensionReason::CriticalPressure);
                    if matches!(
                        active.session.state,
                        CaptureState::Capturing | CaptureState::Reconfiguring
                    ) {
                        transition_reason = Some(if state == ResourcePressure::Error {
                            "motor de recursos em erro (política conservadora)."
                        } else {
                            "pressão crítica de recursos."
                        });
                    }
                }
                if state == ResourcePressure::Recovering {
                    active.session.clear_suspension(SuspensionReason::CriticalPressure);
                }
            }
            // Fase 08.4 (item 6): a configuração efetiva é resolvida
            // pela POLÍTICA CENTRAL (a mesma de `tick` e
            // `set_granted_budget`) — a pressão nova nunca desfaz uma
            // redução por orçamento, e um orçamento insuficiente
            // suspende com `BudgetExceeded` mesmo sem pressão crítica.
            let requested = inner.config_requested.clone();
            let decision = inner.active.as_ref().map(|active| {
                self.resolve_effective(&inner, &requested, active.expected_width, active.expected_height)
            });
            let over_budget = matches!(decision, Some(EffectiveConfigDecision::OverBudget(_)));
            if let Some(decision) = decision {
                if let Some(active) = inner.active.as_mut() {
                    Self::apply_budget_decision(active, decision);
                }
                let reservation = inner.active.as_ref().and_then(Self::reservation_for);
                inner.active_reservation = reservation;
            }
            if transition_reason.is_none() && over_budget {
                let suspends = inner.active.as_ref().is_some_and(|a| {
                    matches!(a.session.state, CaptureState::Capturing | CaptureState::Reconfiguring)
                });
                if suspends {
                    transition_reason = Some("orçamento concedido insuficiente para a sessão ativa.");
                }
            }
            if let Some(reason) = transition_reason {
                self.apply_active_transition(&mut inner, CaptureState::Suspended, reason, &mut events);
            }
        }
        let try_resume = state == ResourcePressure::Recovering;
        drop(inner);
        self.emit_all(events);
        if try_resume {
            self.resume_if_recovered();
        }
        Ok(self.get_status())
    }

    /// Informa que o backend Python está sem telemetria fresca (ou que a
    /// telemetria voltou) (Fase 08.1, item 11; v0.8.2, modo degradado;
    /// Fase 08.3, item 5; Fase 08.4, item 8).
    ///
    /// A ausência de telemetria NUNCA é convertida em NORMAL — o estado
    /// real continua visível no `CaptureStatus.telemetry_unavailable`
    /// para a interface exibir o aviso. Mas a falta de telemetria, por si
    /// só, NÃO bloqueia novas capturas nem suspende a sessão ativa: o
    /// espelhamento é nativo (WGC) e funciona sem o backend Python.
    ///
    /// Fase 08.3 (item 5): a perda de telemetria REDUZ a configuração
    /// efetiva da sessão ativa (limites conservadores: 10 FPS, 416×416,
    /// 2 buffers) — o modo degradado deixa de ser só um aviso visual.
    /// Uma pressão crítica previamente confirmada permanece suspensa
    /// (nunca liberada por falta de dados). Quando a telemetria volta,
    /// a recuperação é GRADUAL (FPS ≤ 15 por 1 s) e uma retomada
    /// pendente pode ocorrer (`resume_if_recovered`).
    ///
    /// Fase 08.4 (item 8): a telemetria nasce DESCONHECIDA — a primeira
    /// confirmação (`unavailable: false`) NÃO abre janela de recuperação
    /// gradual (não há estado anterior a recuperar, só a confirmação
    /// inicial); a janela só vale para o retorno APÓS indisponibilidade
    /// confirmada.
    pub fn report_backend_unavailable(&self, unavailable: bool) -> CaptureResult<CaptureStatus> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let previous = inner.telemetry;
        inner.telemetry = if unavailable {
            TelemetryAvailability::Unavailable
        } else {
            TelemetryAvailability::Available
        };
        if unavailable {
            inner.telemetry_recovered_at = None;
            // Telemetria perdida: reduz a configuração efetiva da sessão
            // ativa e preserva a suspensão por pressão crítica confirmada.
            if inner.last_confirmed_pressure.map_or(false, |p| p.suspends_capture()) {
                if let Some(active) = inner.active.as_mut() {
                    active.session.add_suspension(SuspensionReason::CriticalPressure);
                }
            }
        } else if previous == TelemetryAvailability::Unavailable {
            // Telemetria de volta após indisponibilidade CONFIRMADA:
            // inicia a janela de recuperação gradual.
            inner.telemetry_recovered_at = Some(Instant::now());
        }
        // Fase 08.4 (item 6): a configuração efetiva é resolvida pela
        // POLÍTICA CENTRAL — a perda ou o retorno da telemetria nunca
        // desfaz uma redução por orçamento, e um orçamento insuficiente
        // suspende com `BudgetExceeded`.
        let mut events = Vec::new();
        if inner.active.is_some() {
            let requested = inner.config_requested.clone();
            let decision = inner.active.as_ref().map(|active| {
                self.resolve_effective(&inner, &requested, active.expected_width, active.expected_height)
            });
            let over_budget = matches!(decision, Some(EffectiveConfigDecision::OverBudget(_)));
            if let Some(decision) = decision {
                if let Some(active) = inner.active.as_mut() {
                    Self::apply_budget_decision(active, decision);
                }
                let reservation = inner.active.as_ref().and_then(Self::reservation_for);
                inner.active_reservation = reservation;
            }
            if over_budget {
                let suspends = inner.active.as_ref().is_some_and(|a| {
                    matches!(a.session.state, CaptureState::Capturing | CaptureState::Reconfiguring)
                });
                if suspends {
                    self.apply_active_transition(
                        &mut inner,
                        CaptureState::Suspended,
                        "orçamento concedido insuficiente para a sessão ativa.",
                        &mut events,
                    );
                }
            }
        }
        let try_resume = !unavailable;
        drop(inner);
        self.emit_all(events);
        if try_resume {
            self.resume_if_recovered();
        }
        Ok(self.get_status())
    }

    /// Define o orçamento de recursos CONCEDIDO pelo Resource Management
    /// Engine (Fase 08.3, item 10; Fase 08.4, itens 6 e 7.2; Fase 08.5,
    /// itens 6 e 7; Fase 08.6, itens 6, 7 e 9).
    ///
    /// Recebido via IPC (`capture_set_resource_budget`) quando o engine
    /// avalia e concede RAM/VRAM ao consumidor `visual_capture`.
    /// `None` = concessão desconhecida (nunca zero). A concessão carrega
    /// identidade (sessão, geração, revisão, sessão do backend,
    /// tentativa de admissão).
    ///
    /// Fase 08.5 (item 6): o retorno é o resultado EXPLÍCITO
    /// (`GrantOutcome`) — `applied`, `discarded` ou `rejected`, com
    /// motivo. O método NUNCA mais devolve sucesso genérico quando
    /// descarta uma concessão: o frontend SÓ registra aplicação quando
    /// o resultado é `applied`. Atenção: o comando IPC em `main.rs`
    /// ainda devolve `Ack { ok: true }` e DESCARTA este resultado — o
    /// contrato explícito só chega ao frontend quando o comando passar
    /// a devolver o `GrantOutcome` (ver relatório da Fase 08.5).
    ///
    /// - Concessão de sessão antiga, geração errada ou revisão obsoleta
    ///   → `discarded` (diagnóstico registrado, orçamento anterior
    ///   mantido).
    /// - Concessão vinculada a tentativa de admissão desconhecida ou já
    ///   invalidada → `rejected` (nada armazenado — Fase 08.6, item 6:
    ///   NÃO se cria tentativa implícita).
    /// - Concessão com `admission_id` (pré-sessão) → vinculada à
    ///   tentativa (`applied`, sem tocar na sessão ativa); a reserva é
    ///   transferida no `start_with_admission` ou invalidada no `cancel_admission`.
    /// - Concessão legada (sem identidade) só aplica quando não há
    ///   conflito com uma concessão identificada da sessão ativa.
    /// - Fase 08.6 (item 7): com o flag de produção ligado
    ///   (`set_require_full_grant_identity`), a concessão sem
    ///   identidade COMPLETA (`backend_session_id` + vínculo de sessão
    ///   ou de tentativa) é `rejected` — contratos simplificados só
    ///   valem para testes. A instância concedente é validada contra a
    ///   instância VIGENTE do Backend Bridge (ver
    ///   `check_grant_identity` / `store_admission_grant`).
    /// - Fase 08.6 (item 9): quando a VRAM concedida cai abaixo do
    ///   custo das superfícies gráficas MANTIDAS (frame pool + staging),
    ///   a suspensão NÃO basta — a sessão é ENCERRADA de forma
    ///   controlada e as superfícies são liberadas (o orçamento nunca é
    ///   considerado atendido só porque o processamento parou).
    ///
    /// Efeitos sobre a sessão ativa, pela POLÍTICA CENTRAL (item 6):
    /// - Orçamento suficiente → mantém a configuração autorizada.
    /// - Orçamento reduzido → reduz a configuração.
    /// - Orçamento insuficiente → suspende com `BudgetExceeded` (e
    ///   libera recursos quando necessário — a configuração reduzida é
    ///   aplicada enquanto suspensa).
    /// - Orçamento recuperado → reavalia a suspensão (limpa APENAS
    ///   `BudgetExceeded` — nunca outros motivos) e tenta a retomada
    ///   (`resume_if_recovered`); a pressão crítica e a pausa manual
    ///   continuam preservadas.
    pub fn set_granted_budget(&self, budget: ResourceBudget) -> CaptureResult<GrantOutcome> {
        // Fase 08.6 (item 7): identidade COMPLETA obrigatória no caminho
        // de produção (flag ligado em `main.rs`). A identidade completa
        // é: quem concedeu (`backend_session_id`) + para quem (sessão
        // com geração, ou tentativa de admissão). A revisão é ordenada
        // quando presente, mas NÃO é exigida aqui: o backend pode
        // conceder legitimamente sem revisão (primeira concessão), e a
        // ausência de revisão só desliga a ordenação — nunca a validação
        // de instância e de vínculo. Contratos simplificados (sem
        // identidade) continuam valendo nos testes (flag desligado).
        if self.require_full_grant_identity.load(Ordering::SeqCst)
            && !has_full_grant_identity(&budget)
        {
            let reason = "concessão sem identidade completa (exige backend_session_id + sessão com geração, ou tentativa de admissão) — rejeitada.".to_string();
            let mut inner = self.inner.lock().map_err(|_| {
                CaptureError::initialization_failed("estado do Capture Manager indisponível.")
            })?;
            self.record_error(&mut inner, format!("concessão de orçamento rejeitada: {reason}"));
            drop(inner);
            return Ok(GrantOutcome {
                outcome: GrantOutcomeKind::Rejected,
                status: self.get_status(),
                reason: Some(reason),
            });
        }
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        // Fase 08.5 (item 7): concessão pré-sessão vinculada a uma
        // tentativa única — nunca aplicada direto à sessão ativa.
        // Uma concessão que nomeia uma sessão NÃO pode ser vinculada a
        // uma tentativa, salvo quando nomeia a sessão ativa (caso em
        // que segue o caminho de sessão abaixo).
        if let Some(admission_id) = budget.admission_id.clone() {
            let names_other_session = match &budget.session_id {
                Some(session_id) => inner
                    .active
                    .as_ref()
                    .is_none_or(|active| active.session.session_id != *session_id),
                None => false,
            };
            if names_other_session {
                let reason = format!(
                    "concessão vinculada à tentativa {admission_id} nomeia uma sessão inexistente ou diferente da ativa."
                );
                self.record_error(&mut inner, format!("concessão de orçamento rejeitada: {reason}"));
                drop(inner);
                return Ok(GrantOutcome {
                    outcome: GrantOutcomeKind::Rejected,
                    status: self.get_status(),
                    reason: Some(reason),
                });
            }
            if budget.session_id.is_none() {
                let (outcome, reason) = self.store_admission_grant(&mut inner, admission_id, budget);
                drop(inner);
                return Ok(GrantOutcome { outcome, status: self.get_status(), reason });
            }
        }
        // Fase 08.4 (item 7.2) + Fase 08.5 (item 6): identidade, instância
        // do backend e revisão antes de qualquer aplicação — resposta de
        // sessão antiga, de backend anterior ou obsoleta é descartada.
        //
        // Auditoria de encerramento da Fase 08 (seção 4.2): o descarte
        // por PERDA do backend (`DiscardAfterBackendLoss` — desconexão
        // ou substituição da instância concedente, confirmada pela
        // fonte) invalida também a confirmação anterior da telemetria
        // e NÃO retorna cedo — a execução cai no bloco de re-resolução
        // abaixo com o orçamento ANTERIOR mantido, para que a sessão
        // ativa degrade IMEDIATAMENTE para os limites conservadores
        // (10 FPS, até 2 buffers) em vez de manter o perfil cheio com
        // dados que o backend perdido não pode mais confirmar. A
        // concessão descartada nunca é aplicada (`granted_budget` não é
        // tocado; a revisão também não). Os demais descartes retornam
        // cedo, sem tocar na telemetria nem na sessão ativa.
        let mut backend_lost = false;
        let mut discard_reason: Option<String> = None;
        match self.check_grant_identity(&mut inner, &budget) {
            GrantDecision::Discard(reason) => {
                self.record_error(
                    &mut inner,
                    format!("concessão de orçamento descartada: {reason}"),
                );
                drop(inner);
                return Ok(GrantOutcome {
                    outcome: GrantOutcomeKind::Discarded,
                    status: self.get_status(),
                    reason: Some(reason),
                });
            }
            GrantDecision::DiscardAfterBackendLoss(reason) => {
                Self::invalidate_telemetry_after_backend_loss(&mut inner);
                self.record_error(
                    &mut inner,
                    format!("concessão de orçamento descartada: {reason}"),
                );
                backend_lost = true;
                discard_reason = Some(reason);
            }
            GrantDecision::Apply => {
                if let Some(revision) = budget.budget_revision {
                    inner.last_budget_revision = revision;
                }
                inner.granted_budget = budget;
            }
        }
        // Decide com a sessão apenas emprestada; age depois, sem o
        // empréstimo (sem conflito de bloqueios).
        let requested = inner.config_requested.clone();
        let decision = inner.active.as_ref().map(|active| {
            self.resolve_effective(&inner, &requested, active.expected_width, active.expected_height)
        });
        let over_budget = matches!(decision, Some(EffectiveConfigDecision::OverBudget(_)));
        let had_budget_suspension = inner
            .active
            .as_ref()
            .is_some_and(|a| a.session.has_suspension(SuspensionReason::BudgetExceeded));
        let mut events = Vec::new();
        if let Some(decision) = decision {
            if let Some(active) = inner.active.as_mut() {
                Self::apply_budget_decision(active, decision);
            }
            let reservation = inner.active.as_ref().and_then(Self::reservation_for);
            inner.active_reservation = reservation;
        }
        if over_budget {
            let suspends = inner.active.as_ref().is_some_and(|a| {
                matches!(a.session.state, CaptureState::Capturing | CaptureState::Reconfiguring)
            });
            if suspends {
                self.apply_active_transition(
                    &mut inner,
                    CaptureState::Suspended,
                    "orçamento concedido insuficiente para a sessão ativa.",
                    &mut events,
                );
            }
        }
        // Fase 08.6 (item 9): a suspensão NÃO basta quando a VRAM
        // concedida fica abaixo do custo das superfícies MANTIDAS
        // (frame pool + staging) — o orçamento NÃO é considerado
        // atendido só porque o processamento parou: a sessão é
        // ENCERRADA de forma controlada e as superfícies são liberadas
        // (provedor parado, buffers/transporte limpos, reserva liberada).
        // O que é mantido vs. liberado está documentado em
        // `apply_budget_decision`. Sem sessão ativa, nada a encerrar.
        if let Some(surfaces_vram) = inner
            .active
            .as_ref()
            .and_then(|active| Self::surfaces_cost_over_budget(&inner.granted_budget, active))
        {
            let granted_vram = inner.granted_budget.vram_bytes.unwrap_or(0);
            if let Some(active) = inner.active.take() {
                let reason = format!(
                    "orçamento de VRAM concedido ({granted_vram} bytes) abaixo do custo das superfícies gráficas mantidas ({surfaces_vram} bytes): sessão encerrada e superfícies liberadas de forma controlada."
                );
                self.record_error(&mut inner, reason.clone());
                self.finish_session(&mut inner, active, &reason, false, &mut events);
            }
        }
        // Orçamento recuperado (tinha `BudgetExceeded` e não tem mais):
        // reavalia a suspensão — a retomada só ocorre quando NENHUM
        // motivo permanece (portão central em `resume_if_recovered`).
        let budget_recovered = had_budget_suspension
            && inner
                .active
                .as_ref()
                .is_some_and(|a| !a.session.has_suspension(SuspensionReason::BudgetExceeded));
        drop(inner);
        self.emit_all(events);
        if budget_recovered {
            self.resume_if_recovered();
        }
        Ok(GrantOutcome {
            outcome: if backend_lost {
                GrantOutcomeKind::Discarded
            } else {
                GrantOutcomeKind::Applied
            },
            status: self.get_status(),
            reason: discard_reason,
        })
    }

    /// Armazena uma concessão pré-sessão vinculada a uma tentativa de
    /// admissão (Fase 08.5, item 7; Fase 08.6, itens 6 e 7). A concessão
    /// NÃO toca na sessão ativa nem no orçamento dela — fica pendente
    /// até o `start_with_admission` (transferência) ou o
    /// `cancel_admission` (invalidação).
    ///
    /// Ordenação por revisão DENTRO da tentativa (a mesma regra do
    /// item 6, no escopo da tentativa): revisão menor ou igual à última
    /// da tentativa → `discarded`; troca de instância do backend
    /// reinicia a ordenação da tentativa.
    ///
    /// Fase 08.6 (item 6): NÃO existe criação implícita de tentativa —
    /// uma concessão com `admission_id` desconhecido (nenhuma tentativa
    /// pendente com esse id — desconhecida, cancelada ou consumida) é
    /// REJEITADA e nada é armazenado. Só `request_admission` cria
    /// tentativas, e só existe uma tentativa pendente por vez.
    ///
    /// Fase 08.6 (item 7): a instância concedente é validada contra a
    /// instância VIGENTE do Backend Bridge — a concessão de outra
    /// instância, ou sem instância vigente para validá-la (backend
    /// desconectado), é descartada; sem fonte configurada (testes /
    /// legado), o histórico de vistos é só proteção anti flip-flop.
    /// Devolve `(resultado, motivo)`.
    fn store_admission_grant(
        &self,
        inner: &mut CaptureInner,
        admission_id: String,
        budget: ResourceBudget,
    ) -> (GrantOutcomeKind, Option<String>) {
        // Mesma tentativa pendente: decide por leitura (instância do
        // backend + revisão) e só depois muta.
        if inner
            .pending_admission
            .as_ref()
            .is_some_and(|pending| pending.admission_id == admission_id)
        {
            enum Decision {
                Accept { backend_changed: bool },
                Discard(String),
                /// Descarte por PERDA do backend (desconexão ou
                /// substituição da instância concedente, confirmada
                /// pela fonte): invalida também a confirmação anterior
                /// da telemetria (auditoria de encerramento da Fase 08,
                /// seção 4.2).
                DiscardAfterBackendLoss(String),
            }
            let decision = {
                let stored = inner
                    .pending_admission
                    .as_ref()
                    .and_then(|pending| pending.budget.clone());
                match stored {
                    Some(stored) => {
                        let mut backend_changed = false;
                        let mut discard: Option<String> = None;
                        // Auditoria de encerramento da Fase 08
                        // (seção 4.2): o descarte por perda do backend
                        // invalida também a telemetria — só os descartes
                        // com a fonte CONFIRMANDO a perda (instância
                        // divergente ou backend desconectado) marcam
                        // `backend_lost`. Resposta atrasada sem fonte e
                        // revisão obsoleta são só ordenação: descarte
                        // simples, sem tocar na telemetria.
                        let mut backend_lost = false;
                        if let Some(new_backend) = &budget.backend_session_id {
                            match self.current_backend_instance() {
                                CurrentBackendInstance::Connected(current) => {
                                    if new_backend != &current {
                                        discard = Some(format!(
                                            "concessão da instância {new_backend} para a tentativa {admission_id}, divergente da instância vigente {current} — descartada."
                                        ));
                                        backend_lost = true;
                                    } else if stored.backend_session_id.as_deref()
                                        != Some(new_backend.as_str())
                                    {
                                        // Troca de instância DENTRO da
                                        // tentativa, confirmada pelo ciclo
                                        // de conexão: a ordenação por
                                        // revisão reinicia.
                                        backend_changed = true;
                                    }
                                }
                                CurrentBackendInstance::Disconnected => {
                                    discard = Some(format!(
                                        "backend sem instância vigente (desconectado ou sem identidade confirmada): concessão da instância {new_backend} para a tentativa {admission_id} descartada."
                                    ));
                                    backend_lost = true;
                                }
                                CurrentBackendInstance::NoSource => {
                                    match classify_backend_instance(
                                        &stored.backend_session_id,
                                        &inner.seen_backend_session_ids,
                                        new_backend,
                                    ) {
                                        BackendInstance::Current => {}
                                        BackendInstance::Stale => {
                                            discard = Some(format!(
                                                "concessão da instância anterior do backend ({new_backend}) para a tentativa {admission_id} — concessão atrasada descartada."
                                            ));
                                        }
                                        BackendInstance::New => backend_changed = true,
                                    }
                                }
                            }
                        }
                        if discard.is_none() && !backend_changed {
                            if let (Some(new_revision), Some(old_revision)) =
                                (budget.budget_revision, stored.budget_revision)
                            {
                                if new_revision <= old_revision {
                                    discard = Some(format!(
                                        "revisão {new_revision} obsoleta para a tentativa {admission_id} (última revisão aplicada: {old_revision})."
                                    ));
                                }
                            }
                        }
                        match discard {
                            Some(reason) => {
                                if backend_lost {
                                    Decision::DiscardAfterBackendLoss(reason)
                                } else {
                                    Decision::Discard(reason)
                                }
                            }
                            None => Decision::Accept { backend_changed },
                        }
                    }
                    None => {
                        // Primeira concessão da tentativa: valida a
                        // instância quando há fonte vigente.
                        let mut discard: Option<String> = None;
                        let mut backend_lost = false;
                        if let Some(new_backend) = &budget.backend_session_id {
                            match self.current_backend_instance() {
                                CurrentBackendInstance::Connected(current) => {
                                    if new_backend != &current {
                                        discard = Some(format!(
                                            "concessão da instância {new_backend} para a tentativa {admission_id}, divergente da instância vigente {current} — descartada."
                                        ));
                                        backend_lost = true;
                                    }
                                }
                                CurrentBackendInstance::Disconnected => {
                                    discard = Some(format!(
                                        "backend sem instância vigente (desconectado ou sem identidade confirmada): concessão da instância {new_backend} para a tentativa {admission_id} descartada."
                                    ));
                                    backend_lost = true;
                                }
                                CurrentBackendInstance::NoSource => {}
                            }
                        }
                        match discard {
                            Some(reason) => {
                                if backend_lost {
                                    Decision::DiscardAfterBackendLoss(reason)
                                } else {
                                    Decision::Discard(reason)
                                }
                            }
                            None => Decision::Accept { backend_changed: false },
                        }
                    }
                }
            };
            match decision {
                Decision::Discard(reason) => {
                    self.record_error(
                        inner,
                        format!("concessão de orçamento descartada: {reason}"),
                    );
                    return (GrantOutcomeKind::Discarded, Some(reason));
                }
                Decision::DiscardAfterBackendLoss(reason) => {
                    // Auditoria de encerramento da Fase 08 (seção 4.2):
                    // a concessão foi descartada porque o backend que a
                    // concedeu foi perdido — a confirmação anterior da
                    // telemetria também perde a validade. O início que
                    // vier depois resolve pela política central com a
                    // telemetria invalidada (limites conservadores);
                    // uma sessão ativa (se houver) degrada no próximo
                    // `tick`, que re-resolve a política central a cada
                    // ciclo.
                    Self::invalidate_telemetry_after_backend_loss(inner);
                    self.record_error(
                        inner,
                        format!("concessão de orçamento descartada: {reason}"),
                    );
                    return (GrantOutcomeKind::Discarded, Some(reason));
                }
                Decision::Accept { backend_changed } => {
                    if backend_changed {
                        if let Some(new_backend) = &budget.backend_session_id {
                            if let Some(old_backend) = inner
                                .pending_admission
                                .as_ref()
                                .and_then(|pending| pending.budget.as_ref())
                                .and_then(|stored| stored.backend_session_id.clone())
                            {
                                inner.seen_backend_session_ids.insert(old_backend);
                            }
                            if let Some(previous) =
                                inner.last_backend_session_id.replace(new_backend.clone())
                            {
                                inner.seen_backend_session_ids.insert(previous);
                            }
                            inner.seen_backend_session_ids.insert(new_backend.clone());
                        }
                    }
                    if let Some(pending) = inner.pending_admission.as_mut() {
                        pending.budget = Some(budget);
                    }
                    return (
                        GrantOutcomeKind::Applied,
                        Some(format!("concessão vinculada à tentativa de admissão {admission_id}.")),
                    );
                }
            }
        }
        // Fase 08.6 (item 6): tentativa desconhecida, cancelada ou já
        // consumida — a concessão é REJEITADA e NADA é armazenado. Não
        // existe criação implícita de tentativa: uma concessão não pode
        // abrir uma tentativa que `request_admission` nunca registrou
        // (a janela e a configuração solicitada da tentativa não
        // existiriam, e a concessão não pertenceria a nenhuma tentativa
        // executada).
        let reason = format!(
            "concessão vinculada à tentativa de admissão {admission_id} desconhecida ou já invalidada — rejeitada (nenhuma tentativa criada implicitamente)."
        );
        self.record_error(inner, format!("concessão de orçamento rejeitada: {reason}"));
        (GrantOutcomeKind::Rejected, Some(reason))
    }

    /// Confirma a apresentação de uma prévia no canvas (T4, item 13).
    ///
    /// Fase 08.3 (item 13) + Fase 08.4 (item 13): a confirmação é
    /// identificada por sessão, gerações e sequência — só é contabilizada
    /// quando corresponde a um quadro EFETIVAMENTE SERVIDO na sessão
    /// ativa e ainda não contabilizado. A identidade é OBRIGATÓRIA (o
    /// tipo `PreviewConfirmation` não admite confirmação parcial):
    /// confirmação com sessão, geração ou configuração divergente, de
    /// quadro nunca servido ou repetida é DESCARTADA silenciosamente
    /// (`Ok`, sem contar) — não é erro do chamador (o frontend confirma
    /// de forma fire-and-forget).
    ///
    /// A contagem mede o DESENHO confirmado no canvas, não a
    /// apresentação física pelo compositor do Windows (não mensurável).
    pub fn note_preview_presented(&self, confirmation: PreviewConfirmation) -> CaptureResult<()> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureError::initialization_failed("estado do Capture Manager indisponível.")
        })?;
        let Some(active) = inner.active.as_mut() else {
            return Err(CaptureError::session_not_found());
        };
        // Identidade da confirmação: sessão e gerações devem ser as da
        // sessão ativa — confirmação de sessão anterior, de geração
        // anterior ou com identidade divergente é descartada.
        // Fase 08.5 (item 9): a prévia é um quadro processado — a
        // geração comparada aqui é a PROCESSADA (a nativa é validada no
        // quadro bruto, em `validate_frame`).
        if confirmation.session_id != active.session.session_id
            || confirmation.session_generation != active.session.generation
            || confirmation.config_generation != active.processed_generation
        {
            return Ok(());
        }
        // Deduplicação por sequência (item 13): repetida, de quadro
        // nunca servido ou já contabilizada → descartada, sem contar.
        match active.stats.confirm_presented(confirmation.sequence, Instant::now()) {
            PresentedConfirmation::Counted
            | PresentedConfirmation::Duplicate
            | PresentedConfirmation::NotServed => {}
        }
        Ok(())
    }

    // -- Tick (revalidação + poll de quadros) ------------------------------------

    /// Um ciclo de manutenção do manager (Fase 08.1, item 7).
    ///
    /// Chamado pela thread de fundo a cada 50 ms e diretamente nos testes.
    /// Revalida identidade e disponibilidade (item 10), reconfigura o
    /// frame pool quando a geometria muda (item 9) e emite estatísticas
    /// agrupadas. A recepção de quadros NÃO vive mais aqui: o ciclo
    /// rápido `poll_cycle()` (5 ms) a recebe — o tick só processa um
    /// quadro quando chamado diretamente (testes) ou quando a manutenção
    /// coincide com o ciclo de recepção.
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
            // 1. Revalidação contínua da origem (item 10) — com a
            // autorização vinculada à geração da seleção.
            let check = revalidate_source(&self.window_manager, &active.source);
            match check {
                SourceCheck::Ok { width, height, revision } => {
                    // Origem válida: libera os motivos de suspensão por
                    // janela (minimizada/indisponível). Os demais motivos
                    // (pressão crítica, backend, reconfiguração) têm sua
                    // própria liberação — nunca são limpos aqui.
                    active.session.clear_suspension(SuspensionReason::WindowMinimized);
                    active.session.clear_suspension(SuspensionReason::WindowUnavailable);
                    // Só a MUDANÇA DE DIMENSÕES reconfigura o frame pool
                    // (item 17): a revisão do Window Manager é global e
                    // muda por motivos alheios à origem — reconfigurar por
                    // ela seria espúrio. A revisão é só acompanhada.
                    if (width, height) != (active.source.width, active.source.height) {
                        // Fase 08.3 (item 11): o provedor acabou de
                        // confirmar um ContentSize — a geometria externa
                        // pode estar defasada; aguarda o Window Manager
                        // alcançá-la (graça de 500 ms) em vez de
                        // reconfigurar de volta para o tamanho antigo.
                        let provider_grace = active.provider_reconfigured_at.is_some_and(|at| {
                            at.elapsed() < Duration::from_millis(PROVIDER_SIZE_GRACE_MS)
                        });
                        if !provider_grace {
                            self.reconfigure_for_geometry(&mut inner, &mut active, width, height, revision, &mut events);
                        }
                    } else {
                        active.source.revision = revision;
                    }
                }
                SourceCheck::Minimized => {
                    active.session.add_suspension(SuspensionReason::WindowMinimized);
                    if matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring) {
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
                    active.session.add_suspension(SuspensionReason::WindowUnavailable);
                    if matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring) {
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
            // 1b. Nova tentativa de redimensionamento do PROVEDOR
            // (Fase 08.3, item 11): a sessão suspensa por falha de
            // reconfiguração retoma quando o ContentSize divergente
            // persiste e o custo volta a caber no orçamento (a
            // reconfiguração é tentada após o backoff; sem divergência
            // pendente, nada a fazer).
            if active.session.state == CaptureState::Suspended
                && active.session.has_suspension(SuspensionReason::ReconfigureFailed)
            {
                if let Some((width, height)) = active.handle.pending_resize() {
                    self.reconfigure_for_provider_size(&mut inner, &mut active, width, height, &mut events);
                }
            }
            // 2. Configuração efetiva pela POLÍTICA CENTRAL
            // (Fase 08.4, item 6): solicitada + pressão + telemetria +
            // orçamento concedido + dimensões nativas — a MESMA política
            // de `start_inner`/`set_granted_budget`. Roda ANTES da retomada
            // automática: um orçamento recuperado limpa `BudgetExceeded`
            // (sem tocar nos demais motivos) e a sessão pode retomar
            // NESTE tick; um orçamento insuficiente adiciona o motivo e
            // suspende a sessão. A recuperação do orçamento NUNCA anula
            // outros motivos de suspensão. A reserva é atualizada junto
            // (Fase 08.4, item 7.2).
            {
                let requested = inner.config_requested.clone();
                let decision =
                    self.resolve_effective(&inner, &requested, active.expected_width, active.expected_height);
                let over_budget = matches!(decision, EffectiveConfigDecision::OverBudget(_));
                Self::apply_budget_decision(&mut active, decision);
                inner.active_reservation = Self::reservation_for(&active);
                if over_budget
                    && matches!(active.session.state, CaptureState::Capturing | CaptureState::Reconfiguring)
                {
                    self.apply_transition(
                        &mut inner,
                        &mut active.session,
                        CaptureState::Suspended,
                        "orçamento concedido insuficiente para a sessão ativa.",
                        &mut events,
                    );
                }
            }
            // 2a. Fase 08.6 (item 9): a suspensão NÃO basta quando a
            // VRAM concedida fica abaixo do custo das superfícies
            // MANTIDAS (frame pool + staging) — o orçamento NÃO é
            // considerado atendido só porque o processamento parou: a
            // sessão é ENCERRADA de forma controlada e as superfícies
            // são liberadas. Sem enforcement aqui, um redimensionamento
            // (ou qualquer deriva entre concessões) poderia deixar uma
            // sessão suspensa retendo superfícies acima do orçamento.
            if let Some(surfaces_vram) =
                Self::surfaces_cost_over_budget(&inner.granted_budget, &active)
            {
                let granted_vram = inner.granted_budget.vram_bytes.unwrap_or(0);
                let reason = format!(
                    "orçamento de VRAM concedido ({granted_vram} bytes) abaixo do custo das superfícies gráficas mantidas ({surfaces_vram} bytes): sessão encerrada e superfícies liberadas de forma controlada."
                );
                self.record_error(&mut inner, reason.clone());
                self.finish_session(&mut inner, active, &reason, false, &mut events);
                self.emit_all(events);
                return;
            }
            // 2b. Retomada automática SOMENTE quando o portão central
            // autoriza (Fase 08.3, item 9): nenhum motivo de suspensão,
            // pressão operacional sem suspensão e autorização válida —
            // os MESMOS critérios de `resume` e `resume_if_recovered`.
            // A pressão crítica, o backend indisponível, a pausa manual
            // e a falha de reconfiguração bloqueiam a retomada — o tick
            // nunca retoma sozinho uma sessão suspensa por esses motivos.
            if active.session.state == CaptureState::Suspended
                && matches!(check, SourceCheck::Ok { .. })
                && self
                    .authorize_capturing(&inner, &active.session, &active.source)
                    .is_ok()
            {
                self.apply_transition(
                    &mut inner,
                    &mut active.session,
                    CaptureState::Capturing,
                    "origem revalidada — nenhum motivo de suspensão restante.",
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
                let allocated = self.allocated_bytes(&active);
                active.stats.set_buffer(usage, capacity, allocated);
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

    /// Um ciclo rápido de recepção de quadros (Fase 08.1, item 7).
    ///
    /// Chamado pela thread de fundo a cada 5 ms — SEPARADO da manutenção
    /// do `tick()` (50 ms). Só processa quadros quando a sessão está em
    /// CAPTURING e o scheduler permite; não faz revalidação, estatísticas
    /// nem administração (essas ficam no tick). Não é um loop de CPU: o
    /// ciclo dorme 5 ms entre chamadas e o scheduler limita o trabalho ao
    /// ritmo do perfil.
    pub fn poll_cycle(&self) {
        let mut events = Vec::new();
        let ended = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let mut active = match inner.active.take() {
                Some(active) => active,
                None => return,
            };
            if active.session.state != CaptureState::Capturing {
                inner.active = Some(active);
                return;
            }
            let ended = matches!(
                self.poll_frame(&mut inner, &mut active, &mut events),
                PollOutcome::Ended
            );
            if !ended {
                inner.active = Some(active);
            }
            ended
        };
        let _ = ended; // A sessão já foi encerrada dentro do poll, sem abandono.
        self.emit_all(events);
    }

    /// Reconfigura o frame pool para a nova geometria da origem
    /// (Window Manager, item 17).
    ///
    /// Fase 08.1 (item 9): Configuração 1 → RECONFIGURING (quadros
    /// antigos invalidados, tamanho real validado) → recriação do frame
    /// pool (sucesso confirmado) → Configuração 2 (nova geração). A
    /// reconfiguração acontece em CAPTURING, SUSPENDED e PAUSED — o
    /// redimensionamento durante a pausa reconfigura ANTES da retomada.
    /// Falha → estado seguro: CAPTURING vira SUSPENDED com o motivo
    /// `ReconfigureFailed` e nova tentativa após 1 s; PAUSED/SUSPENDED
    /// preservam o estado (a pausa manual nunca é anulada). Retorna
    /// `true` quando a reconfiguração teve sucesso.
    ///
    /// Fase 08.4 (item 12): ESTE é o único caminho que atualiza as
    /// dimensões EXTERNAS (`source.width/height`, do Window Manager) —
    /// uma mudança real da janela. As dimensões NATIVAS
    /// (`expected_width/height`) são atualizadas no núcleo
    /// (`reconfigure_to`) para ambos os caminhos.
    fn reconfigure_for_geometry(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        width: u32,
        height: u32,
        revision: u64,
        events: &mut Vec<CaptureEventPayload>,
    ) -> bool {
        let ok = self.reconfigure_to(inner, active, width, height, revision, events);
        if ok {
            // A geometria externa mudou de fato: atualiza o registro
            // externo (o núcleo só atualizou as dimensões nativas).
            active.source.width = width;
            active.source.height = height;
            // A geometria externa venceu: o ContentSize do provedor já
            // foi alcançado — sem graça pendente.
            active.provider_reconfigured_at = None;
        }
        ok
    }

    /// Reconfigura o frame pool para o ContentSize divergente informado
    /// pelo PROVEDOR (Fase 08.3, item 11): a divergência das dimensões
    /// nativas não depende mais só da geometria detectada pelo Window
    /// Manager — o provedor sinaliza (`pending_resize`) e o manager
    /// reconfigura, com validação de custo, na mesma geração de
    /// configuração nova. A revisão da origem não muda (a geometria
    /// externa é a mesma; o que mudou foi o conteúdo nativo).
    ///
    /// Fase 08.4 (item 12): as dimensões EXTERNAS (`source`) NÃO são
    /// tocadas aqui — a janela externa continua com o tamanho informado
    /// pelo Window Manager. É esta separação PERMANENTE entre geometria
    /// externa e superfície nativa que elimina a alternância: o tick
    /// compara a geometria do Window Manager com `source` (externa) —
    /// e, após uma reconfiguração guiada pelo provedor, elas continuam
    /// iguais, então o tick nunca reconfigura de volta para o tamanho
    /// anterior só porque o Window Manager diverge do ContentSize. A
    /// divergência persistente é um sinal (diagnóstico), não um
    /// ping-pong. A graça de 500 ms permanece como proteção adicional,
    /// não como o mecanismo que evita a alternância.
    fn reconfigure_for_provider_size(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        width: u32,
        height: u32,
        events: &mut Vec<CaptureEventPayload>,
    ) -> bool {
        let revision = active.source.revision;
        let ok = self.reconfigure_to(inner, active, width, height, revision, events);
        if ok {
            // O provedor confirmou o tamanho nativo: o tick não
            // reconfigura de volta para a geometria externa (defasada)
            // durante a graça.
            active.provider_reconfigured_at = Some(Instant::now());
        }
        ok
    }

    /// Núcleo da reconfiguração, compartilhado pelos caminhos do Window
    /// Manager (geometria externa) e do provedor (ContentSize).
    ///
    /// Fase 08.3 (itens 10–11): o custo TOTAL da nova resolução é
    /// validado ANTES de recriar as superfícies — contra o teto global
    /// de segurança e contra o orçamento CONCEDIDO (RAM/VRAM). Custo
    /// acima do orçamento → reconfiguração IMPEDIDA (estado seguro com
    /// `ReconfigureFailed` e nova tentativa após o backoff), nunca
    /// superfícies recriadas sem cobertura.
    ///
    /// Fase 08.4 (item 12): este núcleo atualiza SÓ as dimensões
    /// NATIVAS (`expected_width/height`) — as dimensões externas
    /// (`source`) são atualizadas apenas por `reconfigure_for_geometry`.
    /// A geração de configuração (`config_generation`) incrementa a cada
    /// reconfiguração bem-sucedida: quadros anteriores (de outra
    /// geração) são invalidados, e buffers antigos nunca são reutilizados
    /// só porque o frame pool nativo permaneceu com o mesmo tamanho
    /// (buffer e prévia são limpos aqui). A reserva é atualizada com as
    /// novas dimensões nativas (item 7.2).
    fn reconfigure_to(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        width: u32,
        height: u32,
        revision: u64,
        events: &mut Vec<CaptureEventPayload>,
    ) -> bool {
        let now = Instant::now();
        // Backoff de nova tentativa após falha (1 s).
        if let Some(retry_at) = active.next_reconfigure_retry {
            if now < retry_at {
                return false;
            }
        }
        // O tamanho real é validado: a origem existe e tem tamanho positivo.
        if width == 0 || height == 0 {
            self.record_error(
                inner,
                "reconfiguração recusada: geometria da origem com dimensão zero.".to_string(),
            );
            return false;
        }
        // Custo total da nova resolução ANTES de recriar as superfícies
        // (itens 10–11): teto global + orçamento concedido.
        if estimate_session_bytes(width, height, &active.session.config_effective).is_none() {
            self.record_error(
                inner,
                format!(
                    "reconfiguração recusada: custo de {width}x{height} excede o teto global de {} MiB.",
                    super::capture_types::MAX_CAPTURE_BYTES / (1024 * 1024)
                ),
            );
            self.reconfigure_safe_state(
                inner,
                active,
                "reconfiguração recusada — custo acima do orçamento.",
                events,
                now,
            );
            return false;
        }
        match estimate_session_cost(width, height, &active.session.config_effective) {
            Some(cost) => {
                if let Err(message) = check_budget(&cost, &inner.granted_budget) {
                    self.record_error(
                        inner,
                        format!("reconfiguração recusada: {message}"),
                    );
                    self.reconfigure_safe_state(
                        inner,
                        active,
                        "reconfiguração recusada — custo acima do orçamento.",
                        events,
                        now,
                    );
                    return false;
                }
            }
            None => {
                self.record_error(
                    inner,
                    "reconfiguração recusada: custo estimado com overflow.".to_string(),
                );
                self.reconfigure_safe_state(
                    inner,
                    active,
                    "reconfiguração recusada — custo acima do orçamento.",
                    events,
                    now,
                );
                return false;
            }
        }
        let previous_state = active.session.state;
        self.apply_transition(
            inner,
            &mut active.session,
            CaptureState::Reconfiguring,
            "geometria da origem alterada.",
            events,
        );
        match active.handle.reconfigure(width, height) {
            Ok(()) => {
                active.next_reconfigure_retry = None;
                active.session.clear_suspension(SuspensionReason::ReconfigureFailed);
                // Invalida quadros antigos e limpa a prévia desatualizada
                // (a prévia anterior não pertence à nova configuração).
                active.buffer.clear();
                active.transport.clear();
                // Fase 08.4 (item 12): só as dimensões NATIVAS mudam
                // aqui — as dimensões externas (`source`) são atualizadas
                // apenas pelo caminho da geometria externa
                // (`reconfigure_for_geometry`).
                active.source.revision = revision;
                active.session.source_revision = revision;
                active.expected_width = width;
                active.expected_height = height;
                active.config_generation += 1;
                // Fase 08.5 (item 9): a recriação do pool invalida
                // TAMBÉM os quadros processados — a geração processada
                // acompanha a nativa aqui (só a mudança de resolução de
                // saída, sem recriar o pool, mexe só na processada).
                active.processed_generation += 1;
                active.stats.record_reconfiguration();
                // Fase 08.4 (item 7.2): a reserva acompanha as novas
                // dimensões nativas.
                inner.active_reservation = Self::reservation_for(active);
                let next_state = if previous_state == CaptureState::Suspended && active.session.can_resume() {
                    CaptureState::Capturing
                } else {
                    previous_state
                };
                self.apply_transition(
                    inner,
                    &mut active.session,
                    next_state,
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
                true
            }
            Err(err) => {
                self.record_error(inner, format!("falha ao reconfigurar frame pool: {err}"));
                self.reconfigure_safe_state(
                    inner,
                    active,
                    "reconfiguração falhou — estado seguro.",
                    events,
                    now,
                );
                false
            }
        }
    }

    /// Estado seguro após falha ou recusa de reconfiguração (Fase 08.1,
    /// item 9; Fase 08.3, itens 10–11): motivo `ReconfigureFailed` +
    /// backoff de 1 s para nova tentativa. CAPTURING vira SUSPENDED;
    /// PAUSED/SUSPENDED preservam o estado (a pausa manual nunca é
    /// anulada e a sessão não volta a CAPTURING sem confirmação).
    fn reconfigure_safe_state(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        reason: &str,
        events: &mut Vec<CaptureEventPayload>,
        now: Instant,
    ) {
        active.session.add_suspension(SuspensionReason::ReconfigureFailed);
        active.next_reconfigure_retry = Some(now + Duration::from_millis(RECONFIGURE_RETRY_MS));
        let previous_state = active.session.state;
        let target = if matches!(previous_state, CaptureState::Capturing | CaptureState::Reconfiguring) {
            CaptureState::Suspended
        } else {
            previous_state
        };
        self.apply_transition(inner, &mut active.session, target, reason, events);
    }

    /// Trata um erro real do frame pool (Fase 08.3, item 12).
    ///
    /// Erros do pool NÃO encerram a sessão de imediato: diagnóstico
    /// após 1 s de erros consecutivos e UMA tentativa de recuperação
    /// (recriação do pool, com nova geração gráfica) após 3 s — com
    /// cooldown de 30 s entre tentativas. A recuperação bem-sucedida
    /// zera a sequência; se a recuperação FALHAR, a sessão é encerrada
    /// de forma controlada (o chamador devolve `Ended`).
    fn handle_pool_error(
        &self,
        inner: &mut CaptureInner,
        active: &mut ActiveSession,
        events: &mut Vec<CaptureEventPayload>,
    ) -> PollOutcome {
        let now = Instant::now();
        if active.pool_error_since.is_none() {
            active.pool_error_since = Some(now);
        }
        let elapsed = active
            .pool_error_since
            .map(|since| now.duration_since(since))
            .unwrap_or(Duration::ZERO);
        if !active.pool_error_diagnosed
            && elapsed >= Duration::from_millis(POOL_ERROR_DIAGNOSTIC_AFTER_MS)
        {
            active.pool_error_diagnosed = true;
            self.record_error(
                inner,
                format!(
                    "falhas persistentes do frame pool ({} ms sem quadro válido) — diagnóstico; recuperação limitada será tentada.",
                    elapsed.as_millis()
                ),
            );
        }
        let cooldown_ok = active
            .pool_recovery_cooldown_until
            .is_none_or(|until| now >= until);
        if elapsed >= Duration::from_millis(POOL_ERROR_RECOVERY_AFTER_MS) && cooldown_ok {
            active.pool_recovery_cooldown_until =
                Some(now + Duration::from_millis(POOL_RECOVERY_COOLDOWN_MS));
            // Fase 08.4 (item 12): a recuperação recria o pool nas
            // dimensões NATIVAS atuais (`expected_*`) — pelo caminho do
            // PROVEDOR, não pelo da geometria externa: recriar pelo
            // caminho externo marcaria a geometria externa com o tamanho
            // nativo e o tick reconfiguraria de volta (ping-pong).
            let (width, height) = (active.expected_width, active.expected_height);
            if self.reconfigure_for_provider_size(inner, active, width, height, events) {
                active.pool_error_since = None;
                active.pool_error_diagnosed = false;
            } else {
                let reason =
                    "falha persistente do frame pool; recuperação (recriação do pool) falhou.";
                self.end_active_with_error(inner, active, reason, events);
                return PollOutcome::Ended;
            }
        }
        PollOutcome::Continue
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
    /// Processa no máximo um quadro por ciclo (item 15).
    ///
    /// Fase 08.1 (item 5/13/15): quadro INVÁLIDO (ex.: dimensões
    /// incompatíveis durante o redimensionamento) é descartado e contado
    /// — NÃO encerra a sessão. Só a falha do dispositivo gráfico encerra
    /// com erro controlado. A latência registrada é a da chamada ao
    /// provedor (GPU→CPU); a latência de captura (produção nativa) não é
    /// observável e permanece `None`.
    ///
    /// Fase 08.3:
    /// - item 8: a revogação por mudança de seleção é verificada ANTES
    ///   de buscar o quadro — nenhum quadro é entregue após a
    ///   autorização deixar de ser válida (sem esperar o próximo tick).
    /// - item 11: um quadro inválido pode ser o SINAL de
    ///   redimensionamento do provedor (`pending_resize`) — ContentSize
    ///   divergente reconfigura o pool com validação de custo, em vez de
    ///   uma sequência de descartes sem recuperação.
    /// - item 12: erros reais do frame pool (`PoolError`) têm diagnóstico
    ///   e recuperação limitada; só a falha do dispositivo (ou a falha
    ///   da recuperação) encerra a sessão.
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
        // Item 8: seleção alterada desde a autorização → a sessão é
        // encerrada com erro controlado, sem entregar mais quadros.
        if self.authorization_revoked(&active.source) {
            let reason = "autorização revogada — seleção alterada durante a captura.";
            self.end_active_with_error(inner, active, reason, events);
            return PollOutcome::Ended;
        }
        let call_start = Instant::now();
        let raw = match active.handle.try_next_frame() {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                // Ausência temporária de quadro (janela estática): zera a
                // sequência de erros do pool (item 12).
                active.pool_error_since = None;
                active.pool_error_diagnosed = false;
                return PollOutcome::Continue;
            }
            Err(err) => {
                // Quadro inválido (ex.: ContentSize maior que a textura
                // durante o redimensionamento): descartado e contado — a
                // sessão continua. Item 11: o provedor pode estar
                // sinalizando redimensionamento — reconfigura o pool.
                if err.kind == CaptureErrorKind::InvalidFrame {
                    active.stats.record_invalid();
                    self.record_error(inner, format!("quadro descartado: {err}"));
                    if let Some((width, height)) = active.handle.pending_resize() {
                        self.reconfigure_for_provider_size(inner, active, width, height, events);
                    }
                    return PollOutcome::Continue;
                }
                // Item 12: falha real do frame pool (sem dispositivo
                // removido) — diagnóstico + recuperação limitada, sem
                // encerrar a sessão de imediato.
                if err.kind == CaptureErrorKind::PoolError {
                    return self.handle_pool_error(inner, active, events);
                }
                // Falha do dispositivo gráfico (item 25): erro controlado e
                // encerramento imediato, sem sessão abandonada. A sessão
                // ativa foi retirada de `inner.active` pelo `tick` — o
                // encerramento acontece aqui e o `tick` não a restaura.
                let reason = format!("falha do dispositivo gráfico: {err}");
                self.end_active_with_error(inner, active, &reason, events);
                return PollOutcome::Ended;
            }
        };
        // T1 (recebimento) e T2 (transferência GPU→CPU concluída): a
        // latência da chamada ao provedor é o custo observável da
        // transferência.
        let transfer_latency_ms = call_start.elapsed().as_secs_f64() * 1000.0;
        let received_at = Instant::now();
        // Quadro válido recebido: zera a sequência de erros do pool.
        active.pool_error_since = None;
        active.pool_error_diagnosed = false;
        active.stats.record_received(received_at, Some(transfer_latency_ms));
        if let Err(err) = validate_frame(&raw, active.expected_width, active.expected_height, active.config_generation) {
            // Quadro inválido → descartado e contado (item 25). Item 11:
            // dimensões divergentes com sinal do provedor → reconfigura.
            active.stats.record_invalid();
            self.record_error(inner, format!("quadro descartado: {err}"));
            if let Some((width, height)) = active.handle.pending_resize() {
                self.reconfigure_for_provider_size(inner, active, width, height, events);
            }
            return PollOutcome::Continue;
        }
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
            // Latência de captura (T0→T1) não observável: sempre `None`
            // (item 13) — nunca zero como substituto.
            capture_latency_ms: None,
            transfer_latency_ms: Some(transfer_latency_ms),
            received_frames: active.stats.received_count(),
            presented_frames: active.stats.presented_count(),
            geometry_revision: active.config_generation,
            availability: FrameAvailability::Available,
        };
        let processing_latency_ms = processed_start.elapsed().as_secs_f64() * 1000.0;
        // O buffer recebe os bytes (sem clone extra: a prévia é publicada
        // a partir dos bytes já armazenados). Quadro recusado pelo teto
        // de bytes → contado como descarte, sem publicar.
        match active.buffer.push(metadata.clone(), out_bytes) {
            PushOutcome::Accepted { .. } => {
                // Cabeçalho da prévia binária (item 8): o frontend valida
                // sessão e geração de configuração antes de apresentar e
                // usa as métricas vivas (FPS, descartes, latências,
                // memória) junto ao quadro. Construído aqui, no momento
                // da publicação, com tudo no escopo (geração da sessão,
                // geração da configuração, snapshot das métricas).
                let snapshot = active.stats.snapshot(Instant::now());
                let header = super::capture_types::PreviewHeaderMetadata {
                    sequence: metadata.sequence,
                    session_id: metadata.session_id.clone(),
                    session_generation: active.session.generation,
                    // Fase 08.5 (item 9): a prévia é um quadro
                    // PROCESSADO — o cabeçalho carrega a geração
                    // processada, não a nativa. Um consumidor que
                    // recebeu a prévia de antes da mudança de resolução
                    // valida esta geração e descarta o quadro antigo.
                    config_generation: active.processed_generation,
                    captured_at: metadata.captured_at.clone(),
                    received_at: metadata.received_at.clone(),
                    processed_at: metadata.processed_at.clone(),
                    presented_at: None,
                    dropped_frames: active.buffer.dropped_frames(),
                    invalid_frames: active.stats.invalid_count(),
                    capture_fps: snapshot.capture_fps,
                    processing_fps: snapshot.processing_fps,
                    capture_latency_ms: None,
                    processing_latency_ms: Some(processing_latency_ms),
                    allocated_memory_bytes: self.allocated_bytes(active),
                    transfer_latency_ms: Some(transfer_latency_ms),
                    received_frames: active.stats.received_count(),
                    presented_frames: active.stats.presented_count(),
                };
                if let Some(stored) = active.buffer.latest() {
                    let stored_bytes = &stored.bytes;
                    active.transport.publish(&metadata, &header, stored_bytes);
                }
            }
            PushOutcome::Rejected => {
                active.stats.record_dropped(1);
            }
        }
        active.stats.record_processed(Instant::now(), Some(processing_latency_ms));
        active.stats.set_dropped(active.buffer.dropped_frames());
        let (usage, capacity) = active.buffer.usage();
        let allocated = self.allocated_bytes(&active);
        active.stats.set_buffer(usage, capacity, allocated);
        PollOutcome::Continue
    }

    // -- Ciclo de vida ------------------------------------------------------------

    /// Inicia a thread de recepção e manutenção (Fase 08.1, item 7).
    ///
    /// Dois ritmos separados: recepção de quadros a cada 5 ms
    /// (`poll_cycle`) e manutenção a cada 50 ms (`tick`). O teto
    /// estrutural de ~20 FPS do tick de 50 ms não existe mais — o
    /// scheduler sustenta 30 FPS (Balanced) e 60 FPS (Extreme). NÃO é
    /// um loop de CPU: cada iteração dorme 5 ms e o scheduler limita o
    /// trabalho ao ritmo do perfil.
    pub fn start_background_tasks(self: &Arc<Self>) {
        if self.background_started() {
            return;
        }
        let this = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("nexa-capture-manager".to_string())
            .spawn(move || {
                // COM/WinRT na thread de captura (Fase 08.1, item 15):
                // as chamadas WGC nesta thread exigem COM inicializado.
                // Fora do Windows é no-op.
                #[cfg(target_os = "windows")]
                let _ = super::capture_device::ensure_com_initialized();
                let mut last_maintenance = Instant::now();
                while !this.stopping.load(Ordering::SeqCst) {
                    this.poll_cycle();
                    if last_maintenance.elapsed() >= Duration::from_millis(TICK_INTERVAL_MS) {
                        last_maintenance = Instant::now();
                        this.tick();
                    }
                    std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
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
        self.shutdown_with_timeout(Duration::from_secs(SHUTDOWN_JOIN_TIMEOUT_SECS));
    }

    /// Encerramento com limite explícito (Fase 08.3, item 12;
    /// Fase 08.4, item 11).
    ///
    /// Ordem CORRIGIDA: primeiro avisa a thread (`stopping`) e aguarda
    /// seu fim SEM segurar o bloqueio interno — `stop()` NÃO é chamado
    /// antes da espera limitada, porque ele depende do bloqueio que a
    /// thread pode estar segurando durante uma operação gráfica. Só
    /// depois da thread encerrada (ou inexistente) a sessão é parada.
    ///
    /// Se o timeout é excedido, o estado fica `StopTimeout` e o handle
    /// da thread PERMANECE acompanhado (`background_thread` não é
    /// esvaziado): um novo `shutdown()` retoma o join, e o diagnóstico
    /// registra os recursos ainda acompanhados até a finalização.
    ///
    /// Fase 08.4 (item 11): o registro de diagnóstico após o timeout
    /// NÃO depende do bloqueio interno — usa o canal sem bloqueio
    /// (`ShutdownDiagnostics`: contador atômico + notas com bloqueio
    /// próprio, acessado com `try_lock`). Se a thread travou mantendo o
    /// bloqueio interno, o encerramento NÃO aguarda por ele: o timeout
    /// continua protegendo o encerramento.
    fn shutdown_with_timeout(&self, timeout: Duration) {
        self.stopping.store(true, Ordering::SeqCst);
        self.set_shutdown_state(ShutdownState::StopRequested);
        let thread_done = self.wait_background_thread(timeout);
        if !thread_done {
            self.set_shutdown_state(ShutdownState::StopTimeout);
            self.shutdown_diagnostics.record_timeout(
                "encerramento do Capture Manager: a thread de fundo não finalizou no prazo — handle mantido para nova tentativa de encerramento (recursos acompanhados até a finalização).".to_string(),
            );
            return;
        }
        self.set_shutdown_state(ShutdownState::Stopping);
        match self.stop() {
            Ok(()) => self.set_shutdown_state(ShutdownState::Stopped),
            Err(err) if err.kind == CaptureErrorKind::SessionNotFound => {
                // Sem sessão ativa: nada a encerrar — encerramento ok.
                self.set_shutdown_state(ShutdownState::Stopped)
            }
            Err(err) => {
                if let Ok(mut inner) = self.inner.lock() {
                    self.record_error(&mut inner, format!("falha no encerramento da sessão: {err}"));
                }
                self.set_shutdown_state(ShutdownState::StopFailed);
            }
        }
    }

    /// Aguarda a thread de fundo até `timeout`, SEM descartar o handle
    /// em caso de timeout. Devolve `true` quando não há thread ou ela
    /// finalizou (e o join foi feito); `false` quando o timeout foi
    /// excedido (o handle permanece no slot, para nova tentativa).
    fn wait_background_thread(&self, timeout: Duration) -> bool {
        let mut slot = match self.background_thread.lock() {
            Ok(guard) => guard,
            Err(_) => return false,
        };
        if slot.is_none() {
            return true;
        }
        let deadline = Instant::now() + timeout;
        while slot.as_ref().is_some_and(|h| !h.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if slot.as_ref().is_some_and(|h| h.is_finished()) {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
            true
        } else {
            false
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

    /// Manager com a telemetria CONFIRMADA (simula a sincronização do
    /// frontend com o backend — Fase 08.4, item 8: sem confirmação, o
    /// manager nasce em modo conservador e os testes de perfil cheio
    /// precisam desta sincronização explícita).
    fn started_manager() -> (Arc<WindowManager>, Arc<CaptureManager>, String) {
        let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.report_backend_unavailable(false).expect("sincronização da telemetria");
        (wm, mgr, id)
    }

    /// Manager SEM sincronização de telemetria (Fase 08.4, item 8): a
    /// telemetria nasce DESCONHECIDA — o estado inicial antes de o
    /// frontend sincronizar com o backend.
    fn unsynced_manager() -> (Arc<WindowManager>, Arc<CaptureManager>, String) {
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
        let err = mgr.start_without_admission_for_tests(&id, None, false).expect_err("sem autorização, sem captura");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn successful_start_reaches_capturing() {
        // Item 25: inicialização bem-sucedida → CAPTURING.
        let (_wm, mgr, id) = started_manager();
        let info = mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        assert_eq!(info.state, CaptureState::Capturing);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        // O tick processa quadros do provedor simulado.
        mgr.tick();
        let stats = mgr.get_statistics();
        assert_eq!(stats.invalid_frames, 0);
        assert_eq!(stats.buffer_usage, 1);
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        // Origem 800×600 → saída processada 640×480 (Balanced) → prévia
        // 480×360 (proporção preservada, item 15; teto da prévia subiu
        // para 640×360 na Fase 08.1).
        assert_eq!((preview.width, preview.height), (480, 360));
        assert_eq!(preview.metadata.sequence, 1);
        mgr.stop().expect("stop");
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn simultaneous_starts_yield_single_active_session() {
        // Item 25: inicializações simultâneas → uma única sessão ativa.
        let (_wm, mgr, id) = started_manager();
        let first = mgr.start_without_admission_for_tests(&id, None, true).expect("primeiro start");
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("segundo start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        std::thread::sleep(std::time::Duration::from_millis(115));
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 2);
        std::thread::sleep(std::time::Duration::from_millis(115));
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        // O scheduler (30 FPS) exige intervalo entre quadros processados.
        std::thread::sleep(std::time::Duration::from_millis(40));
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn critical_resource_pressure_suspends_and_recovers() {
        // Item 25: pressão crítica de recursos → captura suspensa.
        // Item 16: a retomada gradual não anula pausa manual.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&ids[0], None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        // O scheduler conservador inicial (10 FPS) exige 100 ms entre quadros.
        std::thread::sleep(std::time::Duration::from_millis(115));
        mgr.tick();
        // A sessão terminou com erro controlado; o manager volta a IDLE.
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        let diagnostics = mgr.get_diagnostics();
        assert!(!diagnostics.recent_errors.is_empty());
        // Encerramento e reinicialização → nova sessão independente.
        mgr.start_without_admission_for_tests(&id, None, true).expect("restart");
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
        mgr.start_without_admission_for_tests(&id, Some(config), true).expect("start");
        // Força o scheduler a aceitar todos os quadros.
        for _ in 0..10 {
            mgr.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        let stats = mgr.get_statistics();
        assert_eq!(stats.buffer_usage, 3);
        assert!(stats.dropped_frames > 0);
        // Fase 08.1 (item 13): a memória total inclui buffers + prévia +
        // bytes nativos do provedor (staging simulada 800×600×4).
        assert!(
            stats.allocated_memory_bytes <= 3 * 640 * 480 * 4 + 640 * 360 * 4 + 800 * 600 * 4 + 1024
        );
        mgr.stop().expect("stop");
    }

    #[test]
    fn stop_during_capture_leaves_no_session() {
        // Item 25: encerramento durante captura → nenhuma sessão abandonada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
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

    // -- Fase 08.1 (item 17): testes adicionais obrigatórios -------------

    #[test]
    fn critical_pressure_over_several_ticks_stays_suspended() {
        // Item 6 (o bug central da Fase 08): pressão crítica por vários
        // ticks → a sessão PERMANECE suspensa; o tick não retoma sozinho.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        for _ in 0..5 {
            mgr.tick();
            assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        }
        // Só a recuperação autorizada libera o motivo.
        mgr.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_under_critical_pressure_is_rejected() {
        // Item 6/17: inicialização sob pressão crítica → rejeitada (o
        // orçamento não permite).
        let (_wm, mgr, id) = started_manager();
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("start sob pressão crítica");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::ResourceExhausted);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn manual_pause_during_recovery_is_preserved() {
        // Item 6/17: pausa manual durante a recuperação → a pausa é
        // preservada (a recuperação de recursos nunca anula pausa manual).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.pause().expect("pause");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        mgr.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        assert!(mgr.get_status().manual_paused);
        mgr.resume().expect("resume");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn backend_telemetry_loss_is_degraded_not_blocking() {
        // v0.8.2 (modo degradado): a falta de telemetria NÃO suspende a
        // sessão ativa nem bloqueia novas capturas — o espelhamento é
        // nativo (WGC) e continua com aviso visível
        // (`telemetry_unavailable` no status). A reconexão limpa o sinal.
        // O bloqueio continua valendo apenas para pressão crítica
        // confirmada (ver `start_under_critical_pressure_is_rejected`).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.report_backend_unavailable(true).expect("backend off");
        assert!(mgr.get_status().telemetry_unavailable);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
        // Novas capturas NÃO são bloqueadas pela falta de telemetria.
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem telemetria");
        mgr.stop().expect("stop");
        mgr.report_backend_unavailable(false).expect("backend on");
        assert!(!mgr.get_status().telemetry_unavailable);
    }

    #[test]
    fn reselecting_same_window_invalidates_authorization() {
        // Item 10/17: seleção removida e refeita na mesma janela → a
        // autorização anterior é invalidada (a sessão é encerrada).
        let (wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        wm.deselect().expect("deselect");
        wm.select(&id).expect("select novamente");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
    }

    #[test]
    fn resume_after_session_replaced_is_discarded() {
        // Item 10/17: retomada concorrente com nova sessão → a operação
        // antiga é descartada (a nova sessão não é afetada).
        let (_wm, mgr, id) = started_manager();
        let first = mgr.start_without_admission_for_tests(&id, None, true).expect("start A");
        mgr.pause().expect("pause A");
        mgr.stop().expect("stop A");
        let second = mgr.start_without_admission_for_tests(&id, None, true).expect("start B");
        assert_ne!(first.session_id, second.session_id);
        // A "retomada" da sessão antiga não existe mais: a sessão B está
        // em CAPTURING, não em PAUSED — a operação é rejeitada.
        let err = mgr.resume().expect_err("resume da sessão antiga");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidState);
        assert_eq!(mgr.get_status().session.unwrap().session_id, second.session_id);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn old_configuration_frame_is_discarded() {
        // Item 9/17: quadro de configuração anterior → descartado (a
        // geração de configuração é validada, não só as dimensões).
        let (wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { stale_generation: true, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        let _ = wm;
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert!(mgr.get_statistics().invalid_frames >= 1);
        assert_eq!(mgr.get_statistics().buffer_usage, 0);
        assert!(mgr.get_preview_frame().expect("prévia").is_none());
        mgr.stop().expect("stop");
    }

    #[test]
    fn resize_during_pause_reconfigures_before_resume() {
        // Item 9/17: redimensionamento durante a pausa → reconfiguração
        // ANTES da retomada (o frame pool não fica nas dimensões antigas).
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.pause().expect("pause");
        let mut resized = RawWindow::test_window(100, 111, "App");
        resized.outer_right = 1300;
        resized.outer_bottom = 850;
        resized.client_right = 1300;
        resized.client_bottom = 850;
        provider.set_windows(vec![resized]);
        wm.tick();
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        assert!(mgr.get_statistics().reconfigurations >= 1);
        mgr.resume().expect("resume");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        std::thread::sleep(std::time::Duration::from_millis(40));
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 0);
        mgr.stop().expect("stop");
    }

    #[test]
    fn reconfigure_failure_goes_to_safe_state() {
        // Item 9/17: falha de reconfiguração → estado seguro (SUSPENDED
        // com motivo) e nova tentativa após o backoff — nunca volta a
        // CAPTURING sem confirmação.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let capture_provider = Arc::new(MockCaptureProvider::new(MockCaptureConfig {
            fail_reconfigure: true,
            ..Default::default()
        }));
        let mgr = Arc::new(CaptureManager::with_provider(wm.clone(), capture_provider.clone()));
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let mut resized = RawWindow::test_window(100, 111, "App");
        resized.outer_right = 1300;
        resized.outer_bottom = 850;
        resized.client_right = 1300;
        resized.client_bottom = 850;
        provider.set_windows(vec![resized]);
        wm.tick();
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        assert!(!mgr.get_diagnostics().recent_errors.is_empty());
        // Dentro do backoff (1 s): continua suspensa, sem nova tentativa.
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        // Após o backoff, com o provedor recuperado: reconfigura e retoma.
        capture_provider.set_config(MockCaptureConfig::default());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.get_statistics().reconfigurations >= 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn no_frames_is_not_a_device_error() {
        // Item 15/17: erro real do dispositivo NÃO é confundido com
        // ausência de quadro — sem quadros, a sessão continua capturando.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { frames_per_poll: 0, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        for _ in 0..3 {
            mgr.tick();
        }
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_statistics().buffer_usage, 0);
        assert!(mgr.get_diagnostics().recent_errors.is_empty());
        mgr.stop().expect("stop");
    }

    #[test]
    fn graphics_shutdown_failure_records_diagnostic() {
        // Item 15/17: falha no encerramento gráfico → diagnóstico registrado.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { fail_stop: true, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.stop().expect("stop registra o erro sem propagar");
        assert!(!mgr.get_diagnostics().recent_errors.is_empty());
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn preview_of_ended_session_is_discarded() {
        // Item 14/17: prévia de sessão encerrada → descartada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert!(mgr.get_preview_frame().expect("prévia").is_some());
        mgr.stop().expect("stop");
        assert!(mgr.get_preview_frame().expect("prévia").is_none());
    }

    #[test]
    fn presented_frames_are_counted() {
        // Item 13/17: quadros recebidos, processados e apresentados são
        // contados separadamente (T1/T3/T4).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        let stats = mgr.get_statistics();
        assert!(stats.received_frames >= 1);
        assert_eq!(stats.presented_frames, 0);
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        // Fase 08.3 (item 13): a confirmação carrega sessão, gerações e
        // sequência — validada contra o quadro servido.
        let confirmation = PreviewConfirmation {
            session_id: preview.metadata.session_id.clone(),
            session_generation: preview.metadata.session_generation,
            config_generation: preview.metadata.config_generation,
            sequence: preview.metadata.sequence,
        };
        mgr.note_preview_presented(confirmation).expect("note");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // A latência de captura (T0→T1) não é observável: sempre None.
        assert_eq!(mgr.get_statistics().capture_latency_ms, None);
        assert!(mgr.get_statistics().transfer_latency_ms.is_some());
        mgr.stop().expect("stop");
    }

    #[test]
    fn invalid_frame_is_discarded_without_ending_session() {
        // Item 5/15: quadro inválido (formato desconhecido) é descartado
        // e contado — a sessão continua. O mesmo vale para o erro
        // `InvalidFrame` devolvido pelo provedor WGC (ContentSize maior
        // que a textura durante o redimensionamento): só a falha do
        // dispositivo encerra a sessão.
        let (wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { invalid_frames: 1, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        let _ = wm;
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_statistics().invalid_frames, 1);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        std::thread::sleep(std::time::Duration::from_millis(115));
        mgr.tick();
        assert_eq!(mgr.get_statistics().buffer_usage, 1);
        mgr.stop().expect("stop");
    }

    // -- Fase 08.3 (item 15): testes adicionais obrigatórios -------------

    #[test]
    fn start_without_telemetry_uses_conservative_config() {
        // Item 5/15: inicialização sem telemetria → configuração
        // CONSERVADORA (simulação do PDF: Balanced 30 FPS → 10 FPS,
        // 640×640 → 416×416, 3 buffers → 2). A captura NÃO é bloqueada
        // — continua CAPTURING, em modo degradado.
        let (_wm, mgr, id) = started_manager();
        mgr.report_backend_unavailable(true).expect("backend off");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem telemetria");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.get_status().telemetry_unavailable);
        let (_requested, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        // A reserva admitida existe (custo estimado registrado).
        assert!(mgr.reserved_cost().is_some());
        mgr.stop().expect("stop");
        assert!(mgr.reserved_cost().is_none());
    }

    #[test]
    fn telemetry_loss_in_extreme_reduces_effective_profile() {
        // Item 5/15: telemetria perdida em Extreme → redução EFETIVA do
        // perfil (não só aviso visual).
        let (_wm, mgr, id) = started_manager();
        let config = CaptureConfig {
            profile: super::super::capture_types::CaptureProfile::Extreme,
            target_fps: 60,
            max_width: 960,
            max_height: 960,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        mgr.start_without_admission_for_tests(&id, Some(config), true).expect("start Extreme");
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 60);
        mgr.report_backend_unavailable(true).expect("backend off");
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn telemetry_loss_after_critical_preserves_suspension() {
        // Item 5/15: telemetria perdida após CRITICAL → suspensão
        // PRESERVADA (a falta de dados nunca libera uma suspensão
        // confirmada); a retomada continua bloqueada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        mgr.report_backend_unavailable(true).expect("backend off");
        for _ in 0..3 {
            mgr.tick();
            assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        }
        let err = mgr.resume().expect_err("retomada sob pressão crítica");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidState);
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        mgr.stop().expect("stop");
    }

    #[test]
    fn telemetry_recovery_is_gradual() {
        // Item 5/15: telemetria recuperada → recuperação GRADUAL (FPS
        // limitado a 15 na janela de recuperação) e só depois o perfil
        // cheio — sem salto instantâneo.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.report_backend_unavailable(true).expect("backend off");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.report_backend_unavailable(false).expect("backend on");
        assert_eq!(mgr.get_config().1.target_fps, 15);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        // A janela de recuperação expirou: o tick aplica o perfil cheio.
        mgr.tick();
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn selection_change_during_capture_revokes_without_tick() {
        // Item 8/15: troca de seleção durante a captura → autorização
        // invalidada SEM esperar o próximo tick (o poll verifica a
        // revogação antes de buscar o quadro).
        let (wm, mgr, id) = {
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
            let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
            (wm, mgr, ids[0].clone())
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        // Troca de seleção SEM tick: o poll encerra a sessão.
        let ids: Vec<String> = wm
            .list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .map(|w| w.window_id)
            .collect();
        let id_b = ids.into_iter().find(|x| *x != id).expect("id B");
        wm.select(&id_b).expect("select B");
        mgr.poll_cycle();
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("revogada")));
    }

    #[test]
    fn revoked_authorization_delivers_no_preview_frame() {
        // Item 8/15: revogação antes da entrega → quadro NÃO
        // disponibilizado (a prévia já publicada não é servida após a
        // seleção mudar).
        let (wm, mgr, id) = {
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
            let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
            (wm, mgr, ids[0].clone())
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert!(mgr.get_preview_frame().expect("prévia").is_some());
        let ids: Vec<String> = wm
            .list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .map(|w| w.window_id)
            .collect();
        let id_b = ids.into_iter().find(|x| *x != id).expect("id B");
        wm.select(&id_b).expect("select B");
        // Sem tick: a entrega já está impedida.
        assert!(mgr.get_preview_frame().expect("prévia").is_none());
        mgr.stop().expect("stop");
    }

    #[test]
    fn resume_revalidates_all_suspension_reasons() {
        // Item 9/15: a retomada revalida TODOS os motivos de suspensão —
        // pressão crítica que surge após a pausa impede a retomada, e a
        // liberação autorizada (RECOVERING) permite.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.pause().expect("pause");
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        let err = mgr.resume().expect_err("retomada sob pressão crítica");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidState);
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        mgr.apply_resource_state(ResourcePressure::Recovering).expect("recovering");
        mgr.resume().expect("resume após recuperação");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn critical_pressure_during_resume_blocks_resume() {
        // Item 9/15: pressão crítica DURANTE a retomada → retomada
        // impedida (cenário do PDF). Retomadas concorrentes com a
        // aplicação de CRITICAL nunca deixam a sessão em CAPTURING sob
        // pressão crítica: ou a retomada é rejeitada pelo portão central,
        // ou a aplicação de CRITICAL suspende a sessão retomada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.pause().expect("pause");
        let mgr_clone = mgr.clone();
        let handle = std::thread::spawn(move || {
            for _ in 0..50 {
                let _ = mgr_clone.resume();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        std::thread::sleep(Duration::from_millis(5));
        mgr.apply_resource_state(ResourcePressure::Critical).expect("critical");
        handle.join().expect("thread de retomada");
        // Nunca CAPTURING sob pressão crítica; e a retomada segue bloqueada.
        assert_ne!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.resume().is_err());
        mgr.stop().expect("stop");
    }

    #[test]
    fn insufficient_granted_budget_rejects_or_reduces_start() {
        // Item 10/15: orçamento concedido insuficiente → alocação
        // REJEITADA (quando nem a reduzida cabe) ou REDUZIDA.
        let (_wm, mgr, id) = started_manager();
        // RAM concedida de 1 MiB: nem a configuração reduzida cabe.
        mgr.set_granted_budget(ResourceBudget { ram_bytes: Some(1024 * 1024), vram_bytes: None, ..Default::default() })
            .expect("budget");
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("start sem orçamento");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::ResourceExhausted);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        // RAM concedida de 6 MiB: a pedida (pico 10,5 MiB) não cabe,
        // mas a reduzida (pico ~5,8 MiB) cabe → início com configuração
        // reduzida (Fase 08.5, item 8: a RAM inclui o vetor de pixels
        // nativos e a admissão compara o pico).
        mgr.set_granted_budget(ResourceBudget { ram_bytes: Some(6 * 1024 * 1024), vram_bytes: None, ..Default::default() })
            .expect("budget");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start com redução");
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn unknown_vram_grant_is_not_treated_as_zero() {
        // Item 10/15: VRAM desconhecida (None) NÃO é zero — a admissão
        // não é bloqueada por falta de medição; só o teto global e os
        // limites conhecidos valem.
        let (_wm, mgr, id) = started_manager();
        mgr.set_granted_budget(ResourceBudget { ram_bytes: None, vram_bytes: None, ..Default::default() })
            .expect("budget");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start com VRAM desconhecida");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
        // VRAM concedida ZERO é um limite real (diferente de desconhecida).
        mgr.set_granted_budget(ResourceBudget { ram_bytes: None, vram_bytes: Some(0), ..Default::default() })
            .expect("budget");
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("start com VRAM zero");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::ResourceExhausted);
    }

    #[test]
    fn resize_above_budget_is_refused() {
        // Item 10/15: redimensionamento acima do orçamento →
        // reconfiguração IMPEDIDA (estado seguro, sem recriar superfícies).
        // VRAM concedida de 6 MiB cabe na sessão 800×600 (5,76 MiB), mas
        // não no redimensionamento para 1920×1080 (24,9 MiB).
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.set_granted_budget(ResourceBudget { ram_bytes: None, vram_bytes: Some(6 * 1024 * 1024), ..Default::default() })
            .expect("budget");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        assert_eq!(mgr.get_statistics().reconfigurations, 0);
        let mut resized = RawWindow::test_window(100, 111, "App");
        resized.outer_right = 2020;
        resized.outer_bottom = 1180;
        resized.client_right = 2020;
        resized.client_bottom = 1180;
        provider.set_windows(vec![resized]);
        wm.tick();
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        assert_eq!(mgr.get_statistics().reconfigurations, 0);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("orçamento")));
        mgr.stop().expect("stop");
    }

    #[test]
    fn provider_content_size_divergence_reconfigures_safely() {
        // Item 11/15: ContentSize divergente → reconfiguração SEGURA
        // guiada pelo provedor (não uma sequência de descartes sem
        // recuperação). A geometria externa ainda está em 800×600; o
        // provedor emite 1280×720 — o ContentSize nativo vence.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let provider = Arc::new(MockCaptureProvider::new(MockCaptureConfig {
                content_size: Some((1280, 720)),
                ..Default::default()
            }));
            let mgr = Arc::new(CaptureManager::with_provider(wm.clone(), provider.clone()));
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.get_statistics().reconfigurations >= 1);
        assert!(mgr.get_statistics().invalid_frames >= 1);
        // O Window Manager ainda informa 800×600 (defasado): a graça do
        // provedor (500 ms) impede a reconfiguração de volta para o
        // tamanho antigo — sem ping-pong — e os quadros voltam válidos
        // na nova geometria nativa.
        std::thread::sleep(std::time::Duration::from_millis(40));
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_statistics().invalid_frames, 1);
        assert_eq!(mgr.get_statistics().reconfigurations, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn transient_pool_errors_do_not_end_session() {
        // Item 12/15: falhas TRANSITÓRIAS do frame pool → a sessão
        // continua; os quadros voltam após os erros.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { pool_errors: 3, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        for _ in 0..6 {
            mgr.tick();
            std::thread::sleep(std::time::Duration::from_millis(115));
        }
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr.get_statistics().buffer_usage >= 1);
        assert!(mgr.get_diagnostics().recent_errors.is_empty());
        mgr.stop().expect("stop");
    }

    #[test]
    fn persistent_pool_failures_recover_with_limits() {
        // Item 12/15: falhas PERSISTENTES do frame pool → diagnóstico +
        // UMA tentativa limitada de recuperação (recriação do pool), sem
        // encerrar a sessão enquanto a recuperação funciona e sem
        // recriação em loop (cooldown de 30 s).
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { persistent_pool_errors: true, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        for _ in 0..45 {
            mgr.poll_cycle();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("frame pool")));
        // Recuperação LIMITADA: exatamente uma recriação do pool.
        assert_eq!(mgr.get_statistics().reconfigurations, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn repeated_preview_confirmation_is_not_counted_twice() {
        // Item 13/15: confirmação repetida de prévia → NÃO contabilizada
        // duas vezes; confirmação de sessão anterior, de geração antiga
        // ou de quadro nunca servido → descartada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        let confirmation = PreviewConfirmation {
            session_id: preview.metadata.session_id.clone(),
            session_generation: preview.metadata.session_generation,
            config_generation: preview.metadata.config_generation,
            sequence: preview.metadata.sequence,
        };
        mgr.note_preview_presented(confirmation.clone()).expect("note 1");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Repetida: não conta de novo.
        mgr.note_preview_presented(confirmation.clone()).expect("note 2");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Sessão anterior: descartada.
        let mut wrong = confirmation.clone();
        wrong.session_id = "cap-anterior".to_string();
        mgr.note_preview_presented(wrong).expect("note sessão anterior");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Geração de configuração anterior: descartada.
        let mut wrong = confirmation.clone();
        wrong.config_generation = confirmation.config_generation.saturating_sub(1);
        mgr.note_preview_presented(wrong).expect("note geração anterior");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Quadro nunca servido: descartado.
        let mut wrong = confirmation.clone();
        wrong.sequence = confirmation.sequence + 100;
        mgr.note_preview_presented(wrong).expect("note nunca servido");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn previous_session_confirmation_is_discarded() {
        // Item 13/15: confirmação de sessão anterior → descartada (não
        // contamina a sessão nova).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start A");
        mgr.tick();
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        let session_a = preview.metadata.session_id.clone();
        let generation_a = preview.metadata.session_generation;
        mgr.stop().expect("stop A");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start B");
        let confirmation = PreviewConfirmation {
            session_id: session_a,
            session_generation: generation_a,
            config_generation: preview.metadata.config_generation,
            sequence: preview.metadata.sequence,
        };
        mgr.note_preview_presented(confirmation).expect("note sessão anterior");
        assert_eq!(mgr.get_statistics().presented_frames, 0);
        mgr.stop().expect("stop B");
    }

    #[test]
    fn shutdown_with_active_graphics_op_keeps_handle_until_finished() {
        // Item 12/15: encerramento com operação gráfica ativa → o
        // timeout NÃO descarta o acompanhamento da thread: o estado fica
        // `StopTimeout` com o handle mantido, e um novo `shutdown()`
        // retoma o join até a finalização (sem sessão abandonada).
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { poll_delay_ms: 200, ..Default::default() },
            );
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.start_background_tasks();
        // Deixa a thread de fundo entrar numa operação gráfica (200 ms).
        std::thread::sleep(std::time::Duration::from_millis(50));
        mgr.shutdown_with_timeout(Duration::from_millis(50));
        assert_eq!(mgr.shutdown_state(), ShutdownState::StopTimeout);
        // A thread finaliza sozinha (verifica `stopping` a cada ciclo);
        // o segundo encerramento retoma o join e para a sessão.
        std::thread::sleep(std::time::Duration::from_millis(400));
        mgr.shutdown();
        assert_eq!(mgr.shutdown_state(), ShutdownState::Stopped);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_diagnostics().recent_errors.iter().any(|e| e.contains("não finalizou")));
    }

    #[test]
    fn clean_shutdown_reaches_stopped_state() {
        // Item 12: encerramento limpo → estado `Stopped`, sem sessão.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        mgr.shutdown();
        assert_eq!(mgr.shutdown_state(), ShutdownState::Stopped);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.reserved_cost().is_none());
    }

    // -- Fase 08.4 (item 14): testes adicionais obrigatórios -------------

    #[test]
    fn initialization_before_frontend_sync_uses_conservative_mode() {
        // Item 8/14: inicialização ANTES da sincronização do frontend →
        // modo CONSERVADOR (telemetria desconhecida = limites
        // conservadores, nunca perfil cheio sem confirmação). A captura
        // NÃO é bloqueada — continua CAPTURING, em modo degradado.
        let (_wm, mgr, id) = unsynced_manager();
        assert!(mgr.get_status().telemetry_unavailable);
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem telemetria");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        let (_requested, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn reduced_budget_during_capture_reduces_config() {
        // Item 6/14: orçamento reduzido durante a captura → configuração
        // reduzida (a sessão continua capturando, com limites menores).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        assert_eq!(mgr.get_config().1.target_fps, 30);
        // RAM de 6 MiB: a pedida (pico 10,5 MiB) não cabe, mas a
        // reduzida (pico ~5,8 MiB) cabe → redução, sem suspensão.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn budget_reduction_survives_many_ticks() {
        // Item 6/14 (o bug central da Fase 08.4): vários ticks após a
        // redução por orçamento → a redução é PRESERVADA (o tick usa a
        // mesma política central e não restaura o perfil elevado).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        for _ in 0..5 {
            mgr.tick();
            let (_r, effective) = mgr.get_config();
            assert_eq!(effective.target_fps, 10);
            assert_eq!(effective.max_buffers, 2);
            assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        }
        mgr.stop().expect("stop");
    }

    #[test]
    fn recovered_budget_re_evaluates_suspension() {
        // Item 6/14: orçamento insuficiente → suspensão com
        // `BudgetExceeded`; orçamento recuperado → reavaliação da
        // suspensão (retomada) — sem anular outros motivos.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        // RAM de 1 MiB: nem a reduzida cabe → suspensão.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        // Orçamento recuperado (sem concessão = só o teto global) →
        // retomada e perfil cheio de volta.
        mgr.set_granted_budget(ResourceBudget::unknown()).expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn recovered_budget_does_not_clear_manual_pause() {
        // Item 6/14: a recuperação do orçamento NUNCA anula outros
        // motivos de suspensão — a pausa manual é preservada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.pause().expect("pause");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        // Pausada, com o motivo de orçamento registrado (sem transição
        // para Suspended — a pausa manual já bloqueia a captura).
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        mgr.set_granted_budget(ResourceBudget::unknown()).expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Paused);
        assert!(mgr.get_status().manual_paused);
        mgr.resume().expect("resume");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn elevated_profile_with_insufficient_grant_is_limited_or_rejected() {
        // Item 6/14: perfil elevado (Extreme) com concessão insuficiente
        // → limitado (quando a reduzida cabe) ou rejeitado (quando nem
        // ela cabe).
        let (_wm, mgr, id) = started_manager();
        let config = CaptureConfig {
            profile: super::super::capture_types::CaptureProfile::Extreme,
            target_fps: 60,
            max_width: 960,
            max_height: 960,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        // RAM de 6 MiB: a pedida não cabe, a reduzida cabe → início
        // LIMITADO (não rejeitado).
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        mgr.start_without_admission_for_tests(&id, Some(config.clone()), true).expect("start limitado");
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
        // RAM de 1 MiB: nem a reduzida cabe → início REJEITADO.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        let err = mgr.start_without_admission_for_tests(&id, Some(config), true).expect_err("start sem orçamento");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::ResourceExhausted);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn stale_session_budget_response_is_discarded() {
        // Item 7.2/14: resposta de orçamento de sessão antiga →
        // DESCARTADA (o orçamento anterior é mantido e a configuração
        // não muda). Vale para id de sessão, geração e revisão obsoleta.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let session_id = mgr.get_status().session.expect("sessão").session_id;
        let generation = mgr.get_status().session.expect("sessão").generation;
        let effective_before = mgr.get_config().1;
        // Concessão de OUTRA sessão: descartada.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024),
            vram_bytes: None,
            session_id: Some("cap-antiga".to_string()),
            session_generation: Some(generation),
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1, effective_before);
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        // Concessão da sessão certa, geração errada: descartada.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024),
            vram_bytes: None,
            session_id: Some(session_id.clone()),
            session_generation: Some(generation + 1),
            budget_revision: Some(1),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1, effective_before);
        // Concessão válida (revisão 5): aplicada — reduz a configuração.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            session_id: Some(session_id.clone()),
            session_generation: Some(generation),
            budget_revision: Some(5),
            backend_session_id: Some("backend-1".to_string()),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        // Revisão OBSOLETA (3 <= 5): descartada — a redução permanece
        // (o orçamento anterior, de 6 MiB, continua valendo).
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024 * 1024),
            vram_bytes: None,
            session_id: Some(session_id.clone()),
            session_generation: Some(generation),
            budget_revision: Some(3),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("descartada")));
        mgr.stop().expect("stop");
    }

    #[test]
    fn legacy_budget_does_not_overwrite_identified_grant() {
        // Item 7.2/14: concessão legada (sem identidade) NÃO sobrescreve
        // uma concessão identificada já aplicada à sessão ativa.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let session_id = mgr.get_status().session.expect("sessão").session_id;
        let generation = mgr.get_status().session.expect("sessão").generation;
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            session_id: Some(session_id),
            session_generation: Some(generation),
            budget_revision: Some(1),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        // Legada, generosa: seria o bastante para o perfil cheio — mas
        // é descartada por conflito com a concessão identificada.
        mgr.set_granted_budget(ResourceBudget::unknown()).expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.stop().expect("stop");
    }

    #[test]
    fn new_session_does_not_reuse_previous_grant() {
        // Item 7.2/14: nova sessão após concessão anterior → o orçamento
        // antigo NÃO é reutilizado (a concessão identificada da sessão
        // anterior é descartada no `start_inner`).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start A");
        let session_a = mgr.get_status().session.expect("sessão").session_id;
        let generation_a = mgr.get_status().session.expect("sessão").generation;
        // Concessão identificada para A, que força a configuração reduzida.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            session_id: Some(session_a),
            session_generation: Some(generation_a),
            budget_revision: Some(1),
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.stop().expect("stop A");
        // Sessão B: sem a concessão de A, o perfil cheio volta.
        mgr.start_without_admission_for_tests(&id, None, true).expect("start B");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 30);
        assert_eq!((effective.max_width, effective.max_height), (640, 640));
        assert_eq!(effective.max_buffers, 3);
        mgr.stop().expect("stop B");
    }

    #[test]
    fn native_resize_updates_reservation() {
        // Item 7.2/14: redimensionamento nativo → reserva ATUALIZADA
        // (não só na inicialização).
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.report_backend_unavailable(false).expect("sincronização");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let before = mgr.reserved_cost().expect("reserva inicial");
        // 800×600: VRAM = 3 × 800×600×4; RAM = 3 × 640×480×4 + prévia
        // + vetor de pixels nativos 800×600×4 (Fase 08.5, item 8).
        assert_eq!(before.vram_bytes, 3 * 800 * 600 * 4);
        assert_eq!(before.ram_bytes, 3 * 640 * 480 * 4 + 640 * 360 * 4 + 800 * 600 * 4);
        // Janela maior (1200×750): a reserva acompanha as novas
        // dimensões nativas — VRAM sobe, RAM processada cai (a saída
        // processada continua limitada a 640, com outra proporção).
        let mut resized = RawWindow::test_window(100, 111, "App");
        resized.outer_right = 1300;
        resized.outer_bottom = 850;
        resized.client_right = 1300;
        resized.client_bottom = 850;
        provider.set_windows(vec![resized]);
        wm.tick();
        mgr.tick();
        assert!(mgr.get_statistics().reconfigurations >= 1);
        let after = mgr.reserved_cost().expect("reserva atualizada");
        assert!(after.vram_bytes > before.vram_bytes);
        assert_ne!(after.ram_bytes, before.ram_bytes);
        mgr.stop().expect("stop");
    }

    #[test]
    fn degraded_mode_with_small_frames_caps_at_two_buffers() {
        // Item 8/14: modo degradado com quadros pequenos → MÁXIMO de
        // dois buffers (a capacidade em posições cai junto com o teto
        // de bytes — o teto de bytes sozinho não limitaria a contagem).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        // Enche o buffer (3 posições no perfil cheio).
        for _ in 0..3 {
            mgr.tick();
            std::thread::sleep(Duration::from_millis(40));
        }
        assert_eq!(mgr.get_statistics().buffer_capacity, 3);
        assert_eq!(mgr.get_statistics().buffer_usage, 3);
        mgr.report_backend_unavailable(true).expect("backend off");
        let stats = mgr.get_statistics();
        assert_eq!(stats.buffer_capacity, 2);
        assert!(stats.buffer_usage <= 2);
        let (_r, effective) = mgr.get_config();
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn revoked_authorization_delivers_no_frame_to_consumer() {
        // Item 9/14: revogação antes da entrega ao consumidor → quadro
        // INDISPONÍVEL também pelo `latest_frame_for_consumer` (o
        // portão central vale para todos os consumidores, não só para a
        // prévia visual).
        let (wm, mgr, id) = {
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
            let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
            mgr.report_backend_unavailable(false).expect("sincronização");
            (wm, mgr, ids[0].clone())
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert!(mgr.latest_frame_for_consumer().is_some());
        let ids: Vec<String> = wm
            .list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .map(|w| w.window_id)
            .collect();
        let id_b = ids.into_iter().find(|x| *x != id).expect("id B");
        wm.select(&id_b).expect("select B");
        // Sem tick: o portão central já impede a entrega ao consumidor.
        assert!(mgr.latest_frame_for_consumer().is_none());
        assert!(mgr.get_preview_frame().expect("prévia").is_none());
        mgr.stop().expect("stop");
    }

    #[test]
    fn partial_preview_confirmation_is_rejected() {
        // Item 13/14: confirmação parcial de prévia → REJEITADA. No
        // Rust, a identidade é obrigatória no tipo (`PreviewConfirmation`
        // sem `Option`) e o comando IPC exige os três campos — uma
        // confirmação com identidade divergente (ou de quadro nunca
        // servido) não conta.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        let base = PreviewConfirmation {
            session_id: preview.metadata.session_id.clone(),
            session_generation: preview.metadata.session_generation,
            config_generation: preview.metadata.config_generation,
            sequence: preview.metadata.sequence,
        };
        // Identidade vazia/divergente: rejeitada.
        let mut wrong = base.clone();
        wrong.session_id = String::new();
        mgr.note_preview_presented(wrong).expect("note id vazio");
        assert_eq!(mgr.get_statistics().presented_frames, 0);
        let mut wrong = base.clone();
        wrong.session_generation += 1;
        mgr.note_preview_presented(wrong).expect("note geração errada");
        assert_eq!(mgr.get_statistics().presented_frames, 0);
        let mut wrong = base.clone();
        wrong.config_generation += 1;
        mgr.note_preview_presented(wrong).expect("note config errada");
        assert_eq!(mgr.get_statistics().presented_frames, 0);
        // Quadro nunca servido: rejeitado.
        let mut wrong = base.clone();
        wrong.sequence += 100;
        mgr.note_preview_presented(wrong).expect("note nunca servido");
        assert_eq!(mgr.get_statistics().presented_frames, 0);
        // A confirmação completa e correta conta exatamente uma vez.
        mgr.note_preview_presented(base).expect("note correta");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        mgr.stop().expect("stop");
    }

    #[test]
    fn shutdown_timeout_with_held_mutex_does_not_block() {
        // Item 11/14: timeout com o bloqueio interno ocupado → o
        // encerramento NÃO bloqueia indefinidamente. A thread de fundo
        // está dentro de uma operação gráfica longa (2 s) segurando o
        // bloqueio interno; o encerramento com timeout de 50 ms deve
        // retornar rápido (sem aguardar o bloqueio) com `StopTimeout`,
        // e o diagnóstico do timeout é registrado sem o bloqueio.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { poll_delay_ms: 2000, ..Default::default() },
            );
            mgr.report_backend_unavailable(false).expect("sincronização");
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.start_background_tasks();
        // Deixa a thread de fundo entrar na operação gráfica (que segura
        // o bloqueio interno durante o `poll_delay_ms`).
        std::thread::sleep(std::time::Duration::from_millis(100));
        let started = Instant::now();
        mgr.shutdown_with_timeout(Duration::from_millis(50));
        let elapsed = started.elapsed();
        assert_eq!(mgr.shutdown_state(), ShutdownState::StopTimeout);
        assert_eq!(mgr.shutdown_timeout_count(), 1);
        // Retornou sem aguardar a operação gráfica (2 s): folga ampla.
        assert!(
            elapsed < Duration::from_millis(1500),
            "encerramento bloqueou no bloqueio interno: {elapsed:?}"
        );
        // A thread finaliza sozinha; o segundo encerramento retoma o
        // join e para a sessão (recursos acompanhados até o fim).
        std::thread::sleep(std::time::Duration::from_millis(2500));
        mgr.shutdown();
        assert_eq!(mgr.shutdown_state(), ShutdownState::Stopped);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("não finalizou")));
    }

    #[test]
    fn persistent_shutdown_timeout_stays_timeout_and_keeps_handle() {
        // Fase 08.5, item 10 / item 13: timeout PERSISTENTE — a segunda
        // tentativa também atinge o timeout (operação gráfica de 3 s
        // ainda em curso). O estado permanece `StopTimeout`, o contador
        // registra as DUAS tentativas e o handle da thread permanece
        // acompanhado (nunca descartado): quando a operação termina, o
        // encerramento seguinte retoma o join e confirma `Stopped`.
        // `main.rs` classifica esse estado persistente como encerramento
        // FORÇADO (nunca limpo) — ver `classify_capture_shutdown`.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let mgr = manager_with_provider(
                wm.clone(),
                MockCaptureConfig { poll_delay_ms: 3000, ..Default::default() },
            );
            mgr.report_backend_unavailable(false).expect("sincronização");
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.start_background_tasks();
        std::thread::sleep(std::time::Duration::from_millis(100));
        mgr.shutdown_with_timeout(Duration::from_millis(50));
        assert_eq!(mgr.shutdown_state(), ShutdownState::StopTimeout);
        assert_eq!(mgr.shutdown_timeout_count(), 1);
        // Segunda tentativa, ainda dentro da operação gráfica: timeout
        // de novo — sem falsa confirmação.
        mgr.shutdown_with_timeout(Duration::from_millis(50));
        assert_eq!(mgr.shutdown_state(), ShutdownState::StopTimeout);
        assert_eq!(mgr.shutdown_timeout_count(), 2);
        assert!(
            mgr.background_started(),
            "handle da thread mantido para nova tentativa de encerramento"
        );
        // A thread finaliza sozinha; o encerramento seguinte confirma.
        std::thread::sleep(std::time::Duration::from_millis(3500));
        mgr.shutdown();
        assert_eq!(mgr.shutdown_state(), ShutdownState::Stopped);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn divergent_content_size_beyond_500ms_does_not_ping_pong() {
        // Item 12/14: ContentSize divergente por mais de 500 ms → SEM
        // alternância repetitiva. O provedor confirma 1280×720 enquanto
        // o Window Manager continua informando 800×600: o tamanho do
        // provedor, uma vez confirmado, não volta ao anterior só porque
        // o WM diverge — a divergência persistente é um sinal, não um
        // ping-pong entre duas configurações.
        let (_wm, mgr, id) = {
            let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
            let window_id = selected_window_id(&wm);
            wm.select(&window_id).expect("select");
            let provider = Arc::new(MockCaptureProvider::new(MockCaptureConfig {
                content_size: Some((1280, 720)),
                ..Default::default()
            }));
            let mgr = Arc::new(CaptureManager::with_provider(wm.clone(), provider.clone()));
            mgr.report_backend_unavailable(false).expect("sincronização");
            (wm, mgr, window_id)
        };
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_statistics().reconfigurations, 1);
        assert_eq!(mgr.get_statistics().invalid_frames, 1);
        // Bem além da janela de tolerância de 500 ms, com o WM ainda
        // divergente: nenhuma reconfiguração de volta — uma única
        // reconfiguração no total, quadros válidos na geometria nativa.
        std::thread::sleep(std::time::Duration::from_millis(600));
        for _ in 0..3 {
            mgr.tick();
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_statistics().reconfigurations, 1);
        assert_eq!(mgr.get_statistics().invalid_frames, 1);
        assert!(mgr.get_statistics().buffer_usage >= 1);
        mgr.stop().expect("stop");
    }

    // -- Fase 08.5 (itens 6–9, 13): garantias específicas --

    #[test]
    fn backend_restart_accepts_new_revision_sequence() {
        // Item 6/13 (cenário do PDF): Backend A — Revisão 25; backend
        // reinicia (Backend B — Revisão 1). Comparação só por revisão
        // descartaria a concessão nova; a política esperada é validar
        // a nova instância e reiniciar a ordenação.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let session_id = mgr.get_status().session.expect("sessão").session_id;
        let generation = mgr.get_status().session.expect("sessão").generation;
        // Backend A, revisão 25: aplicada (reduz a configuração).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(session_id.clone()),
                session_generation: Some(generation),
                budget_revision: Some(25),
                backend_session_id: Some("backend-A".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        // Backend B (reiniciado), revisão 1: ACEITA — nova instância
        // validada, ordenação reiniciada; o perfil cheio volta.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(session_id.clone()),
                session_generation: Some(generation),
                budget_revision: Some(1),
                backend_session_id: Some("backend-B".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        assert_eq!(mgr.get_config().1.target_fps, 30);
        // A ordenação da instância nova vale daqui em diante: revisão 1
        // de B, repetida, é obsoleta e descartada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024),
                vram_bytes: None,
                session_id: Some(session_id.clone()),
                session_generation: Some(generation),
                budget_revision: Some(1),
                backend_session_id: Some("backend-B".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn grant_from_previous_backend_instance_is_discarded() {
        // Item 6/13: concessão do backend ANTERIOR, chegando depois que
        // a instância nova já concedeu, é uma resposta ATRASADA —
        // descartada, nunca tratada como "nova instância" (o que
        // reiniciaria a ordenação a cada resposta atrasada).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let session_id = mgr.get_status().session.expect("sessão").session_id;
        let generation = mgr.get_status().session.expect("sessão").generation;
        let grant = |ram: u64, revision: u64, backend: &str| ResourceBudget {
            ram_bytes: Some(ram),
            vram_bytes: None,
            session_id: Some(session_id.clone()),
            session_generation: Some(generation),
            budget_revision: Some(revision),
            backend_session_id: Some(backend.to_string()),
            ..Default::default()
        };
        mgr.set_granted_budget(grant(6 * 1024 * 1024, 25, "backend-A")).expect("budget A");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.set_granted_budget(grant(1024 * 1024 * 1024, 1, "backend-B")).expect("budget B");
        assert_eq!(mgr.get_config().1.target_fps, 30);
        // Resposta atrasada do backend A (revisão 26, maior que 25):
        // descartada — a instância A já foi substituída por B.
        let outcome = mgr.set_granted_budget(grant(1024, 26, "backend-A")).expect("budget A atrasado");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        assert!(outcome.reason.as_deref().unwrap_or("").contains("anterior"));
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn discarded_grant_returns_explicit_discard_not_applied() {
        // Item 6/13: concessão descartada pelo Rust → resultado
        // EXPLÍCITO de descarte (não sucesso de aplicação). O frontend
        // só registra aplicação quando o resultado é `applied`.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        let session_id = mgr.get_status().session.expect("sessão").session_id;
        let generation = mgr.get_status().session.expect("sessão").generation;
        // Concessão válida primeiro (revisão 5).
        let applied = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(session_id.clone()),
                session_generation: Some(generation),
                budget_revision: Some(5),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(applied.outcome, GrantOutcomeKind::Applied);
        assert!(applied.reason.is_none());
        // Revisão obsoleta (3 <= 5): descarte explícito, com motivo — e
        // o estado devolvido junto mostra que nada mudou.
        let discarded = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(session_id.clone()),
                session_generation: Some(generation),
                budget_revision: Some(3),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(discarded.outcome, GrantOutcomeKind::Discarded);
        assert_ne!(discarded.outcome, GrantOutcomeKind::Applied);
        assert!(discarded.reason.as_deref().unwrap_or("").contains("obsoleta"));
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.stop().expect("stop");
    }

    #[test]
    fn cancelled_admission_invalidates_reservation() {
        // Item 7/13: admissão cancelada → reserva invalidada. A
        // concessão vinculada à tentativa não pode mais ser transferida
        // para nenhuma sessão: o início seguinte usa o orçamento
        // vigente (sem a concessão cancelada).
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        assert_eq!(mgr.pending_admission_id().as_deref(), Some(admission.admission_id.as_str()));
        // Negociação pré-sessão: concessão de 1 GiB vinculada à tentativa.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Início cancelado: a reserva é invalidada.
        mgr.cancel_admission(&admission.admission_id).expect("cancel");
        assert_eq!(mgr.pending_admission_id(), None);
        // Cancelar de novo é erro (tentativa já invalidada).
        assert!(mgr.cancel_admission(&admission.admission_id).is_err());
        // A concessão cancelada NÃO vaza para a sessão: com orçamento
        // insuficiente vigente, o início é reduzido/rejeitado — nunca
        // com o 1 GiB cancelado.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("start sem orçamento");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::ResourceExhausted);
    }

    #[test]
    fn admission_grant_transfers_to_created_session() {
        // Item 7/13: sessão criada a partir da tentativa → a reserva é
        // TRANSFERIDA para a sessão (a concessão passa a identificar a
        // sessão criada, e a tentativa é consumida).
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(2),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        let info = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        assert_eq!(mgr.pending_admission_id(), None);
        // A concessão transferida rege a sessão: 6 MiB → reduzida.
        assert_eq!(mgr.get_config().1.target_fps, 10);
        // Uma concessão da mesma instância, revisão maior, para a sessão
        // criada, aplica normalmente (a ordenação continua na sessão).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(info.session_id.clone()),
                session_generation: Some(info.generation),
                budget_revision: Some(3),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn recovered_budget_preserves_requested_profile() {
        // Item 7/13: orçamento recuperado → PERFIL SOLICITADO
        // preservado. A política central nunca sobrescreve o solicitado
        // com a configuração degradada: durante a redução, o solicitado
        // continua sendo o perfil pedido; na recuperação, ele volta.
        let (_wm, mgr, id) = started_manager();
        let requested = CaptureConfig {
            profile: super::super::capture_types::CaptureProfile::Extreme,
            target_fps: 60,
            max_width: 960,
            max_height: 960,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        mgr.start_without_admission_for_tests(&id, Some(requested.clone()), true).expect("start");
        assert_eq!(mgr.get_config().0, requested);
        assert_eq!(mgr.get_config().1.target_fps, 60);
        // Orçamento reduzido: a EFETIVA cai, a SOLICITADA não muda.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert_eq!(mgr.get_config().0, requested);
        // Orçamento recuperado: a efetiva volta ao solicitado.
        mgr.set_granted_budget(ResourceBudget::unknown()).expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        assert_eq!(mgr.get_config().0, requested);
        assert_eq!(mgr.get_config().1.target_fps, 60);
        assert_eq!((mgr.get_config().1.max_width, mgr.get_config().1.max_height), (960, 960));
        mgr.stop().expect("stop");
    }

    #[test]
    fn suspension_by_insufficient_budget_releases_documented_resources() {
        // Item 8/13: suspensão por memória insuficiente → recursos
        // liberados conforme a política documentada: buffers
        // processados e prévia são liberados (uso do buffer zera); as
        // superfícies nativas (frame pool + staging, no handle gráfico)
        // são MANTIDAS para retomada imediata — a reserva continua
        // registrada com o custo delas.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        // Enche o buffer com quadros processados.
        for _ in 0..3 {
            mgr.tick();
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(mgr.get_statistics().buffer_usage >= 1);
        let allocated_before = mgr.get_statistics().allocated_memory_bytes;
        assert!(allocated_before > 0);
        // Orçamento insuficiente (1 MiB): nem a reduzida cabe → suspensão.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024),
            vram_bytes: None,
            ..Default::default()
        })
        .expect("budget");
        assert_eq!(mgr.get_status().state, CaptureState::Suspended);
        // Buffers processados liberados; só as superfícies nativas
        // permanecem (staging simulada: 800×600×4).
        let stats = mgr.get_statistics();
        assert_eq!(stats.buffer_usage, 0);
        assert_eq!(stats.allocated_memory_bytes, 800 * 600 * 4);
        assert!(stats.allocated_memory_bytes < allocated_before);
        // A reserva continua registrada (superfícies mantidas).
        assert!(mgr.reserved_cost().is_some());
        mgr.stop().expect("stop");
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    #[test]
    fn processed_resolution_change_invalidates_previous_generation_without_recreating_pool() {
        // Item 9/13: alteração da resolução processada → geração
        // anterior invalidada SEM recriar o frame pool. A geração
        // NATIVA não muda (nenhuma reconfiguração); a geração
        // PROCESSADA incrementa; a confirmação de prévia da geração
        // antiga é descartada.
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        let preview = mgr.get_preview_frame().expect("prévia").expect("quadro");
        let (native_before, processed_before) = mgr.frame_generations().expect("gerações");
        assert_eq!(native_before, processed_before);
        let base = PreviewConfirmation {
            session_id: preview.metadata.session_id.clone(),
            session_generation: preview.metadata.session_generation,
            config_generation: preview.metadata.config_generation,
            sequence: preview.metadata.sequence,
        };
        // A confirmação da geração atual conta.
        mgr.note_preview_presented(base.clone()).expect("note");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Muda SÓ a resolução processada (Custom 320×320): sem
        // reconfiguração do frame pool.
        let smaller = CaptureConfig {
            profile: super::super::capture_types::CaptureProfile::Custom,
            target_fps: 30,
            max_width: 320,
            max_height: 320,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let effective = mgr.update_config(smaller.clone()).expect("update");
        assert_eq!((effective.max_width, effective.max_height), (320, 320));
        let (native_after, processed_after) = mgr.frame_generations().expect("gerações");
        assert_eq!(native_after, native_before, "o frame pool não foi recriado");
        assert_eq!(processed_after, processed_before + 1, "a geração processada invalidou a anterior");
        assert_eq!(mgr.get_statistics().reconfigurations, 0);
        // A confirmação da geração antiga (prévia de antes da mudança)
        // é descartada — não conta duas vezes.
        mgr.note_preview_presented(base).expect("note antiga");
        assert_eq!(mgr.get_statistics().presented_frames, 1);
        // Quadro novo, na geração processada nova: confirmação conta.
        std::thread::sleep(std::time::Duration::from_millis(40));
        mgr.tick();
        let preview2 = mgr.get_preview_frame().expect("prévia").expect("quadro");
        assert_eq!(preview2.metadata.config_generation, processed_after);
        assert_eq!((preview2.width, preview2.height), (320, 240));
        mgr.note_preview_presented(PreviewConfirmation {
            session_id: preview2.metadata.session_id.clone(),
            session_generation: preview2.metadata.session_generation,
            config_generation: preview2.metadata.config_generation,
            sequence: preview2.metadata.sequence,
        })
        .expect("note nova");
        assert_eq!(mgr.get_statistics().presented_frames, 2);
        // Consumidor assíncrono valida as duas gerações.
        let (native, processed, _slot) =
            mgr.latest_processed_frame_for_consumer().expect("quadro do consumidor");
        assert_eq!(native, native_after);
        assert_eq!(processed, processed_after);
        mgr.stop().expect("stop");
    }

    #[test]
    fn native_identity_changed_before_start_rejects_capture() {
        // Item 9/13: identidade nativa alterada antes do início →
        // captura REJEITADA. A janela foi encerrada no Windows depois
        // da seleção (o inventário interno ainda a conhece), e a
        // revalidação nativa — consulta fresca ao Windows — detecta
        // antes de criar a sessão gráfica.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.report_backend_unavailable(false).expect("sincronização");
        // A janela some no Windows (sem nova descoberta — o snapshot
        // interno ainda a conhece).
        provider.set_windows(vec![]);
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("início com origem encerrada");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        // Processo recriado com o mesmo HWND (PID diferente): a
        // identidade nativa mudou — também rejeitado.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let wm = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let mgr = manager_with_provider(wm.clone(), MockCaptureConfig::default());
        mgr.report_backend_unavailable(false).expect("sincronização");
        let mut recreated = RawWindow::test_window(100, 222, "App");
        recreated.process_start_time = 2_000_000;
        provider.set_windows(vec![recreated]);
        let err = mgr.start_without_admission_for_tests(&id, None, true).expect_err("início com processo recriado");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
    }

    // -- Fase 08.6 (itens 6, 7 e 9): testes adicionais obrigatórios ----
    //
    // NOTA: estes testes foram ESCRITOS mas NÃO EXECUTADOS aqui — a VM
    // Linux não tem `cargo` nem toolchain Rust/Windows, então nenhum
    // teste Rust pode ser compilado ou rodado neste ambiente. Eles
    // precisam ser executados no Windows (`cargo test`) antes de
    // qualquer homologação da v0.8.6.

    /// Fonte controlada de instância vigente do backend (simula o
    /// Backend Bridge sem conexão real): o valor compartilhado é a
    /// instância vigente — `None` = backend desconectado / sem
    /// identidade confirmada. O teste muda o valor no meio do teste
    /// para simular desconexão e reconexão com outra instância.
    fn backend_source(
        mgr: &CaptureManager,
    ) -> Arc<std::sync::Mutex<Option<String>>> {
        let current = Arc::new(std::sync::Mutex::new(None::<String>));
        let shared = current.clone();
        mgr.set_backend_session_source_for_tests(Arc::new(move || {
            shared.lock().map(|g| g.clone()).unwrap_or(None)
        }));
        current
    }

    fn set_backend_instance(
        current: &Arc<std::sync::Mutex<Option<String>>>,
        instance: Option<&str>,
    ) {
        *current.lock().unwrap() = instance.map(|s| s.to_string());
    }

    /// Provedor simulado cuja CRIAÇÃO de sessão pode falhar sob
    /// demanda (Fase 08.6, item 6 — "falha de inicialização"): delega
    /// tudo ao `MockCaptureProvider`, exceto `create_session` quando o
    /// flag está ligado.
    struct ToggleFailProvider {
        inner: MockCaptureProvider,
        fail_create: AtomicBool,
    }

    impl ToggleFailProvider {
        fn new(config: MockCaptureConfig) -> Self {
            Self { inner: MockCaptureProvider::new(config), fail_create: AtomicBool::new(false) }
        }
    }

    impl CaptureProvider for ToggleFailProvider {
        fn capabilities(&self) -> CaptureCapabilities {
            self.inner.capabilities()
        }

        fn provider_name(&self) -> &'static str {
            "toggle-fail"
        }

        fn create_session(
            &self,
            request: &CaptureSessionRequest,
        ) -> CaptureResult<Box<dyn CaptureSessionHandle>> {
            if self.fail_create.load(Ordering::SeqCst) {
                return Err(CaptureError::initialization_failed(
                    "falha simulada na criação da sessão gráfica.",
                ));
            }
            self.inner.create_session(request)
        }
    }

    #[test]
    fn unknown_admission_grant_is_rejected() {
        // Item 6/12: concessão de tentativa DESCONHECIDA → REJEITADA.
        // Não existe criação implícita de tentativa: uma concessão com
        // Admission ID que `request_admission` nunca registrou não abre
        // tentativa nenhuma e nada é armazenado.
        let (_wm, mgr, id) = started_manager();
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some("adm-desconhecido".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Rejected);
        assert_eq!(mgr.pending_admission_id(), None);
        // Nenhuma concessão vazou para um início posterior: o início
        // sem admissão usa o orçamento vigente (desconhecido), não o
        // 1 GiB rejeitado — e a tentativa inexistente não pode ser usada.
        let err = mgr
            .start_with_admission("adm-desconhecido", &id, true)
            .expect_err("início com tentativa desconhecida");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidArgument);
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem admissão");
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn grant_after_cancel_is_rejected() {
        // Item 6/12: concessão APÓS cancelamento → REJEITADA, e o início
        // com a tentativa cancelada é rejeitado — uma tentativa cancelada
        // nunca pode ser consumida por chamada posterior.
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        mgr.cancel_admission(&admission.admission_id).expect("cancel");
        // Concessão atrasada para a tentativa cancelada → rejeitada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(2),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Rejected);
        assert_eq!(mgr.pending_admission_id(), None);
        // Início com a tentativa cancelada → rejeitado, sem sessão.
        let err = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect_err("início com tentativa cancelada");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidArgument);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
    }

    #[test]
    fn admission_id_cannot_be_reused() {
        // Item 6/12: reutilização de Admission ID → REJEITADA. A
        // tentativa é consumida no primeiro início (sucesso ou falha) e
        // nunca reutilizada — nem para um segundo início, nem para uma
        // nova concessão.
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(1024 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        mgr.start_with_admission(&admission.admission_id, &id, true)
            .expect("primeiro início");
        assert_eq!(mgr.pending_admission_id(), None);
        // Segundo início com o mesmo id → rejeitado (tentativa consumida).
        let err = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect_err("reutilização do Admission ID");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidArgument);
        // Nova concessão para o id consumido → rejeitada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(2),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Rejected);
        // A sessão criada continua válida (o consumo não a afeta).
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_with_admission_rejects_other_window() {
        // Item 6/12: janela diferente → início REJEITADO, sem consumir
        // a tentativa (que continua pendente e cancelável).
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
        mgr.report_backend_unavailable(false).expect("sincronização");
        let admission = mgr.request_admission(&ids[0], None, true).expect("admissão A");
        wm.select(&ids[1]).expect("select B");
        let err = mgr
            .start_with_admission(&admission.admission_id, &ids[1], true)
            .expect_err("início em outra janela");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidArgument);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        // A tentativa NÃO foi consumida pelo início rejeitado.
        assert_eq!(mgr.pending_admission_id().as_deref(), Some(admission.admission_id.as_str()));
        mgr.cancel_admission(&admission.admission_id).expect("cancel");
    }

    #[test]
    fn cancel_between_grant_and_start_prevents_session() {
        // Item 6/12: cancelamento DURANTE o início (no intervalo entre a
        // aplicação da concessão e a chamada de início) → a sessão NÃO é
        // confirmada. A tentativa é retirada sob o bloqueio interno e o
        // bloqueio é mantido por todo o início, então o cancelamento
        // anterior à chamada encontra a tentativa já ausente e o início
        // é rejeitado; um cancelamento posterior encontra a tentativa já
        // consumida.
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        // Concessão generosa (6 MiB de RAM → perfil reduzido) vinculada.
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        // Cancelamento no intervalo entre a concessão e o início.
        mgr.cancel_admission(&admission.admission_id).expect("cancel");
        let err = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect_err("início após cancelamento");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidArgument);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        assert!(mgr.reserved_cost().is_none());
        // A concessão cancelada NÃO vaza para um início posterior: o
        // início sem admissão usa o orçamento vigente (desconhecido) —
        // perfil cheio, não o reduzido de 6 MiB.
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem admissão");
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_without_admission_does_not_consume_pending_attempt() {
        // Item 6/12: `start_without_admission_for_tests` (sem Admission ID) NÃO consome a tentativa
        // pendente (não há consumo implícito) e nenhuma concessão
        // pré-sessão vaza para a sessão — a tentativa continua pendente
        // e cancelável.
        let (_wm, mgr, id) = started_manager();
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem admissão");
        // Perfil cheio: a concessão de 6 MiB da tentativa NÃO foi usada.
        assert_eq!(mgr.get_config().1.target_fps, 30);
        // A tentativa continua pendente — e cancelável.
        assert_eq!(mgr.pending_admission_id().as_deref(), Some(admission.admission_id.as_str()));
        mgr.cancel_admission(&admission.admission_id).expect("cancel");
        mgr.stop().expect("stop");
    }

    #[test]
    fn grant_from_disconnected_backend_is_discarded() {
        // Item 7/12: concessão de backend DESCONECTADO → DESCARTADA.
        // Com o Backend Bridge ligado mas sem instância vigente, nenhuma
        // concessão com identidade de backend pode ser validada — ela é
        // descartada, nunca tratada como "nova instância".
        let (_wm, mgr, id) = started_manager();
        let current = backend_source(&mgr);
        set_backend_instance(&current, None); // backend desconectado
        // Tentativa pendente + concessão do backend desconectado.
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        assert_eq!(mgr.pending_admission_id().as_deref(), Some(admission.admission_id.as_str()));
        // Concessão sem identidade de backend continua no caminho
        // legado (contrato simplificado, só para testes).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(2),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        mgr.start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        // Auditoria de encerramento da Fase 08 (seção 4.2): o descarte
        // da concessão na admissão (backend desconectado) já invalidou
        // a confirmação anterior da telemetria — a sessão nasce com a
        // política conservadora (10 FPS), não com o perfil cheio.
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert!(mgr.get_status().telemetry_unavailable);
        // Concessão de sessão do backend desconectado → descartada; o
        // orçamento anterior é mantido, mas a telemetria segue
        // invalidada — o perfil continua conservador (10 FPS), nunca o
        // perfil cheio com dados do backend perdido.
        let session = mgr.get_status().session.expect("sessão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024),
                vram_bytes: None,
                session_id: Some(session.session_id),
                session_generation: Some(session.generation),
                budget_revision: Some(3),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert!(mgr.get_status().telemetry_unavailable);
        mgr.stop().expect("stop");
    }

    #[test]
    fn stale_response_after_reconnect_is_discarded() {
        // Item 7/12: resposta ANTIGA após reconexão → DESCARTADA. A
        // troca de instância é confirmada pelo ciclo de conexão (a fonte
        // passa a reportar a nova instância vigente); uma concessão da
        // instância anterior é resposta atrasada, nunca "nova instância".
        // A concessão da instância vigente é validada e a ordenação por
        // revisão reinicia dentro dela.
        let (_wm, mgr, id) = started_manager();
        let current = backend_source(&mgr);
        set_backend_instance(&current, Some("backend-1"));
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Backend reinicia e reconecta: a instância vigente agora é outra.
        set_backend_instance(&current, Some("backend-2"));
        // Resposta atrasada da instância anterior → descartada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(2),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        // Concessão da instância vigente, revisão 1 → aplicada (a
        // ordenação reiniciou na troca de instância: revisão 1 não é
        // obsoleta só porque a instância anterior chegou a 2).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-2".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Revisão repetida dentro da mesma instância → descartada
        // (resposta atrasada dentro da instância vigente).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-2".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        // A tentativa é da instância vigente: o início transfere a reserva.
        // Auditoria de encerramento da Fase 08 (seção 4.2): o descarte
        // da resposta atrasada na admissão (instância substituída)
        // invalidou a confirmação anterior da telemetria — a sessão
        // nasce com a política conservadora (10 FPS) até receber dados
        // confiáveis da instância vigente; a concessão da instância nova
        // não revalida a telemetria sozinha.
        let info = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert!(mgr.get_status().telemetry_unavailable);
        // Concessão de sessão da instância anterior → descartada; o
        // perfil continua conservador (10 FPS) — a telemetria segue
        // invalidada desde a substituição da instância.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024),
                vram_bytes: None,
                session_id: Some(info.session_id.clone()),
                session_generation: Some(info.generation),
                budget_revision: Some(5),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Discarded);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        // Concessão de sessão da instância vigente, revisão maior → aplicada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(info.session_id.clone()),
                session_generation: Some(info.generation),
                budget_revision: Some(2),
                backend_session_id: Some("backend-2".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_inner_discards_grant_when_backend_disconnects_during_negotiation() {
        // Auditoria Fase 08.6 (item 7.1) + auditoria de encerramento da
        // Fase 08 (seção 4.2) — ÚLTIMA revalidação em `start_inner`: a
        // concessão foi armazenada enquanto o backend estava conectado
        // (instância "backend-1", 6 MiB — que reduziria a sessão para
        // 10 FPS se aplicada), mas o backend DESCONECTOU durante a
        // negociação. No momento do início não há instância vigente
        // contra a qual validar a concessão: ela é DESCARTADA — e a
        // desconexão invalida TAMBÉM a confirmação anterior da
        // telemetria, então o início segue com a POLÍTICA CONSERVADORA
        // (10 FPS, até 2 buffers), nunca com o perfil cheio (30 FPS)
        // sustentado por dados que o backend desconectado não pode mais
        // confirmar. A tentativa continua consumida (uma tentativa é UMA
        // tentativa).
        let (_wm, mgr, id) = started_manager();
        let current = backend_source(&mgr);
        set_backend_instance(&current, Some("backend-1"));
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Backend desconecta ENTRE o armazenamento da concessão e o início.
        set_backend_instance(&current, None);
        mgr.start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        assert_eq!(mgr.pending_admission_id(), None);
        // Concessão descartada E telemetria invalidada: perfil
        // conservador (10 FPS, 2 buffers) — e o descarte fica no
        // diagnóstico.
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert_eq!(mgr.get_config().1.max_buffers, 2);
        assert!(mgr.get_status().telemetry_unavailable);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("descartada no início")));
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_inner_discards_grant_when_backend_instance_changes_during_negotiation() {
        // Auditoria Fase 08.6 (item 7.1) + auditoria de encerramento da
        // Fase 08 (seção 4.2) — ÚLTIMA revalidação em `start_inner`: a
        // concessão foi armazenada pela instância "backend-1", mas o
        // backend reiniciou e a instância vigente agora é "backend-2".
        // A concessão da instância anterior é resposta atrasada:
        // DESCARTADA no início, sem transferência para a sessão — e a
        // substituição da instância concedente invalida TAMBÉM a
        // confirmação anterior da telemetria, então o início segue com
        // a POLÍTICA CONSERVADORA (10 FPS), não com o perfil cheio.
        let (_wm, mgr, id) = started_manager();
        let current = backend_source(&mgr);
        set_backend_instance(&current, Some("backend-1"));
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Backend reinicia ENTRE o armazenamento da concessão e o início.
        set_backend_instance(&current, Some("backend-2"));
        mgr.start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        assert_eq!(mgr.pending_admission_id(), None);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        assert!(mgr.get_status().telemetry_unavailable);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("descartada no início")));
        mgr.stop().expect("stop");
    }

    #[test]
    fn start_inner_keeps_grant_when_backend_instance_still_current() {
        // Auditoria Fase 08.6 (item 7.1) — controle positivo da
        // revalidação final: com a instância vigente INALTERADA desde
        // o armazenamento, a concessão é transferida normalmente para
        // a sessão (6 MiB → reduzida, 10 FPS).
        let (_wm, mgr, id) = started_manager();
        let current = backend_source(&mgr);
        set_backend_instance(&current, Some("backend-1"));
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(6 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        mgr.start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        assert_eq!(mgr.pending_admission_id(), None);
        assert_eq!(mgr.get_config().1.target_fps, 10);
        mgr.stop().expect("stop");
    }

    #[test]
    fn vram_below_maintained_surfaces_ends_session() {
        // Item 9/12: VRAM concedida ABAIXO das superfícies existentes →
        // LIBERAÇÃO CONTROLADA. A suspensão por orçamento insuficiente
        // mantém frame pool + staging para retomada imediata — mas só
        // enquanto o orçamento comportar essas superfícies. Quando a
        // VRAM concedida cai abaixo do custo delas, a sessão é ENCERRADA
        // (provedor parado → superfícies liberadas, reserva liberada) —
        // o orçamento nunca é considerado atendido só porque o
        // processamento parou.
        //
        // Simulação do PDF (item 9): nativa 1920×1080, frame pool (2
        // superfícies) + staging (1 quadro) = 3 × 1920×1080×4 =
        // 24.883.200 bytes (23,73 MiB) > orçamento concedido de 20 MiB.
        let pdf_cost = estimate_session_cost(1920, 1080, &CaptureConfig::default())
            .expect("custo da simulação do PDF");
        assert_eq!(pdf_cost.vram_bytes, 24_883_200);
        assert!(pdf_cost.vram_bytes > 20 * 1024 * 1024);
        // Sessão simulada 800×600: superfícies = 3 × 800×600×4 =
        // 5.760.000 bytes (5,49 MiB).
        let (_wm, mgr, id) = started_manager();
        mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        for _ in 0..3 {
            mgr.tick();
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(mgr.get_statistics().buffer_usage >= 1);
        let surfaces = mgr.reserved_cost().expect("reserva").vram_bytes;
        assert_eq!(surfaces, 3 * 800 * 600 * 4);
        // VRAM concedida de 1 MiB < 5,49 MiB das superfícies mantidas.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: None,
                vram_bytes: Some(1024 * 1024),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        // Sessão ENCERRADA (não apenas suspensa): sem sessão ativa,
        // sem reserva, memória liberada.
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        assert!(mgr.reserved_cost().is_none());
        assert_eq!(mgr.get_statistics().allocated_memory_bytes, 0);
        assert!(mgr
            .get_diagnostics()
            .recent_errors
            .iter()
            .any(|e| e.contains("superfícies")));
        // Uma nova sessão pode ser iniciada depois (o encerramento foi
        // controlado, não um erro do dispositivo) — com um novo orçamento
        // negociado: a concessão de 1 MiB continua sendo o orçamento
        // vigente e uma admissão contra ela seguiria rejeitada.
        mgr.set_granted_budget(ResourceBudget::unknown()).expect("budget");
        mgr.start_without_admission_for_tests(&id, None, true).expect("restart");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        mgr.stop().expect("stop");
    }

    #[test]
    fn failed_start_releases_reservation() {
        // Item 6/12: falha de inicialização → RESERVA LIBERADA. A
        // tentativa é consumida, e a concessão transferida dela não fica
        // retida como orçamento vigente: um início posterior negocia o
        // seu próprio orçamento.
        let wm = window_manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let id = selected_window_id(&wm);
        wm.select(&id).expect("select");
        let provider = Arc::new(ToggleFailProvider::new(MockCaptureConfig::default()));
        let mgr = Arc::new(CaptureManager::with_provider(wm.clone(), provider.clone()));
        mgr.report_backend_unavailable(false).expect("sincronização");
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        // Concessão de 6 MiB de RAM → perfil reduzido (10 FPS).
        mgr.set_granted_budget(ResourceBudget {
            ram_bytes: Some(6 * 1024 * 1024),
            vram_bytes: None,
            budget_revision: Some(1),
            backend_session_id: Some("backend-1".to_string()),
            admission_id: Some(admission.admission_id.clone()),
            ..Default::default()
        })
        .expect("budget");
        provider.fail_create.store(true, Ordering::SeqCst);
        let err = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect_err("início com falha na criação");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InitializationFailed);
        assert_eq!(mgr.get_status().state, CaptureState::Idle);
        assert!(mgr.get_status().session.is_none());
        assert_eq!(mgr.pending_admission_id(), None);
        assert!(mgr.reserved_cost().is_none());
        // A reserva foi liberada: o início seguinte (sem admissão, com
        // o provedor saudável) usa o orçamento vigente desconhecido —
        // perfil cheio, não o reduzido de 6 MiB.
        provider.fail_create.store(false, Ordering::SeqCst);
        mgr.start_without_admission_for_tests(&id, None, true).expect("start após falha");
        assert_eq!(mgr.get_config().1.target_fps, 30);
        mgr.stop().expect("stop");
    }

    #[test]
    fn backend_unavailable_uses_conservative_local_admission() {
        // Item 6/12: backend INDISPONÍVEL → ADMISSÃO LOCAL CONSERVADORA.
        // A falta de telemetria não bloqueia o início (modo degradado),
        // mas a admissão usa os limites conservadores (10 FPS, 416×416,
        // 2 buffers) — sem presumir recursos que o backend não confirmou.
        let (_wm, mgr, id) = unsynced_manager();
        mgr.report_backend_unavailable(true).expect("backend off");
        assert!(mgr.get_status().telemetry_unavailable);
        mgr.start_without_admission_for_tests(&id, None, true).expect("start sem telemetria");
        assert_eq!(mgr.get_status().state, CaptureState::Capturing);
        let (_requested, effective) = mgr.get_config();
        assert_eq!(effective.target_fps, 10);
        assert_eq!((effective.max_width, effective.max_height), (416, 416));
        assert_eq!(effective.max_buffers, 2);
        mgr.stop().expect("stop");
    }

    #[test]
    fn consumer_frame_identity_is_lightweight_and_gated() {
        // Item 8/12 (interface do Vision Manager): a identidade do
        // quadro é leve (sem clonar pixels) e carrega a autorização
        // vigente segundo o portão central.
        let (_wm, mgr, id) = started_manager();
        assert_eq!(mgr.consumer_frame_identity(), None);
        let info = mgr.start_without_admission_for_tests(&id, None, true).expect("start");
        mgr.tick();
        let identity = mgr.consumer_frame_identity().expect("identidade");
        assert_eq!(identity.capture_session_id, info.session_id);
        assert_eq!(identity.session_generation, info.generation);
        let (native, processed) = mgr.frame_generations().expect("gerações");
        assert_eq!(identity.processed_generation, processed);
        assert_eq!(identity.processed_generation, native);
        assert_eq!(identity.frame_sequence, 1);
        assert!(identity.authorized);
        // Pausa manual → a identidade continua identificando o quadro,
        // mas a autorização vigente é `false`.
        mgr.pause().expect("pause");
        let identity = mgr.consumer_frame_identity().expect("identidade");
        assert_eq!(identity.capture_session_id, info.session_id);
        assert!(!identity.authorized);
        mgr.stop().expect("stop");
        assert_eq!(mgr.consumer_frame_identity(), None);
    }

    #[test]
    fn strict_mode_requires_full_grant_identity() {
        // Item 7/12: identidade COMPLETA obrigatória no caminho de
        // produção (flag ligado em `main.rs`). Contratos simplificados
        // (sem `backend_session_id` ou sem vínculo) são REJEITADOS;
        // concessões com identidade completa aplicam normalmente. Nos
        // testes (flag desligado), os contratos simplificados seguem
        // valendo (ver os demais testes deste módulo).
        let (_wm, mgr, id) = started_manager();
        mgr.set_require_full_grant_identity(true);
        let admission = mgr.request_admission(&id, None, true).expect("admissão");
        // Sem backend_session_id → rejeitada (mesmo com admission_id).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Rejected);
        // Sem vínculo (nem sessão, nem tentativa) → rejeitada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                budget_revision: Some(1),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Rejected);
        // Identidade completa pré-sessão → aplicada (a revisão é
        // ordenada quando presente, mas não é exigida).
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                backend_session_id: Some("backend-1".to_string()),
                admission_id: Some(admission.admission_id.clone()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        let info = mgr
            .start_with_admission(&admission.admission_id, &id, true)
            .expect("start com admissão");
        // Identidade completa de sessão → aplicada.
        let outcome = mgr
            .set_granted_budget(ResourceBudget {
                ram_bytes: Some(1024 * 1024 * 1024),
                vram_bytes: None,
                session_id: Some(info.session_id.clone()),
                session_generation: Some(info.generation),
                budget_revision: Some(2),
                backend_session_id: Some("backend-1".to_string()),
                ..Default::default()
            })
            .expect("budget");
        assert_eq!(outcome.outcome, GrantOutcomeKind::Applied);
        mgr.stop().expect("stop");
    }
}
