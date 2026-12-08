import { create } from "zustand";
import { isTauriRuntime } from "@/shared/backendBridge";
import { useBackendStore } from "@/stores/useBackendStore";
import { useWindowStore } from "@/stores/useWindowStore";
import {
  captureService,
  CaptureContractError,
  subscribeCaptureEvents,
} from "@/services/captureService";
import { resourcesApi } from "@/services/resourcesApi";
import type { CaptureBudgetIdentity } from "@/shared/captureContracts";
import type { ConsumerModuleEntry, VisualCaptureState } from "@/types/resources";
import type {
  CaptureCapabilities,
  CaptureConfig,
  CaptureDiagnostics,
  CaptureEventPayload,
  CaptureSessionInfo,
  CaptureState,
  CaptureStatistics,
  CaptureStatus,
  CaptureTransition,
  PreviewFrame,
  PreviewFrameMetadata,
  ResourcePressure,
} from "@/types/capture";

const MAX_EVENT_HISTORY = 200;

function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err.trim()) return err;
  if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    if (typeof rec["message"] === "string" && rec["message"].trim()) {
      return typeof rec["code"] === "string"
        ? `[${rec["code"]}] ${rec["message"]}`
        : rec["message"];
    }
    if (typeof rec["error"] === "string" && rec["error"].trim()) return rec["error"];
  }
  return fallback;
}

function defaultConfig(): CaptureConfig {
  return {
    profile: "balanced",
    target_fps: 30,
    max_width: 640,
    max_height: 640,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  };
}

export interface CaptureStoreState {
  available: boolean;
  capabilities: CaptureCapabilities | null;
  status: CaptureStatus | null;
  session: CaptureSessionInfo | null;
  captureState: CaptureState;
  statistics: CaptureStatistics | null;
  diagnostics: CaptureDiagnostics | null;
  configRequested: CaptureConfig;
  configEffective: CaptureConfig;
  eventHistory: CaptureTransition[];
  /** Metadados da última prévia (sem bytes — os bytes nunca ficam no Zustand, item 21). */
  previewMeta: PreviewFrameMetadata | null;
  /** Dimensões da última prévia aceita (vêm do cabeçalho binário, não do metadata). */
  previewDimensions: { width: number; height: number; row_pitch: number } | null;
  previewSequence: number;
  /** Maior geração de configuração já aceita na sessão atual (item 14). */
  previewConfigGeneration: number;
  loading: boolean;
  actionBusy: boolean;
  error: string | null;
  revision: number;

  applyCaptureEvent: (payload: CaptureEventPayload) => void;
  refreshAll: () => Promise<void>;
  refreshDiagnostics: () => Promise<void>;
  startCapture: (
    windowId: string,
    config: CaptureConfig | null,
    authorized: boolean,
  ) => Promise<void>;
  stopCapture: () => Promise<void>;
  pauseCapture: () => Promise<void>;
  resumeCapture: () => Promise<void>;
  updateConfig: (config: CaptureConfig) => Promise<void>;
  applyResourceState: (state: ResourcePressure) => Promise<boolean>;
  /** Busca a prévia sob demanda e desenha fora do React (os bytes não entram no estado). */
  requestPreviewFrame: () => Promise<PreviewFrame | null>;
  /** Limpa a prévia local (metadados, dimensões e sequência) sem tocar na sessão. */
  clearPreview: () => void;
}

let subscriberCount = 0;
let activeUnsub: (() => void) | null = null;
let initGeneration = 0;
let loadInFlight = false;

/**
 * Fase 08.1 — prévia: uma única operação pendente por consumidor
 * (single-flight). Enquanto houver um `getPreviewFrame` em voo, novas
 * chamadas retornam a mesma promise em vez de disparar outra requisição.
 */
let previewInFlight: Promise<PreviewFrame | null> | null = null;
/**
 * Fase 08.1 — geração local da prévia. Incrementada em `startCapture`,
 * `pauseCapture` e `stopCapture` para invalidar requisições pendentes: um
 * quadro que voltar depois de pausar, encerrar ou trocar de sessão é
 * descartado, nunca apresentado.
 */
let previewGeneration = 0;

function invalidatePreviewRequests(): void {
  previewGeneration += 1;
}

const BYTES_PER_MIB = 1024 * 1024;
/** Tentativas de aplicação de orçamento além da primeira (Fase 08.4, item 7.2). */
const MAX_BUDGET_RETRIES = 3;
/** Backoff entre tentativas de aplicação de orçamento (ms) — mesma estratégia da sincronização de estados operacionais. */
const BUDGET_RETRY_DELAYS_MS = [250, 500, 1000] as const;

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function bytesToMbRounded(bytes: number): number {
  return Math.round((bytes / BYTES_PER_MIB) * 100) / 100;
}

/**
 * Fase 08.4 (item 7) — configuração degradada local (política conservadora):
 * perfil mínimo, 10 FPS, 320×320, 2 buffers. É a configuração usada quando
 * o backend está indisponível (sem concessão) ou quando a concessão não
 * cobre a configuração pedida. Nunca se inicia acima do orçamento em
 * silêncio: ou cabe na concessão (pedida ou degradada), ou o início é
 * recusado com status claro.
 */
export function degradedCaptureConfig(): CaptureConfig {
  return {
    profile: "minimal",
    target_fps: 10,
    max_width: 320,
    max_height: 320,
    max_buffers: 2,
    preserve_aspect_ratio: true,
  };
}

