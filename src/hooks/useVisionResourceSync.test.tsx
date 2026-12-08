import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useVisionResourceSync } from "@/hooks/useVisionResourceSync";
import { visionService } from "@/services/visionService";
import { initialTelemetryChain, useBackendStore } from "@/stores/useBackendStore";
import { useVisionStore } from "@/stores/useVisionStore";
import type { ResourceOperationalState } from "@/shared/backendBridge";

vi.mock("@/services/visionService", () => ({
  visionService: {
    reportBackendUnavailable: vi.fn().mockResolvedValue(undefined),
    // Presente apenas para a asserção negativa: o hook nunca ativa o
    // processamento (Fase 08.4, item 10).
    start: vi.fn(),
  },
}));

function setBackendConnected() {
  useBackendStore.setState({
    snapshot: {
      ...useBackendStore.getState().snapshot,
      state: "CONNECTED",
      instanceId: "sess-1",
      managedPid: 1001,
    },
    nowTick: Date.now(),
  });
}

/** Status de recursos fresco com o estado operacional dado. */
function setFreshResourcesState(state: ResourceOperationalState) {
  const now = Date.now();
  useBackendStore.setState({
    resourcesStatus: {
      operational_state: state,
    } as never,
    resourceTelemetry: {
      operational_state: state,
      is_stale: false,
    } as never,
    resourceSessionId: "sess-1",
    lastResourceTelemetryAt: now,
    nowTick: now,
    resourcesLoading: false,
  });
}

const flushMacrotasks = async (rounds = 5) => {
  for (let i = 0; i < rounds; i += 1) {
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
  }
};

beforeEach(() => {
  useBackendStore.setState({
    telemetryChain: { ...initialTelemetryChain },
    resourcesError: null,
  });
  vi.mocked(visionService.reportBackendUnavailable).mockClear();
  vi.mocked(visionService.start).mockClear();
});

afterEach(() => {
  vi.useRealTimers();
  // Sem vi.restoreAllMocks(): ele apagaria a implementação
  // `mockResolvedValue` do mock de fábrica de visionService, e os
  // testes seguintes receberiam `undefined` no lugar da promise.
});

describe("useVisionResourceSync (Fase 08.4, item 10)", () => {
  it("nunca chama vision_start — a sincronizacao nao ativa o processamento", async () => {
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("NORMAL");
      useVisionStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useVisionResourceSync());
      await flushMacrotasks();
      expect(visionService.start).not.toHaveBeenCalled();
      expect(applySpy).toHaveBeenCalledWith("NORMAL");
    } finally {
      applySpy.mockRestore();
    }
  });

  it("nunca chama vision_start quando a telemetria esta indisponivel", async () => {
    try {
      useBackendStore.setState({
        resourcesStatus: null,
        resourceTelemetry: null,
        resourceSessionId: null,
        lastResourceTelemetryAt: null,
        resourcesLoading: false,
        resourcesError: null,
      });
      setBackendConnected();
      renderHook(() => useVisionResourceSync());
      await flushMacrotasks();
      expect(visionService.reportBackendUnavailable).toHaveBeenCalledWith(true);
      expect(visionService.start).not.toHaveBeenCalled();
    } finally {
      vi.mocked(visionService.reportBackendUnavailable).mockClear();
    }
  });

  it("telemetria defasada reporta indisponivel sem ativar o processamento", async () => {
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      const now = Date.now();
      useBackendStore.setState({
        resourcesStatus: {
          operational_state: "NORMAL",
        } as never,
        resourceTelemetry: {
          operational_state: "NORMAL",
          is_stale: false,
        } as never,
        resourceSessionId: "sess-1",
        lastResourceTelemetryAt: now - 60000,
        nowTick: now,
        resourcesLoading: false,
      });
      useVisionStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useVisionResourceSync());
      await flushMacrotasks();
      expect(visionService.reportBackendUnavailable).toHaveBeenCalledWith(true);
      expect(applySpy).not.toHaveBeenCalled();
      expect(visionService.start).not.toHaveBeenCalled();
    } finally {
      applySpy.mockRestore();
    }
  });

  it("telemetria fresca aplica o estado operacional real", async () => {
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("CONSTRAINED");
      useVisionStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useVisionResourceSync());
      await flushMacrotasks();
      expect(visionService.reportBackendUnavailable).toHaveBeenCalledWith(false);
      expect(applySpy).toHaveBeenCalledWith("CONSTRAINED");
      expect(visionService.start).not.toHaveBeenCalled();
    } finally {
      applySpy.mockRestore();
    }
  });
});
