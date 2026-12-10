import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  useOverlayStore,
  acquireOverlaySubscription,
  resetOverlayStoreForTests,
} from "@/stores/useOverlayStore";
import { defaultOverlayConfig } from "@/types/overlay";
import type {
  OverlayEventPayload,
  OverlaySnapshot,
  OverlayState,
  OverlayStatus,
} from "@/types/overlay";

const mocks = vi.hoisted(() => ({
  isTauri: vi.fn(() => true),
  getCapabilities: vi.fn(),
  requestAdmission: vi.fn(),
  cancelAdmission: vi.fn(),
  setResourceBudget: vi.fn(),
  reportFloatingOverlayState: vi.fn(),
  start: vi.fn(),
  stop: vi.fn(),
  show: vi.fn(),
  hide: vi.fn(),
  setMode: vi.fn(),
  getStatus: vi.fn(),
  getConfig: vi.fn(),
  updateConfig: vi.fn(),
  setPosition: vi.fn(),
  getSnapshot: vi.fn(),
  getDiagnostics: vi.fn(),
  getAuthorizationIdentity: vi.fn(),
  subscribe: vi.fn(),
  unlisten: vi.fn(),
  eventHandler: null as ((payload: OverlayEventPayload) => void) | null,
}));

vi.mock("@/shared/backendBridge", () => ({
  isTauriRuntime: () => mocks.isTauri(),
}));

vi.mock("@/services/resourcesApi", () => ({
  resourcesApi: {
    reportFloatingOverlayState: mocks.reportFloatingOverlayState,
  },
}));

vi.mock("@/stores/useBackendStore", () => ({
  useBackendStore: {
    getState: () => ({
      snapshot: { instanceId: "backend-1" },
      telemetryChain: { backendSessionId: null },
    }),
  },
}));

vi.mock("@/services/overlayService", () => {
  class OverlayContractError extends Error {
    command: string;
    constructor(command: string, detail: string) {
      super(`Resposta inválida do backend em ${command}: ${detail}`);
      this.name = "OverlayContractError";
      this.command = command;
    }
  }
  return {
    OverlayContractError,
    overlayService: {
      getCapabilities: mocks.getCapabilities,
      requestAdmission: mocks.requestAdmission,
      cancelAdmission: mocks.cancelAdmission,
      setResourceBudget: mocks.setResourceBudget,
      start: mocks.start,
      stop: mocks.stop,
      show: mocks.show,
      hide: mocks.hide,
      setMode: mocks.setMode,
      getStatus: mocks.getStatus,
      getConfig: mocks.getConfig,
      updateConfig: mocks.updateConfig,
      setPosition: mocks.setPosition,
      getSnapshot: mocks.getSnapshot,
      getDiagnostics: mocks.getDiagnostics,
      getAuthorizationIdentity: mocks.getAuthorizationIdentity,
    },
    subscribeOverlayEvents: mocks.subscribe,
  };
});

const sampleGeometry = {
  x: 100,
  y: 50,
  width: 320,
  height: 200,
  physical_x: 100,
  physical_y: 50,
  physical_width: 320,
  physical_height: 200,
  scale_factor: 1,
  monitor_id: "monitor-0",
  monitor_name: "Principal",
  work_area: { x: 0, y: 0, width: 1920, height: 1040 },
  anchor: "top-left" as const,
  margin_px: 12,
  revision: 1,
  within_work_area: true,
};

const sampleSession = {
  session_id: "ovl-1",
  generation: 1,
  window_id: "win-1",
  window_title: "Nexa Test Window",
  selection_generation: 2,
  capture_session_id: "cap-1",
  capture_session_generation: 1,
  geometry_revision: 1,
  config_revision: 1,
  created_at: "2026-12-09T10:00:00.000Z",
  state: "VISIBLE" as const,
};

function makeStatus(overrides: Partial<OverlayStatus> = {}): OverlayStatus {
  return {
    state: "VISIBLE",
    session: sampleSession,
    config_requested: defaultOverlayConfig(),
    config_effective: defaultOverlayConfig(),
    geometry: sampleGeometry,
    visible: true,
    mode: "Informative",
    resource_pressure: "NORMAL",
    telemetry_unavailable: false,
    effective_update_hz: 2,
    state_reason: "ok",
    revision: 1,
    ...overrides,
  };
}

