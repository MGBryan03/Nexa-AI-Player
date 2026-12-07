import { create } from "zustand";
import { isTauriRuntime } from "@/shared/backendBridge";
import { subscribeWindowEvents, windowService } from "@/services/windowService";
import type {
  MonitorInfo,
  SelectedWindowInfo,
  StateTransition,
  WindowDiagnostics,
  WindowEventPayload,
  WindowFilter,
  WindowGeometryResponse,
  WindowInfo,
  WindowManagerStatus,
  WindowTrackingState,
} from "@/types/windows";

const MAX_EVENT_HISTORY = 200;
const STALE_AFTER_MS = 10_000;

function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err.trim()) return err;
  return fallback;
}

export interface WindowStoreState {
  available: boolean;
  inventory: WindowInfo[];
  inventoryRevision: number;
  inventoryTotal: number;
  inventoryTruncated: boolean;
  lastInventoryAt: number | null;
  selected: SelectedWindowInfo | null;
  geometry: WindowGeometryResponse | null;
  monitors: MonitorInfo[];
  status: WindowManagerStatus | null;
  diagnostics: WindowDiagnostics | null;
  eventHistory: StateTransition[];
  trackingState: WindowTrackingState;
  loading: boolean;
  actionBusy: boolean;
  error: string | null;
  filter: WindowFilter;
  effectiveProfile: string;
  optionalDiscoverySuspended: boolean;

  applyWindowEvent: (payload: WindowEventPayload) => void;
  refreshInventory: (filter?: WindowFilter) => Promise<void>;
  refreshMonitors: () => Promise<void>;
  refreshDiagnostics: () => Promise<void>;
  selectWindow: (windowId: string) => Promise<void>;
  deselectWindow: () => Promise<void>;
  applyOperationalProfile: (profile: string, operationalState: string) => Promise<void>;
  setFilter: (filter: WindowFilter) => void;
  isInventoryStale: () => boolean;
}

let subscriberCount = 0;
let activeUnsub: (() => void) | null = null;
let initGeneration = 0;
let loadInFlight = false;