/**
 * Fase 08.4 (item 7) — dimensões NATIVAS da janela selecionada (as mesmas
 * que o Rust usa como origem: `window_bounds`, não `client_bounds`).
 * Devolve `null` quando a janela não é a selecionada ou não tem dimensões
 * válidas — sem elas não há estimativa do Rust, só o fallback TS.
 */
export function selectedNativeDimensions(windowId: string): {
  width: number;
  height: number;
} | null {
  const selected = useWindowStore.getState().selected;
  if (!selected || selected.window.window_id !== windowId) return null;
  const { width, height } = selected.window.window_bounds;
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null;
  }
  return { width: Math.floor(width), height: Math.floor(height) };
}

/** Identidade do motor que concedeu recursos (`backend_session_id`, item 7.2). */
function backendSessionId(): string | null {
  const backend = useBackendStore.getState();
  return backend.snapshot.instanceId ?? backend.telemetryChain.backendSessionId ?? null;
}

/**
 * Fase 08.4 (item 7.2) — concessão negociada, pronta para aplicar ao
 * Capture Manager. `budgetRevision` é `null` quando a entrada não carrega
 * revisão cunhada (revisão 0 = nunca concedido — não é uma revisão válida
 * para ordenar concessões, então é omitida da identidade).
 */
export interface BudgetGrant {
  ramBytes: number;
  vramBytes: number;
  budgetRevision: number | null;
  backendSessionId: string | null;
}

function toBudgetGrant(entry: ConsumerModuleEntry): BudgetGrant {
  const revision = entry.budget_revision;
  return {
    ramBytes: Math.round(entry.granted_ram_mb * BYTES_PER_MIB),
    vramBytes: Math.round(entry.granted_vram_mb * BYTES_PER_MIB),
    budgetRevision: typeof revision === "number" && revision > 0 ? revision : null,
    backendSessionId: backendSessionId(),
  };
}

function grantCovers(
  grant: BudgetGrant,
  estimate: { ramBytes: number; vramBytes: number },
): boolean {
  return grant.ramBytes >= estimate.ramBytes && grant.vramBytes >= estimate.vramBytes;
}

function formatMiB(bytes: number): string {
  return `${(bytes / BYTES_PER_MIB).toFixed(2)} MiB`;
}

/**
 * Fase 08.4 (item 7.2) — aplica uma concessão ao Capture Manager com
 * novas tentativas controladas (inicial + 3, backoff 250/500/1000 ms).
 * `isCurrent` é revalidado ANTES de cada tentativa: uma sessão encerrada
 * ou substituída no meio das tentativas cancela a aplicação — a concessão
 * de uma sessão anterior nunca é aplicada à sessão corrente. Devolve
 * `true` só após sucesso confirmado; `false` quando a concessão não pôde
 * ser aplicada (ou deixou de ser corrente).
 */
async function applyBudgetWithRetries(
  grant: BudgetGrant,
  identity: CaptureBudgetIdentity,
  isCurrent: () => boolean,
): Promise<boolean> {
  for (let attempt = 0; attempt <= MAX_BUDGET_RETRIES; attempt += 1) {
    if (!isCurrent()) return false;
    try {
      await captureService.setResourceBudget(grant.ramBytes, grant.vramBytes, identity);
      return true;
    } catch {
      if (attempt === MAX_BUDGET_RETRIES) return false;
      await sleep(BUDGET_RETRY_DELAYS_MS[attempt] ?? 1000);
    }
  }
  return false;
}

/**
 * Fase 08.4 (item 7.2) — aplica uma concessão com identidade e dedupe.
 * A chave inclui sessão, geração, revisão e valores: a mesma concessão
 * não é reaplicada, mas uma concessão idêntica de outra sessão (ou com
 * outra revisão) é aplicada — o orçamento antigo nunca é reutilizado em
 * silêncio numa sessão nova. A chave só é marcada APÓS o sucesso
 * confirmado (nunca antes, como o `lastReportedUnavailable` do hook).
 */
let lastAppliedResourceBudgetKey = "";
async function applyBudgetGrant(
  grant: BudgetGrant,
  sessionId: string | null,
  sessionGeneration: number | null,
  isCurrent: () => boolean,
): Promise<boolean> {
  const identity: CaptureBudgetIdentity = {
    ...(sessionId !== null ? { session_id: sessionId } : {}),
    ...(sessionGeneration !== null ? { session_generation: sessionGeneration } : {}),
    ...(grant.budgetRevision !== null ? { budget_revision: grant.budgetRevision } : {}),
    ...(grant.backendSessionId !== null ? { backend_session_id: grant.backendSessionId } : {}),
  };
  const key = `${sessionId ?? ""}:${sessionGeneration ?? ""}:${grant.budgetRevision ?? ""}:${grant.ramBytes}:${grant.vramBytes}`;
  if (key === lastAppliedResourceBudgetKey) return true;
  const ok = await applyBudgetWithRetries(grant, identity, isCurrent);
  if (ok) lastAppliedResourceBudgetKey = key;
  return ok;
}