function makeSnapshot(overrides: Partial<OverlaySnapshot> = {}): OverlaySnapshot {
  return {
    overlay_session_id: "ovl-1",
    generation: 1,
    sequence: 1,
    timestamp: "2026-12-09T10:00:00.000Z",
    source_status: "AVAILABLE",
    capture_state: "CAPTURING",
    resource_pressure: "NORMAL",
    hardware: {
      cpu_percent: 18,
      gpu_percent: 24,
      ram_percent: 80,
      ram_used_mb: 6400,
      ram_total_mb: 8000,
      vram_used_mb: 1200,
      vram_total_mb: 4000,
      cpu_temperature_celsius: 62,
      gpu_temperature_celsius: 58,
    },
    capture: {
      capture_fps: 30,
      processing_fps: 15,
      preview_fps: 10,
      capture_latency_ms: 2.3,
      processing_latency_ms: 1.1,
      frame_age_ms: 34,
      buffer_usage: 1,
      buffer_capacity: 3,
    },
    data_age_ms: 120,
    telemetry_stale: false,
    telemetry_available: true,
    warnings: [],
    ...overrides,
  };
}

function makeIdentity(overrides: Record<string, unknown> = {}) {
  return {
    overlay_session_id: "ovl-1",
    generation: 1,
    window_id: "win-1",
    selection_generation: 2,
    capture_session_id: "cap-1",
    capture_session_generation: 1,
    authorized: true,
    ...overrides,
  };
}

function stateChanged(
  state: OverlayState,
  revision = 1,
  sessionId: string | null = "ovl-1",
): OverlayEventPayload {
  return {
    event: "state-changed",
    session_id: sessionId,
    generation: 1,
    revision,
    state,
    reason: "evento de teste",
    at: "2026-12-09T10:00:00Z",
  };
}

function snapshotEvent(snapshot: OverlaySnapshot, revision = 1): OverlayEventPayload {
  return {
    event: "snapshot-updated",
    session_id: snapshot.overlay_session_id,
    generation: snapshot.generation,
    revision,
    sequence: snapshot.sequence,
    snapshot,
    at: "2026-12-09T10:00:00Z",
  };
}

async function startSession() {
  await useOverlayStore.getState().startOverlay("win-1", null, true);
  expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
}