export const useWindowStore = create<WindowStoreState>((set, get) => ({
  available: false,
  inventory: [],
  inventoryRevision: 0,
  inventoryTotal: 0,
  inventoryTruncated: false,
  lastInventoryAt: null,
  selected: null,
  geometry: null,
  monitors: [],
  status: null,
  diagnostics: null,
  eventHistory: [],
  trackingState: "UNSELECTED",
  loading: false,
  actionBusy: false,
  error: null,
  filter: {},
  effectiveProfile: "Balanced",
  optionalDiscoverySuspended: false,

  applyWindowEvent: (payload) => {
    const state = get();
    // Resposta/evento antigo: descartado. A revisão do inventário só
    // avança; um evento com revisão menor que a atual nunca sobrescreve
    // dados mais recentes.
    if (payload.revision < state.inventoryRevision) return;
    // Evento de seleção anterior (item 11): eventos de estado, geometria
    // ou perda de alvo que se referem a outra janela que não a seleção
    // atual são descartados — a seleção anterior nunca afeta a atual.
    if (
      (payload.event === "state-changed" ||
        payload.event === "geometry-changed" ||
        payload.event === "target-lost") &&
      payload.window_id !== null &&
      (state.selected === null || payload.window_id !== state.selected.window.window_id)
    ) {
      return;
    }
    const now = Date.now();
    set((prev) => {
      const next: Partial<WindowStoreState> = {
        inventoryRevision: Math.max(prev.inventoryRevision, payload.revision),
        lastInventoryAt: now,
      };
      switch (payload.event) {
        case "inventory-changed": {
          if (payload.windows) {
            next.inventory = payload.windows;
            next.inventoryTotal = payload.windows.length;
            next.inventoryTruncated = false;
          }
          break;
        }
        case "selection-changed": {
          if (payload.window && payload.state) {
            const selected: SelectedWindowInfo = {
              selection: {
                window_id: payload.window.window_id,
                state: payload.state,
                validated_at: payload.at,
                revision: payload.revision,
              },
              window: payload.window,
              state: payload.state,
            };
            next.selected = selected;
            next.trackingState = payload.state;
            next.geometry = {
              window_id: payload.window.window_id,
              window_bounds: payload.window.window_bounds,
              client_bounds: payload.window.client_bounds,
              monitor_id: payload.window.monitor_id,
              dpi: payload.window.dpi,
              scale_factor: payload.window.scale_factor,
            };
          } else if (payload.window_id === null) {
            next.selected = null;
            next.geometry = null;
            next.trackingState = "UNSELECTED";
          }
          break;
        }
        case "geometry-changed": {
          if (payload.window) {
            const win = payload.window;
            next.inventory = prev.inventory.map((w) => (w.window_id === win.window_id ? win : w));
            if (prev.selected?.window.window_id === win.window_id) {
              next.selected = { ...prev.selected, window: win };
              next.geometry = {
                window_id: win.window_id,
                window_bounds: win.window_bounds,
                client_bounds: win.client_bounds,
                monitor_id: win.monitor_id,
                dpi: win.dpi,
                scale_factor: win.scale_factor,
              };
            }
          }
          break;
        }
        case "state-changed": {
          if (payload.state) {
            next.trackingState = payload.state;
            if (prev.selected) {
              next.selected = {
                ...prev.selected,
                state: payload.state,
                selection: { ...prev.selected.selection, state: payload.state },
              };
            }
            const transition: StateTransition = {
              from: prev.trackingState,
              to: payload.state,
              reason: "Evento nativo do Window Manager.",
              at: payload.at,
              window_id: payload.window_id,
              revision: payload.revision,
            };
            next.eventHistory = [...prev.eventHistory, transition].slice(-MAX_EVENT_HISTORY);
          }
          break;
        }
        case "monitor-changed": {
          if (payload.monitors) {
            next.monitors = payload.monitors;
          }
          break;
        }
        case "target-lost": {
          next.trackingState = "LOST";
          if (prev.selected) {
            next.selected = {
              ...prev.selected,
              state: "LOST",
              selection: { ...prev.selected.selection, state: "LOST" },
            };
          }
          const transition: StateTransition = {
            from: prev.trackingState,
            to: "LOST",
            reason: "Janela acompanhada foi encerrada ou perdeu a identidade.",
            at: payload.at,
            window_id: payload.window_id,
            revision: payload.revision,
          };
          next.eventHistory = [...prev.eventHistory, transition].slice(-MAX_EVENT_HISTORY);
          break;
        }
      }
      return next;
    });
  },

  refreshInventory: async (filter) => {
    if (loadInFlight) return;
    loadInFlight = true;
    const capturedGen = initGeneration;
    const appliedFilter = filter ?? get().filter;
    set({ loading: true, error: null, filter: appliedFilter });
    try {
      const [list, status] = await Promise.all([
        windowService.listWindows(appliedFilter),
        windowService.getStatus(),
      ]);
      if (capturedGen !== initGeneration) return;
      set((prev) => {
        if (list.revision < prev.inventoryRevision) return { loading: false };
        return {
          available: true,
          inventory: list.windows,
          inventoryRevision: list.revision,
          inventoryTotal: list.total,
          inventoryTruncated: list.truncated,
          lastInventoryAt: Date.now(),
          status,
          loading: false,
        };
      });
    } catch (err) {
      if (capturedGen !== initGeneration) return;
      set({ loading: false, error: extractErrorMessage(err, "Erro ao listar janelas.") });
    } finally {
      loadInFlight = false;
    }
  },

  refreshMonitors: async () => {
    try {
      const monitors = await windowService.getMonitors();
      set({ monitors, available: true });
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao listar monitores.") });
    }
  },

  refreshDiagnostics: async () => {
    try {
      const diagnostics = await windowService.getDiagnostics();
      set((prev) => {
        // Diagnósticos antigos não sobrescrevem estados recentes (item 11).
        if (diagnostics.status.revision < prev.inventoryRevision) return {};
        return {
          diagnostics,
          status: diagnostics.status,
          eventHistory: diagnostics.event_history.slice(-MAX_EVENT_HISTORY),
          inventoryRevision: Math.max(prev.inventoryRevision, diagnostics.status.revision),
        };
      });
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao carregar diagnósticos.") });
    }
  },

  selectWindow: async (windowId) => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    try {
      const selected = await windowService.selectWindow(windowId);
      set((prev) => {
        if (selected.selection.revision < prev.inventoryRevision) return { actionBusy: false };
        return {
          selected,
          trackingState: selected.state,
          geometry: {
            window_id: selected.window.window_id,
            window_bounds: selected.window.window_bounds,
            client_bounds: selected.window.client_bounds,
            monitor_id: selected.window.monitor_id,
            dpi: selected.window.dpi,
            scale_factor: selected.window.scale_factor,
          },
          actionBusy: false,
        };
      });
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao selecionar janela.") });
      throw err;
    }
  },

  deselectWindow: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null });
    try {
      await windowService.deselectWindow();
      set({ selected: null, geometry: null, trackingState: "UNSELECTED", actionBusy: false });
    } catch (err) {
      set({ actionBusy: false, error: extractErrorMessage(err, "Erro ao desselecionar janela.") });
      throw err;
    }
  },

  applyOperationalProfile: async (profile, operationalState) => {
    const suspend = operationalState === "CRITICAL";
    const state = get();
    if (state.effectiveProfile === profile && state.optionalDiscoverySuspended === suspend) return;
    set({ effectiveProfile: profile, optionalDiscoverySuspended: suspend });
    // Navegador: sem operações nativas — o estado local é atualizado, mas
    // nenhuma chamada IPC é feita (item 10: a sincronização não depende
    // da página Windows estar aberta nem do runtime).
    if (!isTauriRuntime()) return;
    try {
      const list = await windowService.refreshWindows({
        profile,
        suspend_optional_discovery: suspend,
      });
      set((prev) => {
        if (list.revision < prev.inventoryRevision) return {};
        return {
          inventory: list.windows,
          inventoryRevision: list.revision,
          inventoryTotal: list.total,
          inventoryTruncated: list.truncated,
          lastInventoryAt: Date.now(),
        };
      });
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao aplicar perfil operacional.") });
    }
  },

  setFilter: (filter) => {
    set({ filter });
    void get().refreshInventory(filter);
  },

  isInventoryStale: () => {
    const state = get();
    if (state.lastInventoryAt === null) return state.inventory.length === 0;
    return Date.now() - state.lastInventoryAt > STALE_AFTER_MS;
  },
}));