/**
 * Fase 08.3 (item 10) — estimativa fundamentada da VRAM consumida pela
 * captura, em MiB, a partir das superfícies que o Capture Manager aloca:
 * frame pool (`max_buffers` superfícies) + 1 textura de staging + 1
 * superfície da prévia, cada uma com `max_width × max_height × 4` bytes
 * (BGRA8). É uma ESTIMATIVA — o frontend não mede VRAM — e deve ser
 * tratada como tal no backend (`vram_estimated`); nunca 0, que seria
 * lido como ausência de consumo gráfico.
 *
 * Fase 08.4 (item 7.1) — esta função NÃO é usada no caminho de
 * negociação: a estimativa principal é a do Rust
 * (`capture_estimate_session_cost`, que conhece as dimensões nativas).
 * Ela permanece apenas como base do fallback
 * (`estimateCaptureCostFallback`), claramente marcada como estimativa.
 */
function estimateCaptureVramBytes(config: CaptureConfig): number {
  const surfaces = Math.max(1, config.max_buffers) + 2;
  const bytesPerSurface = Math.max(0, config.max_width) * Math.max(0, config.max_height) * 4;
  return bytesPerSurface * surfaces;
}

export function estimateCaptureVramMb(config: CaptureConfig): number {
  return Math.round((estimateCaptureVramBytes(config) / BYTES_PER_MIB) * 100) / 100;
}

/**
 * Fase 08.4 (item 7.1) — estimativa de custo em bytes (RAM/VRAM) usada
 * SÓ como fallback, quando a estimativa do Rust não está disponível
 * (IPC ausente ou sem dimensões nativas). Espelha a matemática do Rust
 * (`estimate_session_cost`) como teto conservador e é claramente marcada
 * como ESTIMATIVA:
 * - VRAM: superfícies do pool + staging + prévia na resolução NATIVA
 *   (nunca na processada — 1920×1080 nativa vs 640×360 processada é
 *   39,55 MiB contra 4,39 MiB no exemplo do PDF);
 * - RAM: buffers processados no teto dos limites + prévia 640×360.
 * Quando as dimensões nativas são desconhecidas, usa a resolução
 * processada como proxy (subestima — por isso o Rust é a estimativa
 * principal sempre que disponível).
 */
export function estimateCaptureCostFallback(
  config: CaptureConfig,
  native: { width: number; height: number } | null,
): { ramBytes: number; vramBytes: number } {
  const nativeWidth = native?.width ?? config.max_width;
  const nativeHeight = native?.height ?? config.max_height;
  const vramBytes = estimateCaptureVramBytes({
    ...config,
    max_width: nativeWidth,
    max_height: nativeHeight,
  });
  const processedBytes = Math.max(0, config.max_width) * Math.max(0, config.max_height) * 4;
  const ramBytes = Math.max(1, config.max_buffers) * processedBytes + 640 * 360 * 4;
  return { ramBytes, vramBytes };
}

/**
 * Fase 08.4 (item 7) — estimativa de custo da sessão: PRINCIPAL é a do
 * Rust (`capture_estimate_session_cost`, com as dimensões nativas); se o
 * IPC falhar (build antigo sem o comando, web) ou não houver dimensões
 * nativas, usa o fallback TS (`estimateCaptureCostFallback`, marcado
 * como estimativa). `fromRust` diz qual foi usada.
 */
async function estimateCaptureCost(
  config: CaptureConfig,
  native: { width: number; height: number } | null,
): Promise<{ ramBytes: number; vramBytes: number; fromRust: boolean }> {
  if (native !== null) {
    try {
      const estimate = await captureService.estimateSessionCost(
        native.width,
        native.height,
        config.max_width,
        config.max_height,
        config.max_buffers,
      );
      return { ramBytes: estimate.ram_bytes, vramBytes: estimate.vram_bytes, fromRust: true };
    } catch {
      // Sem estimativa do Rust: fallback TS (estimativa, não medição).
    }
  }
  return { ...estimateCaptureCostFallback(config, native), fromRust: false };
}

export interface NegotiationResult {
  /** Configuração admitida (pedida ou degradada). `null` quando recusado. */
  config: CaptureConfig | null;
  /** Concessão a aplicar (pré-sessão, sem identidade de sessão). */
  grant: BudgetGrant | null;
  /** Motivo claro da recusa (só quando `config` é `null`). */
  refusedReason: string | null;
  /** Um informe INITIALIZING chegou ao registro (há reserva a liberar se o início falhar). */
  reserved: boolean;
}

/**
 * Fase 08.4 (item 7) — negociação de recursos ANTES da captura, na ordem
 * do PDF: estimar custo (Rust) → informar INITIALIZING ao Resource
 * Registry com a estimativa → aguardar a concessão (entrada do
 * consumidor). A concessão negociada vale como condição de admissão:
 * - cobre a estimativa pedida → admite a configuração pedida;
 * - não cobre a pedida, mas cobre a degradada → admite a degradada;
 * - não cobre nem a degradada → recusa o início com status claro;
 * - backend indisponível (POST falha) → política local conservadora
 *   (configuração degradada) e prossegue SEM concessão.
 * Nunca se inicia acima do orçamento em silêncio. A aplicação da
 * concessão ao Rust (`capture_set_resource_budget`) é feita por quem
 * chama, DEPOIS da negociação e ANTES de `capture_start`.
 */
