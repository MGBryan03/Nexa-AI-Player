import { create } from "zustand";
import { isTauriRuntime } from "@/shared/backendBridge";
import { useBackendStore } from "@/stores/useBackendStore";
import { captureService, subscribeCaptureEvents } from "@/services/captureService";
import { resourcesApi } from "@/services/resourcesApi";
import type { VisualCaptureState } from "@/types/resources";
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
  applyResourceState: (state: ResourcePressure) => Promise<void>;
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

/**
 * Fase 08.1 (item 11) — informa ao Resource Registry o estado real da
 * sessão de captura visual (`POST /consumers/visual_capture/state`).
 * Fire-and-forget: falha (backend fora do ar, web) nunca quebra a
 * captura. Só envia quando o par (estado, sessão) muda, para não
 * inundar o backend a cada evento de estatísticas.
 */
let lastReportedVisualCaptureKey = "";
function reportVisualCaptureState(
  state: VisualCaptureState,
  sessionId: string | null,
  ramMb: number,
): void {
  const key = `${state}:${sessionId ?? ""}`;
  if (key === lastReportedVisualCaptureKey) return;
  lastReportedVisualCaptureKey = key;
  void resourcesApi
    .reportVisualCaptureState({ state, ram_mb: ramMb, vram_mb: 0, session_id: sessionId })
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
      reportVisualCaptureState(
        toVisualCaptureState(targetState),
        payload.session_id ?? get().session?.session_id ?? null,
        stats ? stats.allocated_memory_bytes / 1024 / 1024 : 0,
      );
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
    try {
      const session = await captureService.startCapture(windowId, config, authorized);
      set({
        session,
        captureState: session.state,
        previewMeta: null,
        previewDimensions: null,
        previewSequence: 0,
        previewConfigGeneration: 0,
        actionBusy: false,
      });
      // A sessão começou a inicializar: o registro sai de INACTIVE.
      reportVisualCaptureState("INITIALIZING", session.session_id, 0);
      // A revisão vem do backend: `refreshDiagnostics` aplica o
      // `revision` nativo do status (nunca `prev.revision + 1` artificial).
      await get().refreshDiagnostics();
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao iniciar captura.") });
      throw err;
    }
  },

  stopCapture: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    invalidatePreviewRequests();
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
    if (!isTauriRuntime()) return;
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
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao aplicar estado de recursos à captura.") });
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