/**
 * Assinatura única dos eventos do Window Manager.
 *
 * Mesma disciplina da telemetria de recursos: uma única infraestrutura de
 * assinatura, contagem de assinantes, carga inicial única e remoção correta
 * dos listeners quando o último assinante sai. Nenhum polling: as
 * atualizações chegam pelos eventos `windows://*`; a reconciliação
 * periódica é centralizada no Rust (tick de 250 ms), não no React.
 */
export function acquireWindowSubscription(): () => void {
  subscriberCount += 1;
  if (subscriberCount === 1) {
    initGeneration += 1;
    const currentGen = initGeneration;
    void (async () => {
      if (!isTauriRuntime()) {
        // Navegador: sem operações nativas. A página mostra o aviso
        // correspondente; nenhuma assinatura é criada.
        useWindowStore.setState({ available: false, loading: false });
        return;
      }
      try {
        const unsub = await subscribeWindowEvents((payload) => {
          if (currentGen !== initGeneration || subscriberCount <= 0) return;
          useWindowStore.getState().applyWindowEvent(payload);
        });
        if (currentGen !== initGeneration || subscriberCount <= 0) {
          unsub();
          return;
        }
        activeUnsub = unsub;
        const store = useWindowStore.getState();
        await Promise.all([
          store.refreshInventory(),
          store.refreshMonitors(),
          store.refreshDiagnostics(),
        ]);
        const selected = await windowService.getSelectedWindow().catch(() => null);
        if (currentGen === initGeneration && subscriberCount > 0 && selected) {
          useWindowStore.setState({
            selected,
            trackingState: selected.state,
            geometry: {
              window_id: selected.window.window_id,
              window_bounds: selected.window.window_bounds,
              client_bounds: selected.window.client_bounds,
              monitor_id: selected.window.monitor_id,
              dpi: selected.window.dpi,
              scale_factor: selected.window.scale_factor,
            },
          });
        }
      } catch (err) {
        if (currentGen !== initGeneration || subscriberCount <= 0) return;
        useWindowStore.setState({
          available: false,
          loading: false,
          error: extractErrorMessage(err, "Erro ao assinar eventos de janelas."),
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
