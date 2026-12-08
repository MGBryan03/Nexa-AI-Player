import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useCaptureResourceSync } from "@/hooks/useCaptureResourceSync";
import { captureService } from "@/services/captureService";
import { useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";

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

describe("useCaptureResourceSync (v0.8.2)", () => {
  it("carrega o status de recursos via HTTP quando conectado e sem status", () => {
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    try {
      useBackendStore.setState({
        resourcesStatus: null,
        resourceTelemetry: null,
        resourceSessionId: null,
        lastResourceTelemetryAt: null,
        resourcesLoading: false,
        resourcesError: null,
        refreshResources: refreshSpy as never,
      });
      setBackendConnected();

      renderHook(() => useCaptureResourceSync());

      // Uma única carga por sessão de backend — sem polling.
      expect(refreshSpy).toHaveBeenCalledTimes(1);
      // Sem telemetria, o backend é reportado como indisponível (sinal
      // degradado — o Rust não bloqueia mais a captura por isso).
      expect(reportSpy).toHaveBeenCalledWith(true);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("aplica o estado operacional real quando há telemetria fresca", () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(undefined);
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
        lastResourceTelemetryAt: now,
        nowTick: now,
        resourcesLoading: false,
      });
      useCaptureStore.setState({
        applyResourceState: applySpy as never,
      });
      setBackendConnected();

      renderHook(() => useCaptureResourceSync());

      expect(reportSpy).toHaveBeenCalledWith(false);
      expect(applySpy).toHaveBeenCalledWith("NORMAL");
    } finally {
      reportSpy.mockRestore();
    }
  });
});

describe("isResourcesStale (v0.8.2)", () => {
  it("status sem carimbo de tempo é defasado — nunca inventar frescor", () => {
    const now = Date.now();
    useBackendStore.setState({
      snapshot: {
        ...useBackendStore.getState().snapshot,
        state: "CONNECTED",
      },
      resourceTelemetry: null,
      resourcesStatus: {
        thermal: { is_stale: false },
      } as never,
      lastResourceTelemetryAt: null,
      nowTick: now,
    });
    expect(useBackendStore.getState().isResourcesStale()).toBe(true);
  });

  it("status com carimbo recente não é defasado", () => {
    const now = Date.now();
    useBackendStore.setState({
      snapshot: {
        ...useBackendStore.getState().snapshot,
        state: "CONNECTED",
      },
      resourceTelemetry: null,
      resourcesStatus: {
        thermal: { is_stale: false },
      } as never,
      lastResourceTelemetryAt: now,
      nowTick: now,
    });
    expect(useBackendStore.getState().isResourcesStale()).toBe(false);
  });
});