describe("useOverlayStore", () => {
  beforeEach(() => {
    resetOverlayStoreForTests();
    mocks.isTauri.mockReturnValue(true);
    mocks.eventHandler = null;
    mocks.unlisten.mockClear();
    for (const fn of [
      mocks.getCapabilities,
      mocks.requestAdmission,
      mocks.cancelAdmission,
      mocks.setResourceBudget,
      mocks.reportFloatingOverlayState,
      mocks.start,
      mocks.stop,
      mocks.show,
      mocks.hide,
      mocks.setMode,
      mocks.getStatus,
      mocks.getConfig,
      mocks.updateConfig,
      mocks.setPosition,
      mocks.getSnapshot,
      mocks.getDiagnostics,
      mocks.getAuthorizationIdentity,
      mocks.subscribe,
    ]) {
      fn.mockReset();
    }
    mocks.getCapabilities.mockResolvedValue({
      supported: true,
      reason: null,
      multi_monitor: true,
      dpi_aware: true,
      transparent_window: true,
      max_update_hz: 10,
      vision_manager_enabled: false,
    });
    mocks.requestAdmission.mockResolvedValue("ovl-adm-1");
    mocks.cancelAdmission.mockResolvedValue(undefined);
    mocks.setResourceBudget.mockResolvedValue({ outcome: "applied", grant_state: "NEGOTIATED" });
    mocks.reportFloatingOverlayState.mockResolvedValue({
      module_id: "floating_overlay",
      display_name: "Overlay",
      planned_phase: "09",
      implemented: true,
      operational: false,
      priority: "P3",
      state: "INITIALIZING",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 0,
      granted_vram_mb: 0,
      vram_estimated: false,
      session_generation: null,
      budget_revision: 1,
    });
    mocks.start.mockResolvedValue(sampleSession);
    mocks.stop.mockResolvedValue(undefined);
    mocks.show.mockResolvedValue(makeStatus());
    mocks.hide.mockResolvedValue(makeStatus({ state: "HIDDEN", visible: false }));
    mocks.setMode.mockImplementation(async (mode: string) => {
      return makeStatus({
        state: mode === "Interactive" ? "INTERACTIVE" : "VISIBLE",
        mode: mode as OverlayStatus["mode"],
      });
    });
    mocks.getStatus.mockResolvedValue(makeStatus());
    mocks.getConfig.mockResolvedValue({
      requested: defaultOverlayConfig(),
      effective: defaultOverlayConfig(),
    });
    mocks.updateConfig.mockImplementation(async (config: unknown) => config);
    mocks.setPosition.mockImplementation(
      async (position: { anchor: string; margin_px?: number }) => ({
        ...sampleGeometry,
        revision: 2,
        anchor: position.anchor,
        margin_px: position.margin_px ?? 12,
      }),
    );
    mocks.getSnapshot.mockResolvedValue(makeSnapshot());
    mocks.getDiagnostics.mockResolvedValue({
      state: "VISIBLE",
      session: {
        session_id: "ovl-1",
        generation: 1,
        window_id: "win-1",
        window_title: "Nexa Test Window",
      },
      telemetry_available: true,
      telemetry_stale: false,
      snapshot_age_ms: 120,
      events_discarded: 0,
      last_error: null,
      monitors: [],
      scale_factor: 1,
      effective_update_hz: 2,
      revision: 1,
    });
    mocks.getAuthorizationIdentity.mockResolvedValue(makeIdentity());
    mocks.subscribe.mockImplementation(async (handler: (p: OverlayEventPayload) => void) => {
      mocks.eventHandler = handler;
      return mocks.unlisten;
    });
  });

  it("inicialização sem autorização é rejeitada sem IPC", async () => {
    await expect(useOverlayStore.getState().startOverlay("win-1", null, false)).rejects.toThrow();
    expect(mocks.start).not.toHaveBeenCalled();
    expect(useOverlayStore.getState().session).toBeNull();
    expect(useOverlayStore.getState().error).toMatch(/autorização/);
  });

  it("inicialização com origem válida cria sessão", async () => {
    await startSession();
    const state = useOverlayStore.getState();
    expect(state.session?.window_id).toBe("win-1");
    expect(state.overlayState).toBe("VISIBLE");
    expect(state.visible).toBe(true);
    expect(state.sourceAvailable).toBe(true);
    expect(mocks.requestAdmission).toHaveBeenCalledWith("win-1", true);
    expect(mocks.start).toHaveBeenCalledWith("win-1", defaultOverlayConfig(), true, "ovl-adm-1");
    expect(useOverlayStore.getState().grantState).toBe("NEGOTIATED");
  });

  it("backend indisponível usa o fallback local explícito (LOCAL_FALLBACK)", async () => {
    // §7.2/§8: o informe INITIALIZING falha → fallback local explícito
    // é aplicado e o início segue com o teto de referência — nunca
    // apresentado como concessão real.
    mocks.reportFloatingOverlayState.mockRejectedValue(new Error("backend fora do ar"));
    await startSession();
    const state = useOverlayStore.getState();
    expect(state.session?.session_id).toBe("ovl-1");
    expect(state.grantState).toBe("LOCAL_FALLBACK");
    expect(mocks.setResourceBudget).toHaveBeenCalledWith(
      expect.objectContaining({ local_fallback: true }),
    );
  });

  it("concessão insuficiente recusa o início e invalida a tentativa", async () => {
    mocks.reportFloatingOverlayState.mockResolvedValue({
      module_id: "floating_overlay",
      display_name: "Overlay",
      planned_phase: "09",
      implemented: true,
      operational: false,
      priority: "P3",
      state: "INITIALIZING",
      requested_ram_mb: 50,
      granted_ram_mb: 30,
      requested_vram_mb: 0,
      granted_vram_mb: 0,
      vram_estimated: false,
      session_generation: null,
      budget_revision: 1,
    });
    await expect(useOverlayStore.getState().startOverlay("win-1", null, true)).rejects.toThrow(
      /Orçamento insuficiente/,
    );
    expect(mocks.start).not.toHaveBeenCalled();
    expect(mocks.cancelAdmission).toHaveBeenCalledWith("ovl-adm-1");
    expect(useOverlayStore.getState().grantState).toBe("REJECTED");
    expect(useOverlayStore.getState().session).toBeNull();
  });

  it("concessão obsoleta (revisão menor) recusa o início", async () => {
    // Primeira negociação aplica a revisão 5; a segunda, com revisão 3
    // do mesmo backend, é obsoleta (STALE).
    mocks.reportFloatingOverlayState.mockResolvedValue({
      module_id: "floating_overlay",
      display_name: "Overlay",
      planned_phase: "09",
      implemented: true,
      operational: false,
      priority: "P3",
      state: "INITIALIZING",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 0,
      granted_vram_mb: 0,
      vram_estimated: false,
      session_generation: null,
      budget_revision: 5,
    });
    await startSession();
    expect(useOverlayStore.getState().grantState).toBe("NEGOTIATED");
    await useOverlayStore.getState().stopOverlay();
    mocks.reportFloatingOverlayState.mockResolvedValue({
      module_id: "floating_overlay",
      display_name: "Overlay",
      planned_phase: "09",
      implemented: true,
      operational: false,
      priority: "P3",
      state: "INITIALIZING",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 0,
      granted_vram_mb: 0,
      vram_estimated: false,
      session_generation: null,
      budget_revision: 3,
    });
    await expect(useOverlayStore.getState().startOverlay("win-1", null, true)).rejects.toThrow(
      /obsoleta/,
    );
    expect(useOverlayStore.getState().grantState).toBe("STALE");
  });

  it("encerrar reporta ENDED ao registro e volta a concessão para UNKNOWN", async () => {
    await startSession();
    await useOverlayStore.getState().stopOverlay();
    expect(mocks.reportFloatingOverlayState).toHaveBeenCalledWith(
      expect.objectContaining({ state: "ENDED", session_id: "ovl-1", session_generation: 1 }),
    );
    expect(useOverlayStore.getState().grantState).toBe("UNKNOWN");
  });

  it("dois starts simultâneos criam uma única sessão", async () => {
    const store = useOverlayStore.getState();
    const p1 = store.startOverlay("win-1", null, true);
    const p2 = store.startOverlay("win-1", null, true);
    await Promise.all([p1, p2]);
    expect(mocks.start).toHaveBeenCalledTimes(1);
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
  });

  it("exibir → VISIBLE; ocultar → HIDDEN; encerrar → STOPPED", async () => {
    await startSession();
    const store = useOverlayStore.getState();
    expect(await store.hideOverlay()).toBe(true);
    expect(useOverlayStore.getState().overlayState).toBe("HIDDEN");
    expect(useOverlayStore.getState().visible).toBe(false);
    expect(useOverlayStore.getState().manuallyHidden).toBe(true);

    expect(await useOverlayStore.getState().showOverlay()).toBe(true);
    expect(useOverlayStore.getState().overlayState).toBe("VISIBLE");
    expect(useOverlayStore.getState().visible).toBe(true);
    expect(useOverlayStore.getState().manuallyHidden).toBe(false);

    await useOverlayStore.getState().stopOverlay();
    const after = useOverlayStore.getState();
    expect(after.overlayState).toBe("STOPPED");
    expect(after.session).toBeNull();
    expect(after.latestSnapshot).toBeNull();
    expect(after.geometry).toBeNull();
  });

  it("alternar modo interativo atualiza o estado", async () => {
    await startSession();
    expect(await useOverlayStore.getState().setMode("Interactive")).toBe(true);
    expect(useOverlayStore.getState().overlayState).toBe("INTERACTIVE");
    expect(useOverlayStore.getState().interactionMode).toBe("Interactive");
    expect(await useOverlayStore.getState().setMode("Compact")).toBe(true);
    expect(useOverlayStore.getState().interactionMode).toBe("Compact");
  });

  it("modo interativo é recusado quando a origem não está disponível", async () => {
    await startSession();
    useOverlayStore
      .getState()
      .applyOverlayEvent(
        snapshotEvent(makeSnapshot({ sequence: 2, source_status: "UNAVAILABLE" }), 2),
      );
    expect(useOverlayStore.getState().sourceAvailable).toBe(false);
    expect(await useOverlayStore.getState().setMode("Interactive")).toBe(false);
    expect(mocks.setMode).not.toHaveBeenCalled();
  });

  it("remover seleção invalida a sessão (authorization-revoked)", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "authorization-revoked",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      reason: "Seleção removida pelo usuário.",
      at: "2026-12-09T10:01:00Z",
    });
    const state = useOverlayStore.getState();
    expect(state.session).toBeNull();
    expect(state.overlayState).toBe("STOPPED");
    expect(state.visible).toBe(false);
    expect(state.latestSnapshot).toBeNull();
  });

  it("alterar origem não transfere autorização (evento de outra sessão descartado)", async () => {
    await startSession();
    const before = useOverlayStore.getState().discardedEvents;
    useOverlayStore.getState().applyOverlayEvent(stateChanged("VISIBLE", 2, "ovl-2"));
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
    expect(useOverlayStore.getState().discardedEvents).toBe(before + 1);
    // Revalidação com outra origem também invalida a sessão vigente.
    mocks.getAuthorizationIdentity.mockResolvedValueOnce(makeIdentity({ window_id: "win-2" }));
    expect(await useOverlayStore.getState().revalidateAuthorization()).toBe(false);
    expect(useOverlayStore.getState().session).toBeNull();
  });

  it("encerrar janela de origem encerra o overlay (session-ended)", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "session-ended",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      reason: "Janela de origem encerrada.",
      at: "2026-12-09T10:01:00Z",
    });
    const state = useOverlayStore.getState();
    expect(state.session).toBeNull();
    expect(state.overlayState).toBe("STOPPED");
    expect(state.visible).toBe(false);
  });

  it("minimizar origem oculta; restaurar revalida antes de mostrar", async () => {
    await startSession();
    useOverlayStore
      .getState()
      .applyOverlayEvent(
        snapshotEvent(makeSnapshot({ sequence: 2, source_status: "MINIMIZED" }), 2),
      );
    expect(useOverlayStore.getState().overlayState).toBe("HIDDEN");
    expect(useOverlayStore.getState().visible).toBe(false);
    expect(useOverlayStore.getState().session).not.toBeNull();

    // Restauração com autorização revogada: não mostra e invalida a sessão.
    mocks.getAuthorizationIdentity.mockResolvedValueOnce(makeIdentity({ authorized: false }));
    expect(await useOverlayStore.getState().showOverlay()).toBe(false);
    expect(useOverlayStore.getState().session).toBeNull();
    expect(useOverlayStore.getState().visible).toBe(false);
  });

  it("evento de sessão anterior (geração antiga) é descartado", async () => {
    await startSession();
    const before = useOverlayStore.getState().discardedEvents;
    useOverlayStore.getState().applyOverlayEvent({
      event: "state-changed",
      session_id: "ovl-1",
      generation: 0,
      revision: 2,
      state: "HIDDEN",
      reason: "evento atrasado",
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().overlayState).toBe("VISIBLE");
    expect(useOverlayStore.getState().discardedEvents).toBe(before + 1);
  });

  it("resposta IPC antiga (revisão menor) é descartada no refreshAll", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent(stateChanged("VISIBLE", 5));
    expect(useOverlayStore.getState().revision).toBe(5);
    mocks.getStatus.mockResolvedValueOnce(
      makeStatus({ revision: 3, state: "HIDDEN", visible: false }),
    );
    mocks.getSnapshot.mockResolvedValueOnce(makeSnapshot());
    await useOverlayStore.getState().refreshAll();
    // O status antigo não sobrescreveu o estado vigente.
    expect(useOverlayStore.getState().overlayState).toBe("VISIBLE");
    expect(useOverlayStore.getState().visible).toBe(true);
  });

  it("falha de criação da janela → limpeza completa", async () => {
    mocks.start.mockRejectedValueOnce(new Error("CreateWindow falhou"));
    await expect(useOverlayStore.getState().startOverlay("win-1", null, true)).rejects.toThrow(
      "CreateWindow falhou",
    );
    const state = useOverlayStore.getState();
    expect(state.session).toBeNull();
    expect(state.latestSnapshot).toBeNull();
    expect(state.geometry).toBeNull();
    expect(state.visible).toBe(false);
    expect(state.actionBusy).toBe(false);
    expect(state.error).toMatch(/CreateWindow/);
  });

  it("pressão crítica suspende; recuperação respeita a visibilidade solicitada", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "resource-constrained",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      pressure: "CRITICAL",
      effective_update_hz: 0,
      reason: "Pressão crítica de RAM.",
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().overlayState).toBe("SUSPENDED");
    expect(useOverlayStore.getState().visible).toBe(false);
    expect(useOverlayStore.getState().session).not.toBeNull();

    useOverlayStore.getState().applyOverlayEvent({
      event: "resource-constrained",
      session_id: "ovl-1",
      generation: 1,
      revision: 3,
      pressure: "RECOVERING",
      effective_update_hz: 1,
      reason: "Recuperação.",
      at: "2026-12-09T10:02:00Z",
    });
    expect(useOverlayStore.getState().overlayState).toBe("VISIBLE");
    expect(useOverlayStore.getState().visible).toBe(true);
  });

  it("recuperação NÃO restaura interface de ocultação manual", async () => {
    await startSession();
    await useOverlayStore.getState().hideOverlay();
    expect(useOverlayStore.getState().manuallyHidden).toBe(true);
    useOverlayStore.getState().applyResourcePressure("CRITICAL");
    expect(useOverlayStore.getState().overlayState).toBe("SUSPENDED");
    useOverlayStore.getState().applyResourcePressure("RECOVERING");
    expect(useOverlayStore.getState().visible).toBe(false);
    expect(useOverlayStore.getState().overlayState).toBe("SUSPENDED");
  });

  it("telemetria defasada → indicador de indisponibilidade (nunca 0%)", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent(
      snapshotEvent(
        makeSnapshot({
          sequence: 2,
          telemetry_stale: true,
          telemetry_available: true,
          hardware: {
            cpu_percent: null,
            gpu_percent: null,
            ram_percent: null,
            ram_used_mb: null,
            ram_total_mb: null,
            vram_used_mb: null,
            vram_total_mb: null,
            cpu_temperature_celsius: null,
            gpu_temperature_celsius: null,
          },
          capture: {
            capture_fps: null,
            processing_fps: null,
            preview_fps: null,
            capture_latency_ms: null,
            processing_latency_ms: null,
            frame_age_ms: null,
            buffer_usage: null,
            buffer_capacity: null,
          },
        }),
        2,
      ),
    );
    const state = useOverlayStore.getState();
    expect(state.telemetryUnavailable).toBe(true);
    expect(state.latestSnapshot?.hardware.cpu_percent).toBeNull();
    expect(state.latestSnapshot?.capture.capture_fps).toBeNull();
  });

  it("backend desconectado → política conservadora (1 Hz, telemetria indisponível)", async () => {
    await startSession();
    useOverlayStore.getState().setBackendUnavailable(true);
    const state = useOverlayStore.getState();
    expect(state.backendUnavailable).toBe(true);
    expect(state.conservativePolicyActive).toBe(true);
    expect(state.telemetryUnavailable).toBe(true);
    expect(state.effectiveUpdateHz).toBe(1);
    useOverlayStore.getState().setBackendUnavailable(false);
    expect(useOverlayStore.getState().backendUnavailable).toBe(false);
    expect(useOverlayStore.getState().conservativePolicyActive).toBe(false);
  });

  it("configuração inválida é rejeitada sem IPC", async () => {
    await startSession();
    expect(
      await useOverlayStore.getState().updateConfig({ ...defaultOverlayConfig(), opacity: 150 }),
    ).toBe(false);
    expect(mocks.updateConfig).not.toHaveBeenCalled();
    expect(useOverlayStore.getState().error).toMatch(/inválida/);
    expect(
      await useOverlayStore.getState().updateConfig({ ...defaultOverlayConfig(), opacity: 75 }),
    ).toBe(true);
    expect(useOverlayStore.getState().configEffective.opacity).toBe(75);
  });

  it("geometria: movimentação, coordenadas negativas, troca de monitor e DPI", async () => {
    await startSession();
    const store = useOverlayStore.getState();
    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      geometry: { ...sampleGeometry, x: 400, y: 300, revision: 2 },
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().geometry?.x).toBe(400);

    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 3,
      geometry: { ...sampleGeometry, x: -1920, y: -100, revision: 3 },
      at: "2026-12-09T10:02:00Z",
    });
    expect(useOverlayStore.getState().geometry?.x).toBe(-1920);

    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 4,
      geometry: {
        ...sampleGeometry,
        monitor_id: "monitor-1",
        monitor_name: "Secundário",
        scale_factor: 1.5,
        physical_x: 150,
        physical_width: 480,
        revision: 4,
      },
      at: "2026-12-09T10:03:00Z",
    });
    const geometry = useOverlayStore.getState().geometry;
    expect(geometry?.monitor_id).toBe("monitor-1");
    expect(geometry?.scale_factor).toBe(1.5);
  });

  it("geometria defasada é descartada; fora da área útil é registrada sem inventar coords", async () => {
    await startSession();
    const store = useOverlayStore.getState();
    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 5,
      geometry: { ...sampleGeometry, revision: 5, x: 500 },
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().geometry?.x).toBe(500);
    const discardedBefore = useOverlayStore.getState().discardedEvents;
    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 6,
      geometry: { ...sampleGeometry, revision: 3, x: 999 },
      at: "2026-12-09T10:02:00Z",
    });
    expect(useOverlayStore.getState().geometry?.x).toBe(500);
    expect(useOverlayStore.getState().discardedEvents).toBe(discardedBefore + 1);

    store.applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 7,
      geometry: { ...sampleGeometry, revision: 7, x: 2500, within_work_area: false },
      at: "2026-12-09T10:03:00Z",
    });
    expect(useOverlayStore.getState().geometry?.within_work_area).toBe(false);
    expect(useOverlayStore.getState().geometry?.x).toBe(2500);
  });

  it("monitor indisponível: geometria sem monitor é aceita e registrada", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "geometry-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      geometry: { ...sampleGeometry, monitor_id: null, monitor_name: null, revision: 2 },
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().geometry?.monitor_id).toBeNull();
  });

  it("overlay inativo não aceita atualizações (snapshot sem sessão descartado)", () => {
    const before = useOverlayStore.getState().discardedEvents;
    useOverlayStore.getState().applyOverlayEvent(snapshotEvent(makeSnapshot()));
    expect(useOverlayStore.getState().latestSnapshot).toBeNull();
    expect(useOverlayStore.getState().discardedEvents).toBe(before + 1);
  });

  it("overlay oculto tem consumo reduzido: snapshots coalescidos, sem republicar", async () => {
    await startSession();
    expect(useOverlayStore.getState().latestSnapshot?.sequence).toBe(1);
    useOverlayStore.getState().applyOverlayEvent(stateChanged("HIDDEN", 2));
    expect(useOverlayStore.getState().overlayState).toBe("HIDDEN");
    const coalescedBefore = useOverlayStore.getState().coalescedSnapshots;
    useOverlayStore.getState().applyOverlayEvent(snapshotEvent(makeSnapshot({ sequence: 2 }), 3));
    expect(useOverlayStore.getState().latestSnapshot?.sequence).toBe(1);
    expect(useOverlayStore.getState().coalescedSnapshots).toBe(coalescedBefore + 1);
  });

  it("snapshots repetidos são coalescidos", async () => {
    await startSession();
    const snapshot = makeSnapshot({ sequence: 2 });
    useOverlayStore.getState().applyOverlayEvent(snapshotEvent(snapshot, 2));
    expect(useOverlayStore.getState().latestSnapshot?.sequence).toBe(2);
    const coalescedBefore = useOverlayStore.getState().coalescedSnapshots;
    useOverlayStore.getState().applyOverlayEvent(snapshotEvent(snapshot, 3));
    expect(useOverlayStore.getState().coalescedSnapshots).toBe(coalescedBefore + 1);
    expect(useOverlayStore.getState().latestSnapshot?.sequence).toBe(2);
  });

  it("desmontagem remove listeners; navegação preserva a sessão", async () => {
    const release1 = acquireOverlaySubscription();
    const release2 = acquireOverlaySubscription();
    await vi.waitFor(() => expect(mocks.subscribe).toHaveBeenCalledTimes(1));
    await startSession();
    release1();
    expect(mocks.unlisten).not.toHaveBeenCalled();
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
    release2();
    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
    // A sessão sobrevive à desmontagem (o Rust é a fonte de verdade).
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
    // Reassinar (navegação de volta) não recria a sessão.
    acquireOverlaySubscription();
    await vi.waitFor(() => expect(mocks.subscribe).toHaveBeenCalledTimes(2));
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
  });

  it("sem Tauri → indisponibilidade informada, sem assinatura", async () => {
    mocks.isTauri.mockReturnValue(false);
    const release = acquireOverlaySubscription();
    await vi.waitFor(() => expect(useOverlayStore.getState().available).toBe(false));
    expect(mocks.subscribe).not.toHaveBeenCalled();
    release();
  });

  it("Vision Manager desabilitado → nenhum consumo de quadros", async () => {
    await useOverlayStore.getState().refreshAll();
    expect(useOverlayStore.getState().capabilities?.vision_manager_enabled).toBe(false);
    expect(useOverlayStore.getState().latestSnapshot).not.toHaveProperty("bytes");
    expect(useOverlayStore.getState().latestSnapshot).not.toHaveProperty("pixels");
    // Só comandos overlay_* foram usados pela store.
    const called = [
      mocks.getCapabilities,
      mocks.getStatus,
      mocks.getConfig,
      mocks.getSnapshot,
      mocks.getDiagnostics,
    ].filter((fn) => fn.mock.calls.length > 0);
    expect(called.length).toBeGreaterThan(0);
  });

  it("reinícios repetidos sem acúmulo de sessão", async () => {
    for (let i = 0; i < 3; i += 1) {
      await useOverlayStore.getState().startOverlay("win-1", null, true);
      expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
      await useOverlayStore.getState().stopOverlay();
      expect(useOverlayStore.getState().session).toBeNull();
      expect(useOverlayStore.getState().latestSnapshot).toBeNull();
      expect(useOverlayStore.getState().geometry).toBeNull();
    }
    expect(mocks.start).toHaveBeenCalledTimes(3);
    expect(mocks.stop).toHaveBeenCalledTimes(3);
  });

  it("setPosition válido atualiza a geometria; inválido é rejeitado sem IPC", async () => {
    await startSession();
    expect(
      await useOverlayStore.getState().setPosition({ anchor: "bottom-right", margin_px: 8 }),
    ).toBe(true);
    expect(useOverlayStore.getState().geometry?.anchor).toBe("bottom-right");
    expect(useOverlayStore.getState().geometry?.margin_px).toBe(8);
    expect(
      await useOverlayStore.getState().setPosition({ anchor: "top-left", margin_px: -1 }),
    ).toBe(false);
  });

  it("refreshDiagnostics aplica o diagnóstico do Rust", async () => {
    await useOverlayStore.getState().refreshDiagnostics();
    expect(useOverlayStore.getState().diagnostics?.state).toBe("VISIBLE");
    expect(useOverlayStore.getState().diagnostics?.snapshot_age_ms).toBe(120);
  });

  it("evento de erro registra o resumo sem encerrar a sessão por conta própria", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "error",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      reason: "Falha controlada do compositor.",
      at: "2026-12-09T10:01:00Z",
    });
    const state = useOverlayStore.getState();
    expect(state.overlayState).toBe("ERROR");
    expect(state.error).toBe("Falha controlada do compositor.");
    expect(state.lastError).toBe("Falha controlada do compositor.");
  });

  it("evento de segurança de sessão antiga não encerra a sessão vigente", async () => {
    await startSession();
    useOverlayStore.getState().applyOverlayEvent({
      event: "authorization-revoked",
      session_id: "ovl-0",
      generation: 1,
      revision: 2,
      reason: "Revogação da sessão anterior.",
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
    expect(useOverlayStore.getState().overlayState).toBe("VISIBLE");
  });

  // --- Regressão Fase 09.1 (§18, §20) ---

  it("refreshAll não chama getConfig: o status já carrega as duas configs", async () => {
    await startSession();
    mocks.getConfig.mockClear();
    mocks.getStatus.mockClear();
    mocks.getCapabilities.mockClear();
    await useOverlayStore.getState().refreshAll();
    expect(mocks.getConfig).not.toHaveBeenCalled();
    expect(mocks.getStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getCapabilities).toHaveBeenCalledTimes(1);
    const state = useOverlayStore.getState();
    expect(state.configRequested).toEqual(defaultOverlayConfig());
    expect(state.configEffective).toEqual(defaultOverlayConfig());
  });

  it("updateConfig não infla a revisão local: evento oficial posterior é aplicado", async () => {
    await startSession();
    // Revisão vigente antes da atualização: 1 (do status).
    expect(useOverlayStore.getState().revision).toBe(1);
    const next = { ...defaultOverlayConfig(), opacity: 50 };
    expect(await useOverlayStore.getState().updateConfig(next)).toBe(true);
    // Sem inflação local: a revisão continua 1 — a oficial do Rust
    // chega pelo evento `configuration-changed`.
    expect(useOverlayStore.getState().revision).toBe(1);
    // Evento com a revisão oficial (1, igual à vigente): aplicado —
    // com o bug antigo (revisão local 2), seria descartado como antigo.
    useOverlayStore.getState().applyOverlayEvent({
      event: "configuration-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 1,
      config: next,
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().configEffective.opacity).toBe(50);
    expect(useOverlayStore.getState().revision).toBe(1);
  });

  it("stopOverlay não infla a revisão local", async () => {
    await startSession();
    expect(useOverlayStore.getState().revision).toBe(1);
    await useOverlayStore.getState().stopOverlay();
    expect(useOverlayStore.getState().overlayState).toBe("STOPPED");
    expect(useOverlayStore.getState().revision).toBe(1);
  });

  it("configuração efetiva é aplicada na flutuante pelo evento (não a solicitada)", async () => {
    await startSession();
    // O Rust restringe a solicitada (ex.: opacidade 90 → efetiva 50
    // sob pressão): o evento traz a EFETIVA — a flutuante a aplica.
    const effective = { ...defaultOverlayConfig(), opacity: 50 };
    useOverlayStore.getState().applyOverlayEvent({
      event: "configuration-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      config: effective,
      at: "2026-12-09T10:01:00Z",
    });
    const state = useOverlayStore.getState();
    expect(state.configEffective.opacity).toBe(50);
    // A solicitada continua sendo a base de edição (não é sobrescrita
    // pelo evento de configuração).
    expect(state.configRequested.opacity).toBe(90);
  });

  it("evento com revisão antiga é descartado após updateConfig", async () => {
    await startSession();
    const next = { ...defaultOverlayConfig(), opacity: 50 };
    await useOverlayStore.getState().updateConfig(next);
    // Evento oficial mais novo avança a revisão para 2...
    useOverlayStore.getState().applyOverlayEvent({
      event: "configuration-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 2,
      config: next,
      at: "2026-12-09T10:01:00Z",
    });
    expect(useOverlayStore.getState().revision).toBe(2);
    // ...e um evento com revisão 1 (antigo) é descartado.
    useOverlayStore.getState().applyOverlayEvent({
      event: "configuration-changed",
      session_id: "ovl-1",
      generation: 1,
      revision: 1,
      config: { ...defaultOverlayConfig(), opacity: 90 },
      at: "2026-12-09T10:00:00Z",
    });
    expect(useOverlayStore.getState().configEffective.opacity).toBe(50);
    expect(useOverlayStore.getState().discardedEvents).toBe(1);
  });
});