async function negotiateCaptureStart(
  requested: CaptureConfig,
  native: { width: number; height: number } | null,
): Promise<NegotiationResult> {
  const estimate = await estimateCaptureCost(requested, native);
  let entry: ConsumerModuleEntry | null = null;
  try {
    entry = await resourcesApi.reportVisualCaptureState({
      state: "INITIALIZING",
      ram_mb: bytesToMbRounded(estimate.ramBytes),
      vram_mb: bytesToMbRounded(estimate.vramBytes),
      session_id: null,
      vram_estimated: true,
      session_generation: null,
    });
  } catch {
    entry = null;
  }
  if (entry === null) {
    // Backend indisponível: política local conservadora, sem concessão.
    return { config: degradedCaptureConfig(), grant: null, refusedReason: null, reserved: false };
  }
  const grant = toBudgetGrant(entry);
  if (grantCovers(grant, estimate)) {
    return { config: requested, grant, refusedReason: null, reserved: true };
  }
  // Concessão insuficiente para a pedida: tenta a configuração degradada.
  const degraded = degradedCaptureConfig();
  const degradedEstimate = await estimateCaptureCost(degraded, native);
  let degradedEntry: ConsumerModuleEntry | null = null;
  try {
    degradedEntry = await resourcesApi.reportVisualCaptureState({
      state: "INITIALIZING",
      ram_mb: bytesToMbRounded(degradedEstimate.ramBytes),
      vram_mb: bytesToMbRounded(degradedEstimate.vramBytes),
      session_id: null,
      vram_estimated: true,
      session_generation: null,
    });
  } catch {
    degradedEntry = null;
  }
  if (degradedEntry === null) {
    // O backend caiu no meio da negociação: política local conservadora.
    // A primeira reserva (INITIALIZING) continua valendo — há reserva.
    return { config: degraded, grant: null, refusedReason: null, reserved: true };
  }
  const degradedGrant = toBudgetGrant(degradedEntry);
  if (grantCovers(degradedGrant, degradedEstimate)) {
    return { config: degraded, grant: degradedGrant, refusedReason: null, reserved: true };
  }
  return {
    config: null,
    grant: null,
    reserved: true,
    refusedReason:
      `Orçamento insuficiente para iniciar a captura: estimado ${formatMiB(estimate.ramBytes)} de RAM e ${formatMiB(estimate.vramBytes)} de VRAM, ` +
      `concedido ${formatMiB(grant.ramBytes)} de RAM e ${formatMiB(grant.vramBytes)} de VRAM ` +
      `(nem a configuração degradada — ${formatMiB(degradedEstimate.ramBytes)} de RAM e ${formatMiB(degradedEstimate.vramBytes)} de VRAM — cabe no orçamento).`,
  };
}

/**
 * Fase 08.1 (item 11) — informa ao Resource Registry o estado real da
 * sessão de captura visual (`POST /consumers/visual_capture/state`).
 * Fire-and-forget: falha (backend fora do ar, web) nunca quebra a
 * captura. Só envia quando o quarteto (estado, sessão, geração, valores)
 * muda, para não inundar o backend a cada evento de estatísticas — e
 * para que uma transição repetida/atrasada da mesma sessão não reescreva
 * o registro. Os valores entram na chave porque a reserva acompanha a
 * configuração e as dimensões nativas (Fase 08.4, item 7.2): uma
 * reconfiguração ou redimensionamento com outro custo re-reporta.
 *
 * Fase 08.3 (item 10): a VRAM enviada NUNCA é 0 como "sem consumo" — o
 * frontend não mede VRAM, então envia a estimativa fundamentada
 * (superfícies × resolução nativa, via `estimateCaptureCostFallback`) e
 * marca a estimativa com `vram_estimated: true` no corpo (o contrato
 * Python já aceita o campo e o `resourcesApi` o repassa). A geração da
 * sessão vai em `session_generation`, para o backend descartar transições
 * atrasadas de uma sessão anterior.
 *
 * A resposta do endpoint É a entrada do consumidor `visual_capture` no
 * registro — com a concessão do engine (`granted_ram_mb`,
 * `granted_vram_mb`, `budget_revision`). Quando ela representa uma
 * concessão real da sessão corrente, o orçamento concedido é aplicado ao
 * Capture Manager via `capture_set_resource_budget` (item 10).
 */
let lastReportedVisualCaptureKey = "";
function reportVisualCaptureState(
  state: VisualCaptureState,
  sessionId: string | null,
  sessionGeneration: number | null,
  ramMb: number,
  vramMb: number,
): void {
  const key = `${state}:${sessionId ?? ""}:${sessionGeneration ?? ""}:${ramMb}:${vramMb}`;
  if (key === lastReportedVisualCaptureKey) return;
  lastReportedVisualCaptureKey = key;
  void resourcesApi
    .reportVisualCaptureState({
      state,
      ram_mb: ramMb,
      vram_mb: vramMb,
      session_id: sessionId,
      vram_estimated: true,
      session_generation: sessionGeneration,
    })
    .then((entry) => {
      applyGrantedBudget(entry, sessionId, sessionGeneration);
    })
    .catch(() => {});
}

