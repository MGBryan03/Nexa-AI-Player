import { create } from "zustand";
import { isTauriRuntime } from "@/shared/backendBridge";
import { captureService, subscribeCaptureEvents } from "@/services/captureService";
import type {
  CaptureCapabilities,
  CaptureConfig,
  CaptureDiagnostics,
  CaptureEventPayload,
  CaptureFrameMetadata,
  CaptureSessionInfo,
  CaptureState,
  CaptureStatistics,
  CaptureStatus,
  CaptureTransition,
  PreviewFrame,
  ResourcePressure,
} from "@/types/capture";

const MAX_EVENT_HISTORY = 200;

function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err.trim()) return err;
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
  previewMeta: CaptureFrameMetadata | null;
  previewSequence: number;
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
}

let subscriberCount = 0;
let activeUnsub: (() => void) | null = null;
let initGeneration = 0;
let loadInFlight = false;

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
  previewSequence: 0,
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
          next.statistics = null;
          break;
        }
      }
      return next;
    });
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
    try {
      const session = await captureService.startCapture(windowId, config, authorized);
      set((prev) => ({
        session,
        captureState: session.state,
        revision: prev.revision + 1,
        actionBusy: false,
      }));
      await get().refreshDiagnostics();
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao iniciar captura.") });
      throw err;
    }
  },

  stopCapture: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    try {
      await captureService.stopCapture();
      set({
        session: null,
        captureState: "IDLE",
        statistics: null,
        previewMeta: null,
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
    try {
      const session = await captureService.pauseCapture();
      set({ session, captureState: session.state, actionBusy: false });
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

  requestPreviewFrame: async () => {
    try {
      const frame = await captureService.getPreviewFrame();
      if (frame) {
        // Só os METADADOS entram no estado (item 21): os bytes vão
        // direto para o canvas, fora do React.
        set((prev) =>
          frame.metadata.sequence > prev.previewSequence
            ? { previewMeta: frame.metadata, previewSequence: frame.metadata.sequence }
            : {},
        );
      }
      return frame;
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao buscar prévia.") });
      return null;
    }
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
