import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { acquireWindowSubscription, useWindowStore } from "@/stores/useWindowStore";
import type { WindowEventPayload, WindowInfo } from "@/types/windows";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

function native() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
}

function makeWindow(overrides: Partial<WindowInfo> = {}): WindowInfo {
  return {
    window_id: "w-100-111-0",
    hwnd: 100,
    pid: 111,
    title: "Bloco de Notas",
    class_name: "Notepad",
    process_name: "notepad.exe",
    visible: true,
    minimized: false,
    maximized: false,
    focused: true,
    cloaked: false,
    window_bounds: {
      x: 100,
      y: 100,
      width: 800,
      height: 600,
      unit: "physical_px",
      coordinate_system: "screen",
    },
    client_bounds: {
      x: 0,
      y: 0,
      width: 800,
      height: 560,
      unit: "physical_px",
      coordinate_system: "client",
    },
    monitor_id: "mon-0",
    dpi: 96,
    scale_factor: 1,
    last_updated: "2026-12-07T19:00:00Z",
    availability: "AVAILABLE",
    identity: { hwnd: 100, pid: 111, process_start_time: 1, generation: 0 },
    ...overrides,
  };
}

const listPayload = (windows: WindowInfo[], revision = 2) => ({
  contract_version: "0.7.0",
  revision,
  timestamp: "2026-12-07T19:00:00Z",
  windows,
  total: windows.length,
  truncated: false,
});

const statusPayload = {
  contract_version: "0.7.0",
  state: "UNSELECTED",
  revision: 2,
  tracked_window_id: null,
  inventory_count: 1,
  monitors_count: 1,
  reconciliation_interval_ms: 2000,
  optional_discovery_suspended: false,
  hook_active: true,
  provider: "mock",
  last_error: null,
};

beforeEach(() => {
  native();
  useWindowStore.setState({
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
  });
});

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  invoke.mockReset();
  listen.mockReset();
  vi.useRealTimers();
});

describe("useWindowStore — Fase 07", () => {
  it("descarta evento antigo e aplica evento novo (revisão)", () => {
    const store = useWindowStore.getState();
    store.applyWindowEvent({
      event: "inventory-changed",
      revision: 5,
      window_id: null,
      state: null,
      window: null,
      windows: [makeWindow()],
      monitors: null,
      at: "2026-12-07T19:00:00Z",
    });
    expect(useWindowStore.getState().inventory).toHaveLength(1);
    // Evento com revisão menor não sobrescreve o inventário mais recente.
    useWindowStore.getState().applyWindowEvent({
      event: "inventory-changed",
      revision: 3,
      window_id: null,
      state: null,
      window: null,
      windows: [],
      monitors: null,
      at: "2026-12-07T19:00:01Z",
    });
    expect(useWindowStore.getState().inventory).toHaveLength(1);
    expect(useWindowStore.getState().inventoryRevision).toBe(5);
  });

  it("deduplica eventos de geometria repetidos e atualiza a seleção", () => {
    const store = useWindowStore.getState();
    const win = makeWindow();
    store.applyWindowEvent({
      event: "selection-changed",
      revision: 6,
      window_id: win.window_id,
      state: "TRACKING",
      window: win,
      windows: null,
      monitors: null,
      at: "2026-12-07T19:00:00Z",
    });
    const moved = makeWindow({
      window_bounds: { ...win.window_bounds, x: 200, y: 150 },
    });
    const geoEvent: WindowEventPayload = {
      event: "geometry-changed",
      revision: 7,
      window_id: win.window_id,
      state: "TRACKING",
      window: moved,
      windows: null,
      monitors: null,
      at: "2026-12-07T19:00:01Z",
    };
    useWindowStore.getState().applyWindowEvent(geoEvent);
    useWindowStore.getState().applyWindowEvent(geoEvent);
    expect(useWindowStore.getState().geometry?.window_bounds.x).toBe(200);
    expect(useWindowStore.getState().selected?.window.window_bounds.x).toBe(200);
  });

  it("marca LOST no evento target-lost e registra a transição no histórico", () => {
    const store = useWindowStore.getState();
    const win = makeWindow();
    store.applyWindowEvent({
      event: "selection-changed",
      revision: 6,
      window_id: win.window_id,
      state: "TRACKING",
      window: win,
      windows: null,
      monitors: null,
      at: "2026-12-07T19:00:00Z",
    });
    useWindowStore.getState().applyWindowEvent({
      event: "target-lost",
      revision: 8,
      window_id: win.window_id,
      state: "LOST",
      window: null,
      windows: null,
      monitors: null,
      at: "2026-12-07T19:00:02Z",
    });
    const state = useWindowStore.getState();
    expect(state.trackingState).toBe("LOST");
    expect(state.selected?.state).toBe("LOST");
    expect(state.eventHistory).toHaveLength(1);
    expect(state.eventHistory[0]?.to).toBe("LOST");
  });

  it("acquireWindowSubscription faz uma única carga inicial e remove listeners ao liberar", async () => {
    vi.useFakeTimers();
    listen.mockImplementation(async () => () => {});
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "window_list") return listPayload([makeWindow()]);
      if (cmd === "window_get_status") return statusPayload;
      if (cmd === "window_get_monitors") return [];
      if (cmd === "window_get_diagnostics")
        return {
          contract_version: "0.7.0",
          status: statusPayload,
          event_history: [],
          recent_errors: [],
          resource_profile: "Balanced",
        };
      if (cmd === "window_get_selected") return null;
      throw new Error(`comando inesperado ${cmd}`);
    });

    const release1 = acquireWindowSubscription();
    const release2 = acquireWindowSubscription();
    // Avança os timers falsos para drenar a cadeia de promessas da carga
    // inicial (sem setTimeout real: `flush()` travaria com fake timers).
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(0);
    // Seis listeners (um por evento windows://*), uma única carga inicial.
    expect(listen).toHaveBeenCalledTimes(6);
    expect(invoke).toHaveBeenCalledWith("window_list", { filter: {} });
    expect(invoke.mock.calls.filter((c) => c[0] === "window_list")).toHaveLength(1);

    // 180 s de relógio simulado: nenhum polling — sem novas chamadas.
    const callsBefore = invoke.mock.calls.length;
    await vi.advanceTimersByTimeAsync(180_000);
    expect(invoke.mock.calls.length).toBe(callsBefore);

    release1();
    expect(listen).toHaveBeenCalledTimes(6);
    release2();
    vi.useRealTimers();
    expect(useWindowStore.getState().inventory).toHaveLength(1);
    expect(useWindowStore.getState().available).toBe(true);
  });

  it("rejeita seleção inválida do Rust sem quebrar a store", async () => {
    invoke.mockRejectedValue({ code: "InvalidArgument", message: "HWND inválido" });
    await expect(useWindowStore.getState().selectWindow("w-0-0-0")).rejects.toMatchObject({
      message: "HWND inválido",
    });
    expect(useWindowStore.getState().selected).toBeNull();
    expect(useWindowStore.getState().actionBusy).toBe(false);
  });
});
