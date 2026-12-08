import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  mapOperationalStateToPressure,
  useCaptureResourceSync,
} from "@/hooks/useCaptureResourceSync";
import { captureService } from "@/services/captureService";
import { initialTelemetryChain, useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";
import type { ResourceOperationalState } from "@/shared/backendBridge";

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
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("useCaptureResourceSync (v0.8.4, item 8)", () => {
  /**
   * Estes testes rodam antes dos demais describes do arquivo (e cada hook
   * é desmontado no fim) para que nenhuma instância montada por outro
   * teste interfira nas contagens de chamadas IPC.
   */
  function setStaleResources() {
    const now = Date.now();
    useBackendStore.setState({
      resourcesStatus: {
        operational_state: "NORMAL",
        thermal: { is_stale: false },
      } as never,
      resourceTelemetry: null,
      resourceSessionId: "sess-1",
      lastResourceTelemetryAt: now - 60000,
      nowTick: now,
      resourcesLoading: false,
    });
  }

  it("falha ao reportar telemetria indisponível → novas tentativas e política conservadora NÃO confirmada", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockRejectedValue(new Error("IPC falhou"));
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    let unmount!: () => void;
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
      ({ unmount } = renderHook(() => useCaptureResourceSync()));

      // Inicial + 3 novas tentativas (250/500/1000 ms), todas com `true`.
      await vi.advanceTimersByTimeAsync(0);
      expect(reportSpy).toHaveBeenCalledTimes(1);
      expect(reportSpy).toHaveBeenLastCalledWith(true);
      await vi.advanceTimersByTimeAsync(250);
      expect(reportSpy).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(500);
      expect(reportSpy).toHaveBeenCalledTimes(3);
      await vi.advanceTimersByTimeAsync(1000);
      expect(reportSpy).toHaveBeenCalledTimes(4);
      // Sem mais tentativas depois do limite.
      await vi.advanceTimersByTimeAsync(10000);
      expect(reportSpy).toHaveBeenCalledTimes(4);
      // A falha deixou a política conservadora NÃO confirmada: um novo
      // efeito (novo status, ainda defasado) tenta de novo — nunca presume.
      setStaleResources();
      await vi.advanceTimersByTimeAsync(0);
      expect(reportSpy).toHaveBeenCalledTimes(5);
      expect(reportSpy).toHaveBeenLastCalledWith(true);
    } finally {
      reportSpy.mockRestore();
      unmount();
    }
  });

  it("falha e depois sucesso ao reportar indisponibilidade → confirmado, sem novo informe", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockRejectedValueOnce(new Error("IPC falhou"))
      .mockResolvedValue(undefined);
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    let unmount!: () => void;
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
      ({ unmount } = renderHook(() => useCaptureResourceSync()));

      await vi.advanceTimersByTimeAsync(0);
      expect(reportSpy).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(250);
      expect(reportSpy).toHaveBeenCalledTimes(2);
      expect(reportSpy).toHaveBeenLastCalledWith(true);
      // Sucesso na 2ª tentativa: o informe passa a confirmado — um novo
      // efeito com a mesma indisponibilidade NÃO dispara outro informe.
      setStaleResources();
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(10000);
      expect(reportSpy).toHaveBeenCalledTimes(2);
    } finally {
      reportSpy.mockRestore();
      unmount();
    }
  });

  it("falha ao reportar o retorno da telemetria → novas tentativas com `false`", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockRejectedValue(new Error("IPC falhou"));
    const applySpy = vi.fn().mockResolvedValue(true);
    let unmount!: () => void;
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      ({ unmount } = renderHook(() => useCaptureResourceSync()));

      await vi.advanceTimersByTimeAsync(0);
      expect(reportSpy).toHaveBeenCalledTimes(1);
      expect(reportSpy).toHaveBeenCalledWith(false);
      await vi.advanceTimersByTimeAsync(250);
      await vi.advanceTimersByTimeAsync(500);
      await vi.advanceTimersByTimeAsync(1000);
      expect(reportSpy).toHaveBeenCalledTimes(4);
      // Não confirmado: novo status fresco dispara novo ciclo.
      setFreshResourcesState("NORMAL");
      await vi.advanceTimersByTimeAsync(0);
      expect(reportSpy).toHaveBeenCalledTimes(5);
    } finally {
      reportSpy.mockRestore();
      unmount();
    }
  });

  it("recuperação durante pausa manual → pausa preservada (nunca retoma sozinho)", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(true);
    const resumeSpy = vi.spyOn(useCaptureStore.getState(), "resumeCapture");
    let unmount!: () => void;
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({
        session: {
          session_id: "cap-pause-1",
          window_id: "w-100-111-0",
          window_title: "App",
          state: "PAUSED",
          generation: 1,
          started_at: "2026-12-08T00:00:00Z",
          source_revision: 1,
        },
        captureState: "PAUSED",
        applyResourceState: applySpy as never,
      });
      setBackendConnected();
      ({ unmount } = renderHook(() => useCaptureResourceSync()));
      await flushMacrotasks();
      // A telemetria voltou: o estado operacional é aplicado (NORMAL),
      // mas a pausa manual NUNCA é anulada pelo hook — nenhuma retomada.
      expect(reportSpy).toHaveBeenCalledWith(false);
      expect(applySpy).toHaveBeenCalledWith("NORMAL");
      expect(resumeSpy).not.toHaveBeenCalled();
      expect(useCaptureStore.getState().captureState).toBe("PAUSED");
    } finally {
      reportSpy.mockRestore();
      resumeSpy.mockRestore();
      unmount();
    }
  });
});