/**
 * Fase 08.3 (item 10) — aplica ao Capture Manager o orçamento concedido
 * pelo Resource Management Engine ao `visual_capture`, lido da entrada
 * do consumidor devolvida pelo registro. Só há concessão observável
 * quando o registro a concedeu de fato (ACTIVE, SUSPENDED ou
 * INITIALIZING com a concessão negociada — Fase 08.4, item 7.2: a
 * concessão vale como admissão desde INITIALIZING);
 * INACTIVE/ENDED não concedem nada e nunca geram chamada.
 *
 * Fase 08.4 (item 7.2) — dentro do `.then` da resposta, o estado atual
 * da store é REVALIDADO antes de aplicar: a sessão tem que existir e ser
 * a mesma (id + geração) da solicitação original — uma resposta de sessão
 * anterior é descartada, mesmo que a geração da entrada confira com a da
 * solicitação. A identidade completa (sessão, geração, revisão do
 * orçamento, sessão do backend) é enviada ao Rust; a aplicação tem novas
 * tentativas controladas e só marca o orçamento como aplicado após
 * sucesso confirmado.
 */
function applyGrantedBudget(
  entry: ConsumerModuleEntry,
  sessionId: string | null,
  sessionGeneration: number | null,
): void {
  if (entry.state !== "ACTIVE" && entry.state !== "SUSPENDED" && entry.state !== "INITIALIZING") {
    return;
  }
  if (sessionGeneration === null) return;
  if (entry.session_generation !== sessionGeneration) return;
  // Revalidação no momento de aplicar (item 7.2): a sessão ativa AGORA
  // tem que ser a da solicitação — uma resposta que chega depois de a
  // sessão ter sido encerrada ou substituída é descartada.
  const current = useCaptureStore.getState();
  if (
    current.session === null ||
    (sessionId !== null && current.session.session_id !== sessionId) ||
    current.session.generation !== sessionGeneration
  ) {
    return;
  }
  const grant = toBudgetGrant(entry);
  // INITIALIZING sem concessão observável (0/0): a negociação é a
  // autoridade da admissão — nada a aplicar por aqui. ACTIVE/SUSPENDED
  // com 0/0 é orçamento esgotado no meio da sessão: aplica o limite
  // real (o Rust reduz ou suspende).
  if (entry.state === "INITIALIZING" && grant.ramBytes === 0 && grant.vramBytes === 0) return;
  const expectedSessionId = current.session.session_id;
  const expectedGeneration = current.session.generation;
  void applyBudgetGrant(grant, expectedSessionId, expectedGeneration, () => {
    const now = useCaptureStore.getState();
    return (
      now.session !== null &&
      now.session.session_id === expectedSessionId &&
      now.session.generation === expectedGeneration
    );
  }).catch(() => {});
}

/**
 * Fase 08.4 (item 7.2) — re-informa o estado corrente da sessão ao
 * registro com o custo estimado da configuração efetiva, para a reserva
 * acompanhar a configuração e as dimensões nativas (reconfiguração ou
 * redimensionamento). Fire-and-forget: a estimativa usa o Rust quando
 * disponível, com fallback TS; falha nunca quebra a captura.
 */
async function reportCurrentCaptureState(): Promise<void> {
  const state = useCaptureStore.getState();
  if (state.session === null) return;
  const native = selectedNativeDimensions(state.session.window_id);
  const estimate = await estimateCaptureCost(state.configEffective, native);
  const current = useCaptureStore.getState();
  if (current.session === null || current.session.session_id !== state.session.session_id) return;
  reportVisualCaptureState(
    toVisualCaptureState(current.captureState),
    current.session.session_id,
    current.session.generation,
    current.statistics ? current.statistics.allocated_memory_bytes / BYTES_PER_MIB : 0,
    bytesToMbRounded(estimate.vramBytes),
  );
}

/**
 * Fase 08.4 (item 7) — libera a reserva negociada no registro (estado
 * ENDED) quando o início é recusado ou falha depois da negociação.
 * Fire-and-forget: nunca quebra o fluxo de erro do início.
 */
function releaseVisualCaptureReservation(): void {
  void resourcesApi
    .reportVisualCaptureState({
      state: "ENDED",
      ram_mb: 0,
      vram_mb: 0,
      session_id: null,
      vram_estimated: true,
      session_generation: null,
    })
    .catch(() => {});
}

/** Mapeia o estado da sessão de captura para o estado do registro. */
function toVisualCaptureState(state: CaptureState): VisualCaptureState {
  switch (state) {
    case "CAPTURING":
      return "ACTIVE";
    case "PAUSED":
    case "SUSPENDED":
      return "SUSPENDED";
    case "RECONFIGURING":
    case "VALIDATING":
    case "INITIALIZING":
      return "INITIALIZING";
    case "IDLE":
    case "STOPPING":
    case "STOPPED":
    case "ERROR":
      return "ENDED";
    default: {
      // Exaustivo sobre CaptureState; se um estado novo surgir, o
      // compilador avisa aqui em vez de o registro ficar desatualizado.
      const _exhaustive: never = state;
      return "ENDED";
    }
  }
}

