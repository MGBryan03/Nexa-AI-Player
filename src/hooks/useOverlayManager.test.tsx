import { act, render, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FloatingOverlayPage } from "@/pages/FloatingOverlayPage";
import { useOverlayManager } from "@/hooks/useOverlayManager";
import { resetOverlayStoreForTests, useOverlayStore } from "@/stores/useOverlayStore";
import { defaultOverlayConfig } from "@/types/overlay";
import type { OverlayEventPayload, OverlayStatus } from "@/types/overlay";

const mocks = vi.hoisted(() => ({
  isTauri: vi.fn(() => true),
  getCapabilities: vi.fn(),
  getStatus: vi.fn(),
  getSnapshot: vi.fn(),
  subscribe: vi.fn(),
  unlisten: vi.fn(),
}));

vi.mock("@/shared/backendBridge", () => ({
  isTauriRuntime: () => mocks.isTauri(),
}));

// Fase 09.2 (§8): a store do overlay importa o backend store (para o id
// da sessão vigente) e o resourcesApi (para o informe de estado) — ambos
// precisam de mock aqui, porque o backendBridge mockado não exporta os
// símbolos que os módulos reais importam.
vi.mock("@/stores/useBackendStore", () => ({
  useBackendStore: {
    getState: () => ({
      snapshot: { instanceId: "backend-1" },
      telemetryChain: { backendSessionId: null },
    }),
  },
}));

vi.mock("@/services/resourcesApi", () => ({
  resourcesApi: {
    reportFloatingOverlayState: vi.fn().mockResolvedValue(null),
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
      getStatus: mocks.getStatus,
      getSnapshot: mocks.getSnapshot,
    },
    subscribeOverlayEvents: mocks.subscribe,
  };
});

function makeStatus(): OverlayStatus {
  return {
    state: "VISIBLE",
    session: {
      session_id: "ovl-1",
      generation: 1,
      window_id: "win-1",
      window_title: "Nexa Test Window",
      selection_generation: 2,
      capture_session_id: null,
      capture_session_generation: null,
      geometry_revision: 1,
      config_revision: 1,
      created_at: "2026-12-09T10:00:00.000Z",
      state: "VISIBLE",
    },
    config_requested: defaultOverlayConfig(),
    config_effective: defaultOverlayConfig(),
    geometry: null,
    visible: true,
    mode: "Informative",
    resource_pressure: "NORMAL",
    telemetry_unavailable: false,
    effective_update_hz: 2,
    state_reason: "ok",
    revision: 1,
  };
}

describe("useOverlayManager (Fase 09.1, §18)", () => {
  beforeEach(() => {
    resetOverlayStoreForTests();
    mocks.isTauri.mockReturnValue(true);
    mocks.getCapabilities.mockReset();
    mocks.getStatus.mockReset();
    mocks.getSnapshot.mockReset();
    mocks.subscribe.mockReset();
    mocks.unlisten.mockClear();
    mocks.getCapabilities.mockResolvedValue({
      supported: true,
      reason: null,
      multi_monitor: true,
      dpi_aware: true,
      transparent_window: true,
      max_update_hz: 10,
      vision_manager_enabled: false,
    });
    mocks.getStatus.mockResolvedValue(makeStatus());
    mocks.getSnapshot.mockResolvedValue(null);
    mocks.subscribe.mockImplementation(
      async (_handler: (p: OverlayEventPayload) => void) => mocks.unlisten,
    );
  });

  it("o objeto retornado é estável entre renders (sem refresh em loop)", () => {
    const { result, rerender } = renderHook(() => useOverlayManager());
    const first = result.current;
    rerender();
    expect(result.current).toBe(first);
    rerender();
    expect(result.current).toBe(first);
    expect(result.current.refresh).toBe(first.refresh);
  });

  it("montar a FloatingOverlayPage chama overlay_get_status uma vez, não por render", async () => {
    const { rerender, unmount } = render(<FloatingOverlayPage />);
    // Esvazia as microtarefas: assinatura + refresh inicial.
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(mocks.getStatus).toHaveBeenCalledTimes(1);
    // Re-render: o efeito [manager.refresh] não dispara de novo.
    rerender(<FloatingOverlayPage />);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(mocks.getStatus).toHaveBeenCalledTimes(1);
    expect(useOverlayStore.getState().session?.session_id).toBe("ovl-1");
    unmount();
  });
});