describe("useCaptureResourceSync (v0.8.2)", () => {
  it("carrega o status de recursos via HTTP quando conectado e sem status", async () => {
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
      // degradado — o Rust não bloqueia mais a captura por isso). A
      // chamada IPC é serializada (v0.8.3), então chega em microtask.
      await flushMacrotasks();
      expect(reportSpy).toHaveBeenCalledWith(true);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("aplica o estado operacional real quando há telemetria fresca", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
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
        lastResourceTelemetryAt: now,
        nowTick: now,
        resourcesLoading: false,
      });
      useCaptureStore.setState({
        applyResourceState: applySpy as never,
      });
      setBackendConnected();

      renderHook(() => useCaptureResourceSync());

      // Chamadas IPC serializadas (v0.8.3): chegam em microtask.
      await flushMacrotasks();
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

describe("mapOperationalStateToPressure (v0.8.3, item 6)", () => {
  it.each([
    "NORMAL",
    "CONSTRAINED",
    "DEGRADED",
    "CRITICAL",
    "RECOVERING",
    "INITIALIZING",
    "PAUSED",
    "ERROR",
  ] as const)("preserva o estado real %s (identidade 1:1, sem conversão)", (state) => {
    expect(mapOperationalStateToPressure(state)).toBe(state);
  });
});

describe("useCaptureResourceSync (v0.8.3, item 6)", () => {
  it("aplica INITIALIZING como INITIALIZING (não convertido em NORMAL)", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("INITIALIZING");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await flushMacrotasks();
      expect(reportSpy).toHaveBeenCalledWith(false);
      expect(applySpy).toHaveBeenCalledWith("INITIALIZING");
      expect(applySpy).not.toHaveBeenCalledWith("NORMAL");
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("aplica ERROR como ERROR (política de segurança do Rust, não DEGRADED)", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("ERROR");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await flushMacrotasks();
      expect(applySpy).toHaveBeenCalledWith("ERROR");
      expect(applySpy).not.toHaveBeenCalledWith("DEGRADED");
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("aplica PAUSED (antes nenhuma atualização era enviada)", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("PAUSED");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await flushMacrotasks();
      expect(applySpy).toHaveBeenCalledWith("PAUSED");
      expect(applySpy).toHaveBeenCalledTimes(1);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("falha IPC → novas tentativas controladas e sem marcar aplicado antes do sucesso", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    // Falha sempre: inicial + 3 novas tentativas (250/500/1000 ms).
    const applySpy = vi.fn().mockResolvedValue(false);
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await vi.advanceTimersByTimeAsync(0);
      expect(applySpy).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(250);
      expect(applySpy).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(500);
      expect(applySpy).toHaveBeenCalledTimes(3);
      await vi.advanceTimersByTimeAsync(1000);
      expect(applySpy).toHaveBeenCalledTimes(4);
      // Sem mais tentativas depois do limite.
      await vi.advanceTimersByTimeAsync(10000);
      expect(applySpy).toHaveBeenCalledTimes(4);
      // O estado nunca foi marcado como aplicado: um novo objeto de
      // status com o mesmo NORMAL dispara nova tentativa.
      setFreshResourcesState("NORMAL");
      await vi.advanceTimersByTimeAsync(0);
      expect(applySpy).toHaveBeenCalledTimes(5);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("falha e depois sucesso: só o sucesso marca o estado como aplicado", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const applySpy = vi
      .fn()
      .mockResolvedValueOnce(false)
      .mockResolvedValueOnce(false)
      .mockResolvedValue(true);
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(250);
      await vi.advanceTimersByTimeAsync(500);
      expect(applySpy).toHaveBeenCalledTimes(3);
      // Sucesso na 3ª tentativa: novo status com o mesmo NORMAL não
      // dispara outra aplicação (já aplicado).
      setFreshResourcesState("NORMAL");
      await vi.advanceTimersByTimeAsync(0);
      expect(applySpy).toHaveBeenCalledTimes(3);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("resposta IPC atrasada não sobrescreve o estado mais recente", async () => {
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    let resolveFirst: (ok: boolean) => void = () => {};
    const first = new Promise<boolean>((resolve) => {
      resolveFirst = resolve;
    });
    const applySpy = vi
      .fn()
      .mockImplementationOnce(() => first)
      .mockResolvedValue(true);
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await flushMacrotasks();
      expect(applySpy).toHaveBeenCalledTimes(1);
      expect(applySpy).toHaveBeenLastCalledWith("NORMAL");
      // O estado desejado muda para CRITICAL enquanto a 1ª chamada está
      // pendente; a 2ª chamada resolve primeiro.
      setFreshResourcesState("CRITICAL");
      await flushMacrotasks();
      // A 1ª resposta chega atrasada, com sucesso — deve ser ignorada.
      resolveFirst(true);
      await flushMacrotasks();
      expect(applySpy).toHaveBeenCalledWith("CRITICAL");
      // Voltar a NORMAL exige nova aplicação: o último estado aplicado é
      // CRITICAL, não o NORMAL da resposta atrasada.
      setFreshResourcesState("NORMAL");
      await flushMacrotasks();
      expect(applySpy).toHaveBeenCalledTimes(3);
      expect(applySpy).toHaveBeenLastCalledWith("NORMAL");
    } finally {
      reportSpy.mockRestore();
    }
  });
});

describe("recuperação da telemetria (v0.8.3, item 7)", () => {
  it("telemetria defasada → re-solicita o status em intervalo, sem navegar", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    try {
      const now = Date.now();
      useBackendStore.setState({
        resourcesStatus: {
          operational_state: "NORMAL",
          thermal: { is_stale: false },
        } as never,
        resourceTelemetry: null,
        resourceSessionId: "sess-1",
        lastResourceTelemetryAt: now - 60000,
        nowTick: now,
        resourcesLoading: false,
        refreshResources: refreshSpy as never,
      });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      expect(refreshSpy).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(15000);
      expect(refreshSpy).toHaveBeenCalledTimes(1);
      expect(useBackendStore.getState().telemetryChain.recoveryAttempts).toBe(1);
      await vi.advanceTimersByTimeAsync(15000);
      expect(refreshSpy).toHaveBeenCalledTimes(2);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("sem defasagem, nenhuma recuperação é disparada", async () => {
    vi.useFakeTimers();
    const reportSpy = vi
      .spyOn(captureService, "reportBackendUnavailable")
      .mockResolvedValue(undefined);
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    const applySpy = vi.fn().mockResolvedValue(true);
    try {
      setFreshResourcesState("NORMAL");
      useCaptureStore.setState({ applyResourceState: applySpy as never });
      useBackendStore.setState({ refreshResources: refreshSpy as never });
      setBackendConnected();
      renderHook(() => useCaptureResourceSync());
      await vi.advanceTimersByTimeAsync(60000);
      expect(refreshSpy).not.toHaveBeenCalled();
      expect(useBackendStore.getState().telemetryChain.recoveryAttempts).toBe(0);
    } finally {
      reportSpy.mockRestore();
    }
  });

  it("recoverResourceTelemetry respeita o cooldown entre tentativas", () => {
    const refreshSpy = vi.fn().mockResolvedValue(undefined);
    useBackendStore.setState({
      snapshot: {
        ...useBackendStore.getState().snapshot,
        state: "CONNECTED",
      },
      resourcesLoading: false,
      refreshResources: refreshSpy as never,
    });
    expect(useBackendStore.getState().recoverResourceTelemetry()).toBe(true);
    expect(useBackendStore.getState().recoverResourceTelemetry()).toBe(false);
    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });
});

describe("telemetryChain (v0.8.3, item 7)", () => {
  function packet(overrides: Record<string, unknown> = {}) {
    return {
      type: "telemetry",
      timestamp: new Date().toISOString(),
      sequence: 1,
      health: {
        status: "ok",
        version: "0.8.1",
        uptime_seconds: 1,
        monitoring_enabled: true,
        stale: false,
      },
      metrics: null,
      hardware: null,
      resources: null,
      ...overrides,
    } as never;
  }

  it("registra chegada, sequência e perdas/inversões de pacotes", () => {
    const store = useBackendStore.getState();
    store.appendTelemetryPacket(packet({ sequence: 10 }));
    store.appendTelemetryPacket(packet({ sequence: 12 }));
    store.appendTelemetryPacket(packet({ sequence: 11 }));
    const chain = useBackendStore.getState().telemetryChain;
    expect(chain.packetsReceived).toBe(3);
    expect(chain.lastPacketSequence).toBe(12);
    expect(chain.packetsWithSequenceGap).toBe(1);
    expect(chain.packetsOutOfOrder).toBe(1);
    expect(chain.lastHardwareSampleSequence).toBe(12);
    expect(chain.lastHardwareSampleAt).not.toBeNull();
    expect(chain.lastFrontendEventAt).not.toBeNull();
  });

  it("registra avaliação e aplicação no Zustand a partir do resumo", () => {
    useBackendStore.setState({
      resourcesStatus: null,
      resourceSessionId: null,
      resourceTelemetry: null,
    });
    const nowIso = new Date().toISOString();
    useBackendStore.getState().applyResourceTelemetry({
      session_id: "sess-9",
      evaluation_sequence: 42,
      operational_state: "NORMAL",
      last_evaluation_at: nowIso,
      last_stream_summary_served_at: nowIso,
      last_hardware_sample_sequence: 77,
    } as never);
    const chain = useBackendStore.getState().telemetryChain;
    expect(chain.lastEvaluationSequence).toBe(42);
    expect(chain.lastEvaluationAt).toBe(Date.parse(nowIso));
    expect(chain.lastPacketPublishedAt).toBe(Date.parse(nowIso));
    expect(chain.lastHardwareSampleSequence).toBe(77);
    expect(chain.lastZustandApplyAt).not.toBeNull();
    expect(chain.backendSessionId).toBe("sess-9");
  });

  it("conta amostras descartadas de outra sessão", () => {
    useBackendStore.setState({
      resourceSessionId: "sess-9",
      resourceTelemetry: null,
      resourcesStatus: null,
    });
    useBackendStore.getState().applyResourceTelemetry({
      session_id: "sess-antiga",
      evaluation_sequence: 1,
      operational_state: "NORMAL",
    } as never);
    expect(useBackendStore.getState().telemetryChain.packetsDiscardedWrongSession).toBe(1);
    expect(useBackendStore.getState().resourceSessionId).toBe("sess-9");
  });

  it("conta erros de contrato", () => {
    useBackendStore
      .getState()
      .recordTelemetryContractError("nexa://telemetry", "campo obrigatório ausente");
    const chain = useBackendStore.getState().telemetryChain;
    expect(chain.contractErrors).toBe(1);
    expect(chain.lastContractError).toBe("nexa://telemetry: campo obrigatório ausente");
    expect(chain.lastContractErrorAt).not.toBeNull();
  });
});