export const useCaptureStore = create<CaptureStoreState>((set, get) => ({
  available: false,
  capabilities: null,
  status: null,
  session: null,
  captureState: "IDLE",
  statistics: null,
  diagnostics: null,
  configRequested: defaultConfig(),
  configEffective: defaultConfig(),
  eventHistory: [],
  previewMeta: null,
  previewDimensions: null,
  previewSequence: 0,
  previewConfigGeneration: 0,
  loading: false,
  actionBusy: false,
  error: null,
  revision: 0,

  applyCaptureEvent: (payload) => {
    const state = get();
    // Resposta/evento antigo: descartado. A revisão só avança; um evento
    // com revisão menor que a atual nunca sobrescreve dados mais recentes.
    if (payload.revision < state.revision) return;
    // Evento de outra sessão (item 21): a sessão anterior nunca afeta a
    // atual — nem um `session-ended` tardio da sessão anterior pode
    // limpar a sessão nova.
    if (
      payload.session_id !== null &&
      state.session !== null &&
      payload.session_id !== state.session.session_id
    ) {
      return;
    }
    set((prev) => {
      const next: Partial<CaptureStoreState> = {
        revision: Math.max(prev.revision, payload.revision),
      };
      switch (payload.event) {
        case "state-changed": {
          if (payload.state) {
            next.captureState = payload.state;
            if (prev.session) {
              next.session = { ...prev.session, state: payload.state };
            }
            const transition: CaptureTransition = {
              from: prev.captureState,
              to: payload.state,
              reason: payload.reason ?? "Evento nativo do Capture Manager.",
              at: payload.at,
              session_id: payload.session_id,
              revision: payload.revision,
            };
            next.eventHistory = [...prev.eventHistory, transition].slice(-MAX_EVENT_HISTORY);
          }
          break;
        }
        case "statistics-updated": {
          if (payload.statistics) {
            next.statistics = payload.statistics;
          }
          break;
        }
        case "configuration-changed": {
          if (payload.config) {
            next.configEffective = payload.config;
          }
          break;
        }
        case "source-lost": {
          next.captureState = "STOPPED";
          next.session = null;
          next.previewMeta = null;
          next.previewDimensions = null;
          next.previewSequence = 0;
          next.previewConfigGeneration = 0;
          const transition: CaptureTransition = {
            from: prev.captureState,
            to: "STOPPED",
            reason: payload.reason ?? "Origem perdida.",
            at: payload.at,
            session_id: payload.session_id,
            revision: payload.revision,
          };
          next.eventHistory = [...prev.eventHistory, transition].slice(-MAX_EVENT_HISTORY);
          break;
        }
        case "error": {
          next.error = payload.reason ?? "Falha controlada da captura.";
          break;
        }
        case "session-ended": {
          next.captureState = "IDLE";
          next.session = null;
          next.previewMeta = null;
          next.previewDimensions = null;
          next.previewSequence = 0;
          next.previewConfigGeneration = 0;
          next.statistics = null;
          break;
        }
      }
      return next;
    });
    // O registro Python acompanha o estado real da sessão (item 11).
    const targetState =
      payload.event === "state-changed" && payload.state
        ? payload.state
        : payload.event === "source-lost"
          ? "STOPPED"
          : payload.event === "session-ended"
            ? "IDLE"
            : null;
    if (targetState !== null) {
      const stats = get().statistics;
      const current = get();
      // Fase 08.4 (item 7.1): VRAM estimada a partir da configuração
      // efetiva e das dimensões NATIVAS da janela (nunca só da resolução
      // processada) — nunca 0 como "sem consumo gráfico".
      const native = current.session ? selectedNativeDimensions(current.session.window_id) : null;
      reportVisualCaptureState(
        toVisualCaptureState(targetState),
        payload.session_id ?? current.session?.session_id ?? null,
        current.session?.generation ?? null,
        stats ? stats.allocated_memory_bytes / BYTES_PER_MIB : 0,
        bytesToMbRounded(estimateCaptureCostFallback(current.configEffective, native).vramBytes),
      );
    }
    // Fase 08.4 (item 7.2): a reserva acompanha a configuração e as
    // dimensões nativas — uma reconfiguração (ex.: redimensionamento
    // nativo) re-informa o estado com o novo custo estimado, para o
    // engine re-conceder. Fire-and-forget.
    if (payload.event === "configuration-changed" && payload.config) {
      void reportCurrentCaptureState();
    }
  },

  refreshAll: async () => {
    if (loadInFlight) return;
    loadInFlight = true;
    const capturedGen = initGeneration;
    set({ loading: true, error: null });
    try {
      const [capabilities, status, statistics, config] = await Promise.all([
        captureService.getCapabilities(),
        captureService.getStatus(),
        captureService.getStatistics(),
        captureService.getConfig(),
      ]);
      if (capturedGen !== initGeneration) return;
      set((prev) => {
        if (status.revision < prev.revision) return { loading: false };
        return {
          available: capabilities.supported,
          capabilities,
          status,
          session: status.session,
          captureState: status.state,
          statistics,
          configRequested: config.requested,
          configEffective: config.effective,
          revision: Math.max(prev.revision, status.revision),
          loading: false,
        };
      });
    } catch (err) {
      if (capturedGen !== initGeneration) return;
      set({ loading: false, error: extractErrorMessage(err, "Erro ao carregar captura.") });
    } finally {
      loadInFlight = false;
    }
  },

  refreshDiagnostics: async () => {
    try {
      const diagnostics = await captureService.getDiagnostics();
      set((prev) => {
        if (diagnostics.status.revision < prev.revision) return {};
        return {
          diagnostics,
          status: diagnostics.status,
          session: diagnostics.status.session,
          captureState: diagnostics.status.state,
          statistics: diagnostics.statistics,
          eventHistory: diagnostics.event_history.slice(-MAX_EVENT_HISTORY),
          revision: Math.max(prev.revision, diagnostics.status.revision),
        };
      });
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao carregar diagnósticos de captura.") });
    }
  },

  startCapture: async (windowId, config, authorized) => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    // Nova sessão: invalida prévia pendente da sessão anterior e reinicia
    // o rastreamento local de sequência (o primeiro quadro da sessão nova
    // começa em sequence 1 no Rust).
    invalidatePreviewRequests();
    // Validação local ANTES de qualquer negociação: um início não
    // autorizado (ou sem janela) não reserva orçamento no registro.
    try {
      if (typeof windowId !== "string" || windowId.trim() === "") {
        throw new CaptureContractError(
          "capture_start",
          "identificador da janela não pode estar vazio",
        );
      }
      if (!authorized) {
        throw new CaptureContractError(
          "capture_start",
          "a captura exige autorização explícita do usuário",
        );
      }
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao iniciar captura.") });
      throw err;
    }
    const requested = config ?? defaultConfig();
    const native = selectedNativeDimensions(windowId);
    // Já há sessão rastreada: sem negociação (o Rust rejeita o início
    // duplicado como antes) — negociar aqui reservaria orçamento para
    // uma sessão que nunca será criada e marcaria a reserva da sessão
    // ativa como obsoleta.
    const alreadyTracked = get().session !== null;
    // A reserva negociada (se houver) é liberada se o início for recusado
    // ou falhar depois da negociação.
    let reservationMade = false;
    try {
      let admittedConfig = requested;
      if (!alreadyTracked) {
        // Fase 08.4 (item 7) — negociação ANTES da captura: (1) dimensões
        // nativas da janela selecionada; (2) estimativa do Rust; (3)
        // INITIALIZING no Resource Registry com a estimativa; (4) concessão
        // aplicada ao Rust com identidade; (5) SÓ ENTÃO o IPC de início.
        const negotiation = await negotiateCaptureStart(requested, native);
        reservationMade = negotiation.reserved;
        if (negotiation.config === null) {
          const reason =
            negotiation.refusedReason ?? "Orçamento insuficiente para iniciar a captura.";
          set({ actionBusy: false, error: reason });
          throw new Error(reason);
        }
        admittedConfig = negotiation.config;
        if (negotiation.grant !== null) {
          const applied = await applyBudgetGrant(negotiation.grant, null, null, () => true);
          if (!applied) {
            // Concessão conhecida mas não confirmada no Rust: sem admissão
            // segura — recusa o início e libera a reserva.
            const reason =
              "Não foi possível aplicar o orçamento concedido ao Capture Manager; início recusado.";
            set({ actionBusy: false, error: reason });
            throw new Error(reason);
          }
        }
      }
      const session = await captureService.startCapture(windowId, admittedConfig, authorized);
      set({
        session,
        captureState: session.state,
        configRequested: admittedConfig,
        previewMeta: null,
        previewDimensions: null,
        previewSequence: 0,
        previewConfigGeneration: 0,
        actionBusy: false,
      });
      // A sessão começou a inicializar: o registro sai de INACTIVE e a
      // reserva negociada é vinculada à sessão real (id + geração). A
      // VRAM estimada usa as dimensões nativas (item 7.1).
      const postNative = selectedNativeDimensions(windowId);
      reportVisualCaptureState(
        "INITIALIZING",
        session.session_id,
        session.generation,
        0,
        bytesToMbRounded(estimateCaptureCostFallback(admittedConfig, postNative).vramBytes),
      );
      // A revisão vem do backend: `refreshDiagnostics` aplica o
      // `revision` nativo do status (nunca `prev.revision + 1` artificial).
      await get().refreshDiagnostics();
    } catch (err) {
      if (reservationMade) releaseVisualCaptureReservation();
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao iniciar captura.") });
      throw err;
    }
  },

  stopCapture: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    invalidatePreviewRequests();
    const stopping = get().session;
    try {
      await captureService.stopCapture();
      set({
        session: null,
        captureState: "IDLE",
        statistics: null,
        previewMeta: null,
        previewDimensions: null,
        previewSequence: 0,
        previewConfigGeneration: 0,
        actionBusy: false,
      });
      // Encerrou: libera a reserva no registro (ENDED). Se o evento
      // `session-ended` já reportou, a chave dedupada evita o POST duplo.
      if (stopping !== null) {
        reportVisualCaptureState("ENDED", stopping.session_id, stopping.generation, 0, 0);
      }
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao encerrar captura.") });
      throw err;
    }
  },

  pauseCapture: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    invalidatePreviewRequests();
    try {
      const session = await captureService.pauseCapture();
      set({
        session,
        captureState: session.state,
        previewMeta: null,
        previewDimensions: null,
        previewSequence: 0,
        previewConfigGeneration: 0,
        actionBusy: false,
      });
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao pausar captura.") });
      throw err;
    }
  },

  resumeCapture: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    try {
      const session = await captureService.resumeCapture();
      set({ session, captureState: session.state, actionBusy: false });
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao retomar captura.") });
      throw err;
    }
  },

  updateConfig: async (config) => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    try {
      const effective = await captureService.updateConfig(config);
      set({ configRequested: config, configEffective: effective, actionBusy: false });
      // Fase 08.4 (item 7.2): a reserva acompanha a configuração — o novo
      // custo estimado é informado ao registro para o engine re-conceder.
      // Fire-and-forget: falha nunca quebra a atualização.
      void reportCurrentCaptureState();
    } catch (err) {
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao atualizar configuração."),
      });
      throw err;
    }
  },

  applyResourceState: async (state) => {
    // Navegador: sem operações nativas — nenhuma chamada IPC é feita.
    // Fase 08.3 (item 6): devolve se a aplicação foi confirmada — o hook
    // de sincronização só marca o estado como aplicado após sucesso e
    // agenda novas tentativas controladas em caso de falha.
    if (!isTauriRuntime()) return false;
    try {
      const status = await captureService.applyResourceState(state);
      set((prev) => {
        if (status.revision < prev.revision) return {};
        return {
          status,
          session: status.session,
          captureState: status.state,
          configEffective: status.config_effective,
          revision: Math.max(prev.revision, status.revision),
        };
      });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao aplicar estado de recursos à captura.") });
      return false;
    }
  },

  requestPreviewFrame: () => {
    // Single-flight: uma única operação pendente por consumidor. Se já
    // houver uma requisição em voo, retorna a mesma promise em vez de
    // disparar outra (a prévia é buscada a cada 100 ms pela página).
    if (previewInFlight) return previewInFlight;
    const capturedGeneration = previewGeneration;
    const promise = (async (): Promise<PreviewFrame | null> => {
      try {
        const frame = await captureService.getPreviewFrame();
        // Invalidada por pausa, encerramento ou nova sessão no meio da
        // requisição: o quadro pertence ao passado, descarta.
        if (capturedGeneration !== previewGeneration) return null;
        if (!frame) return null;
        const state = get();
        const session = state.session;
        // Sem sessão ativa (encerrada enquanto o quadro voltava): descarta.
        if (!session) return null;
        // Quadro de outra sessão: nunca afeta a atual. A geração da
        // sessão é o que identifica a sessão; a geração de configuração
        // é outra coisa (ver abaixo) — comparar a geração de
        // configuração com `session.generation` descartaria quadros
        // válidos, pois as duas contagens são independentes.
        if (frame.metadata.session_id !== session.session_id) return null;
        if (frame.metadata.session_generation !== session.generation) return null;
        // Quadro de configuração anterior (ex.: redimensionamento já
        // reconfigurou e um quadro antigo chegou atrasado): a geração de
        // configuração só avança dentro da sessão, então uma geração
        // menor que a maior já aceita é quadro velho — descarta. Uma
        // geração maior é a configuração atual — aceita.
        if (frame.metadata.config_generation < state.previewConfigGeneration) return null;
        // Fora de ordem (sequência igual ou anterior à última apresentada):
        // descarta, nunca apresenta.
        if (frame.metadata.sequence <= state.previewSequence) return null;
        // Só os METADADOS entram no estado (item 21): os bytes vão
        // direto para o canvas, fora do React.
        set({
          previewMeta: frame.metadata,
          previewDimensions: {
            width: frame.width,
            height: frame.height,
            row_pitch: frame.row_pitch,
          },
          previewSequence: frame.metadata.sequence,
          previewConfigGeneration: frame.metadata.config_generation,
        });
        return frame;
      } catch (err) {
        set({ error: extractErrorMessage(err, "Erro ao buscar prévia.") });
        return null;
      } finally {
        // Nenhuma outra requisição pode ter assumido o lugar desta enquanto
        // ela estava em voo (novas chamadas retornam a mesma promise).
        previewInFlight = null;
      }
    })();
    previewInFlight = promise;
    return promise;
  },

  clearPreview: () => {
    set({
      previewMeta: null,
      previewDimensions: null,
      previewSequence: 0,
      previewConfigGeneration: 0,
    });
  },
}));

/**
 * Assinatura única dos eventos do Capture Manager.
 *
 * Mesma disciplina do Window Manager: uma única infraestrutura de
 * assinatura, contagem de assinantes, carga inicial única e remoção
 * correta dos listeners quando o último assinante sai. Nenhum polling: as
 * atualizações chegam pelos eventos `capture://*`; a prévia é buscada sob
 * demanda pela página, nunca por evento.
 */
export function acquireCaptureSubscription(): () => void {
  subscriberCount += 1;
  if (subscriberCount === 1) {
    initGeneration += 1;
    const currentGen = initGeneration;
    void (async () => {
      if (!isTauriRuntime()) {
        // Navegador: sem operações nativas. A página mostra o aviso
        // correspondente; nenhuma assinatura é criada.
        useCaptureStore.setState({ available: false, loading: false });
        return;
      }
      try {
        const unsub = await subscribeCaptureEvents((payload) => {
          if (currentGen !== initGeneration || subscriberCount <= 0) return;
          useCaptureStore.getState().applyCaptureEvent(payload);
        });
        if (currentGen !== initGeneration || subscriberCount <= 0) {
          unsub();
          return;
        }
        activeUnsub = unsub;
        await useCaptureStore.getState().refreshAll();
      } catch (err) {
        if (currentGen !== initGeneration || subscriberCount <= 0) return;
        useCaptureStore.setState({
          available: false,
          loading: false,
          error: extractErrorMessage(err, "Erro ao assinar eventos de captura."),
        });
      }
    })();
  }
  return () => {
    subscriberCount = Math.max(0, subscriberCount - 1);
    if (subscriberCount === 0) {
      initGeneration += 1;
      if (activeUnsub !== null) {
        activeUnsub();
        activeUnsub = null;
      }
    }
  };
}
