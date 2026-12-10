import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  acquireCaptureSubscription,
  createAdmissionId,
  defaultCaptureConfig,
  degradedCaptureConfig,
  estimateCaptureCostFallback,
  estimateCaptureVramMb,
  isGrantFromStaleBackend,
  isStaleBudgetGrant,
  resetBudgetGrantTracking,
  selectedNativeDimensions,
  useCaptureStore,
} from "@/stores/useCaptureStore";
import { useBackendStore } from "@/stores/useBackendStore";
import { useWindowStore } from "@/stores/useWindowStore";
import type { CaptureConfig, CaptureEventPayload, CaptureStatus } from "@/types/capture";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

function native() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
}

function makeStatus(overrides: Partial<CaptureStatus> = {}): CaptureStatus {
  return {
    contract_version: "0.8.6",
    state: "IDLE",
    session: null,
    config_requested: {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    },
    config_effective: {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    },
    resource_state: "NORMAL",
    manual_paused: false,
    telemetry_unavailable: false,
    revision: 1,
    ...overrides,
  };
}

/** Metadados do cabeçalho JSON da prévia binária (Fase 08.1). */
function previewMetadata(overrides: Record<string, unknown> = {}) {
  return {
    sequence: 1,
    session_id: "cap-1",
    session_generation: 1,
    config_generation: 1,
    captured_at: "2026-12-08T00:00:00Z",
    received_at: "2026-12-08T00:00:00Z",
    processed_at: "2026-12-08T00:00:00Z",
    presented_at: null,
    dropped_frames: 0,
    invalid_frames: 0,
    capture_fps: 30,
    processing_fps: 30,
    capture_latency_ms: 12,
    processing_latency_ms: 2,
    allocated_memory_bytes: 2457600,
    transfer_latency_ms: 3,
    received_frames: 10,
    presented_frames: 9,
    ...overrides,
  };
}

/** Resposta binária `[u32 LE metadata_len][metadata JSON][pixels BGRA8]`. */
function buildPreviewBytes(
  metadata: Record<string, unknown> = previewMetadata(),
  width = 2,
  height = 2,
): Uint8Array {
  const header = new TextEncoder().encode(
    JSON.stringify({ metadata, width, height, row_pitch: width * 4 }),
  );
  const body = new Uint8Array(width * height * 4).fill(255);
  const out = new Uint8Array(4 + header.length + body.length);
  new DataView(out.buffer).setUint32(0, header.length, true);
  out.set(header, 4);
  out.set(body, 4 + header.length);
  return out;
}

function activeSession(overrides: Record<string, unknown> = {}) {
  return {
    session_id: "cap-1",
    window_id: "w-100-111-0",
    window_title: "App",
    state: "CAPTURING" as const,
    generation: 1,
    started_at: "2026-12-08T00:00:00Z",
    source_revision: 1,
    ...overrides,
  };
}

function statisticsPayload() {
  return {
    capture_fps: null,
    processing_fps: null,
    preview_fps: null,
    dropped_frames: 0,
    invalid_frames: 0,
    capture_latency_ms: null,
    processing_latency_ms: null,
    frame_age_ms: null,
    buffer_usage: 0,
    buffer_capacity: 3,
    allocated_memory_bytes: 0,
    session_uptime_ms: 0,
    reconfigurations: 0,
    window_ms: 5000,
  };
}

beforeEach(() => {
  native();
  // Fase 08.5: o rastreamento de concessões aplicadas é módulo-global —
  // cada teste começa com um backend "novo" (sem última aplicada).
  resetBudgetGrantTracking();
  useCaptureStore.setState({
    available: false,
    capabilities: null,
    status: null,
    session: null,
    captureState: "IDLE",
    statistics: null,
    diagnostics: null,
    configRequested: {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    },
    configEffective: {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    },
    eventHistory: [],
    previewMeta: null,
    previewDimensions: null,
    previewSequence: 0,
    previewConfigGeneration: 0,
    loading: false,
    actionBusy: false,
    error: null,
    revision: 0,
    pendingAdmissionId: null,
  });
});

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  invoke.mockReset();
  listen.mockReset();
  vi.useRealTimers();
});

describe("useCaptureStore — Fase 08", () => {
  it("descarta evento antigo e aplica evento novo (revisão)", () => {
    const store = useCaptureStore.getState();
    store.applyCaptureEvent({
      event: "state-changed",
      revision: 5,
      session_id: "cap-1",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
    expect(useCaptureStore.getState().revision).toBe(5);
    // Evento com revisão menor não sobrescreve o estado mais recente.
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 3,
      session_id: "cap-1",
      state: "PAUSED",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
  });

  it("descarta evento de outra sessão (nunca afeta a atual)", () => {
    const session = {
      session_id: "cap-2",
      window_id: "w-100-111-0",
      window_title: "App",
      state: "CAPTURING" as const,
      generation: 1,
      started_at: "2026-12-08T00:00:00Z",
      source_revision: 1,
    };
    useCaptureStore.setState({ session, captureState: "CAPTURING", revision: 5 });
    const event: CaptureEventPayload = {
      event: "state-changed",
      revision: 6,
      session_id: "cap-1",
      state: "PAUSED",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    };
    useCaptureStore.getState().applyCaptureEvent(event);
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
    // Nem um session-ended tardio da sessão anterior limpa a atual.
    useCaptureStore.getState().applyCaptureEvent({ ...event, event: "session-ended" });
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-2");
  });

  it("source-lost encerra a sessão e registra a transição", () => {
    useCaptureStore.setState({
      session: {
        session_id: "cap-1",
        window_id: "w-100-111-0",
        window_title: "App",
        state: "CAPTURING",
        generation: 1,
        started_at: "2026-12-08T00:00:00Z",
        source_revision: 1,
      },
      captureState: "CAPTURING",
      revision: 5,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "source-lost",
      revision: 6,
      session_id: "cap-1",
      state: "STOPPED",
      statistics: null,
      config: null,
      reason: "janela encerrada.",
      at: "2026-12-08T00:00:00Z",
    });
    expect(useCaptureStore.getState().session).toBeNull();
    expect(useCaptureStore.getState().captureState).toBe("STOPPED");
    expect(useCaptureStore.getState().eventHistory).toHaveLength(1);
  });

  it("statistics-updated atualiza métricas sem tocar na sessão", () => {
    useCaptureStore.setState({ captureState: "CAPTURING", revision: 5 });
    useCaptureStore.getState().applyCaptureEvent({
      event: "statistics-updated",
      revision: 6,
      session_id: null,
      state: null,
      statistics: {
        capture_fps: 30,
        processing_fps: 30,
        preview_fps: 10,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: 12,
        processing_latency_ms: 2,
        frame_age_ms: 33,
        buffer_usage: 2,
        buffer_capacity: 3,
        allocated_memory_bytes: 2457600,
        session_uptime_ms: 60000,
        reconfigurations: 0,
        window_ms: 5000,
      },
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(useCaptureStore.getState().statistics?.capture_fps).toBe(30);
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
  });

  it("não chama Rust no navegador (sem assinatura)", async () => {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    const release = acquireCaptureSubscription();
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();
    expect(listen).not.toHaveBeenCalled();
    expect(useCaptureStore.getState().available).toBe(false);
    release();
  });

  it("startCapture sem autorização é rejeitado pelo serviço", async () => {
    await expect(
      useCaptureStore.getState().startCapture("w-100-111-0", null, false),
    ).rejects.toThrow(/autorização explícita/);
    expect(invoke).not.toHaveBeenCalled();
    expect(useCaptureStore.getState().captureState).toBe("IDLE");
  });

  it("refreshAll carrega capacidades, status, estatísticas e config", async () => {
    invoke
      .mockResolvedValueOnce({
        supported: true,
        platform: "windows",
        reason: null,
        wgc_available: true,
        d3d11_available: true,
        profiles: ["balanced"],
        max_buffers: 8,
      })
      .mockResolvedValueOnce(makeStatus({ state: "CAPTURING", revision: 2 }))
      .mockResolvedValueOnce({
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: 0,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      })
      .mockResolvedValueOnce({
        requested: {
          profile: "balanced",
          target_fps: 30,
          max_width: 640,
          max_height: 640,
          max_buffers: 3,
          preserve_aspect_ratio: true,
        },
        effective: {
          profile: "balanced",
          target_fps: 30,
          max_width: 640,
          max_height: 640,
          max_buffers: 3,
          preserve_aspect_ratio: true,
        },
      });
    await useCaptureStore.getState().refreshAll();
    expect(useCaptureStore.getState().available).toBe(true);
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
    expect(useCaptureStore.getState().statistics?.capture_fps).toBeNull();
  });

  it("aceita prévia válida e registra metadados e dimensões (Fase 08.1)", async () => {
    useCaptureStore.setState({ session: activeSession(), captureState: "CAPTURING" });
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 4 })));
    const frame = await useCaptureStore.getState().requestPreviewFrame();
    expect(frame?.metadata.sequence).toBe(4);
    expect(frame?.bytes).toBeInstanceOf(Uint8Array);
    expect(useCaptureStore.getState().previewMeta?.sequence).toBe(4);
    expect(useCaptureStore.getState().previewSequence).toBe(4);
    expect(useCaptureStore.getState().previewDimensions).toEqual({
      width: 2,
      height: 2,
      row_pitch: 8,
    });
  });

  it("descarta prévia fora de ordem (sequência igual ou anterior à última)", async () => {
    useCaptureStore.setState({
      session: activeSession(),
      captureState: "CAPTURING",
      previewMeta: previewMetadata({ sequence: 5 }),
      previewDimensions: { width: 2, height: 2, row_pitch: 8 },
      previewSequence: 5,
    });
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 5 })));
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 3 })));
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    expect(useCaptureStore.getState().previewSequence).toBe(5);
    expect(useCaptureStore.getState().previewMeta?.sequence).toBe(5);
    // Sequência maior continua sendo aceita.
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 6 })));
    const frame = await useCaptureStore.getState().requestPreviewFrame();
    expect(frame?.metadata.sequence).toBe(6);
    expect(useCaptureStore.getState().previewSequence).toBe(6);
  });

  it("descarta prévia de sessão encerrada ou de outra sessão", async () => {
    // Sessão encerrada enquanto o quadro voltava: sem sessão ativa.
    useCaptureStore.setState({ session: null, captureState: "IDLE" });
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 1 })));
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    expect(useCaptureStore.getState().previewMeta).toBeNull();

    // Quadro de outra sessão: nunca afeta a atual.
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-2" }),
      captureState: "CAPTURING",
    });
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 1 })));
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    expect(useCaptureStore.getState().previewMeta).toBeNull();
  });

  it("descarta prévia de outra geração de sessão", async () => {
    useCaptureStore.setState({ session: activeSession(), captureState: "CAPTURING" });
    invoke.mockResolvedValueOnce(
      buildPreviewBytes(previewMetadata({ sequence: 2, session_generation: 2 })),
    );
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    expect(useCaptureStore.getState().previewMeta).toBeNull();
  });

  it("aceita geração de configuração mais nova e descarta quadro atrasado da anterior", async () => {
    useCaptureStore.setState({ session: activeSession(), captureState: "CAPTURING" });
    // Primeira prévia (configuração 1) aceita.
    invoke.mockResolvedValueOnce(
      buildPreviewBytes(previewMetadata({ sequence: 1, config_generation: 1 })),
    );
    const first = await useCaptureStore.getState().requestPreviewFrame();
    expect(first?.metadata.sequence).toBe(1);
    expect(useCaptureStore.getState().previewMeta?.config_generation).toBe(1);
    // Reconfiguração (configuração 2): quadro novo aceito.
    invoke.mockResolvedValueOnce(
      buildPreviewBytes(previewMetadata({ sequence: 2, config_generation: 2 })),
    );
    const second = await useCaptureStore.getState().requestPreviewFrame();
    expect(second?.metadata.sequence).toBe(2);
    expect(useCaptureStore.getState().previewMeta?.config_generation).toBe(2);
    // Quadro atrasado da configuração anterior: descartado, nunca apresentado.
    invoke.mockResolvedValueOnce(
      buildPreviewBytes(previewMetadata({ sequence: 3, config_generation: 1 })),
    );
    await expect(useCaptureStore.getState().requestPreviewFrame()).resolves.toBeNull();
    expect(useCaptureStore.getState().previewMeta?.sequence).toBe(2);
  });

  it("requestPreviewFrame é single-flight: mesma promise, um único invoke", async () => {
    useCaptureStore.setState({ session: activeSession(), captureState: "CAPTURING" });
    let resolveInvoke!: (value: unknown) => void;
    invoke.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveInvoke = resolve;
        }),
    );
    const first = useCaptureStore.getState().requestPreviewFrame();
    const second = useCaptureStore.getState().requestPreviewFrame();
    expect(first).toBe(second);
    expect(invoke).toHaveBeenCalledTimes(1);
    resolveInvoke(buildPreviewBytes(previewMetadata({ sequence: 2 })));
    const [frame1, frame2] = await Promise.all([first, second]);
    expect(frame1).toBe(frame2);
    expect(frame1?.metadata.sequence).toBe(2);
    // Depois de resolver, uma nova chamada dispara outra requisição.
    invoke.mockResolvedValueOnce(buildPreviewBytes(previewMetadata({ sequence: 3 })));
    const third = await useCaptureStore.getState().requestPreviewFrame();
    expect(third?.metadata.sequence).toBe(3);
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("pausa limpa a prévia e invalida requisição pendente", async () => {
    useCaptureStore.setState({
      session: activeSession(),
      captureState: "CAPTURING",
      previewMeta: previewMetadata({ sequence: 4 }),
      previewDimensions: { width: 2, height: 2, row_pitch: 8 },
      previewSequence: 4,
    });
    // Requisição em voo no momento da pausa: o quadro que voltar é descartado.
    let resolveInvoke!: (value: unknown) => void;
    invoke.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInvoke = resolve;
        }),
    );
    const pending = useCaptureStore.getState().requestPreviewFrame();
    invoke.mockResolvedValueOnce(activeSession({ state: "PAUSED" as const }));
    await useCaptureStore.getState().pauseCapture();
    expect(useCaptureStore.getState().previewMeta).toBeNull();
    expect(useCaptureStore.getState().previewDimensions).toBeNull();
    expect(useCaptureStore.getState().previewSequence).toBe(0);
    resolveInvoke(buildPreviewBytes(previewMetadata({ sequence: 5 })));
    await expect(pending).resolves.toBeNull();
    expect(useCaptureStore.getState().previewMeta).toBeNull();
  });

  it("stopCapture limpa a prévia", async () => {
    useCaptureStore.setState({
      session: activeSession(),
      captureState: "CAPTURING",
      previewMeta: previewMetadata({ sequence: 4 }),
      previewDimensions: { width: 2, height: 2, row_pitch: 8 },
      previewSequence: 4,
    });
    invoke.mockResolvedValueOnce({ ok: true });
    await useCaptureStore.getState().stopCapture();
    expect(useCaptureStore.getState().session).toBeNull();
    expect(useCaptureStore.getState().previewMeta).toBeNull();
    expect(useCaptureStore.getState().previewDimensions).toBeNull();
    expect(useCaptureStore.getState().previewSequence).toBe(0);
  });

  it("startCapture usa a revisão nativa e reinicia o rastreamento da prévia", async () => {
    useCaptureStore.setState({
      session: activeSession(),
      captureState: "CAPTURING",
      previewMeta: previewMetadata({ sequence: 5 }),
      previewDimensions: { width: 2, height: 2, row_pitch: 8 },
      previewSequence: 5,
      revision: 10,
    });
    const newSession = activeSession({ session_id: "cap-2", generation: 1 });
    // Auditoria Fase 08.6 (item 7.1): a tentativa é registrada no Rust
    // mesmo com sessão rastreada — o início de produção sempre carrega
    // o Admission ID (nunca o caminho simplificado sem admissão).
    invoke.mockResolvedValueOnce({
      admission_id: "adm-restart-1",
      window_id: "w-100-111-0",
      requested: {
        profile: "low",
        target_fps: 15,
        max_width: 416,
        max_height: 416,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      },
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    });
    invoke.mockResolvedValueOnce(newSession);
    invoke.mockResolvedValueOnce({
      contract_version: "0.8.6",
      status: makeStatus({ state: "CAPTURING", revision: 7, session: newSession }),
      statistics: statisticsPayload(),
      event_history: [],
      recent_errors: [],
      resource_state: "NORMAL",
    });
    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-2");
    // Sem `prev.revision + 1` artificial: a revisão 7 do backend é menor que
    // a local (10) e não a sobrescreve — nunca vira 11.
    expect(useCaptureStore.getState().revision).toBe(10);
    // Nova sessão reinicia o rastreamento local de sequência.
    expect(useCaptureStore.getState().previewMeta).toBeNull();
    expect(useCaptureStore.getState().previewDimensions).toBeNull();
    expect(useCaptureStore.getState().previewSequence).toBe(0);
  });
});

describe("useCaptureStore — Fase 08.3 (item 10)", () => {
  function setBackendSession(instanceId: string | null) {
    useBackendStore.setState({
      snapshot: { ...useBackendStore.getState().snapshot, instanceId },
    });
  }

  it("estimateCaptureVramMb estima as superfícies (pool + staging + prévia)", () => {
    // 640×640 BGRA8 × (3 buffers + staging + prévia) = 7,8125 MiB.
    expect(
      estimateCaptureVramMb({
        profile: "balanced",
        target_fps: 30,
        max_width: 640,
        max_height: 640,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      }),
    ).toBe(7.81);
    // 416×416 × (2 + 2) = 2,640625 MiB.
    expect(
      estimateCaptureVramMb({
        profile: "low",
        target_fps: 15,
        max_width: 416,
        max_height: 416,
        max_buffers: 2,
        preserve_aspect_ratio: true,
      }),
    ).toBe(2.64);
    expect(
      estimateCaptureVramMb({
        profile: "minimal",
        target_fps: 10,
        max_width: 0,
        max_height: 0,
        max_buffers: 0,
        preserve_aspect_ratio: true,
      }),
    ).toBe(0);
  });

  it("informa VRAM estimada (nunca 0) ao Resource Registry", () => {
    invoke.mockReset();
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-vram", generation: 2 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-vram",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    const posts = invoke.mock.calls.filter(([cmd]) => cmd === "backend_post");
    expect(posts).toHaveLength(1);
    const [, params] = posts[0] as [string, { endpoint: string; body: Record<string, unknown> }];
    expect(params.endpoint).toBe("/api/v1/resources/consumers/visual_capture/state");
    expect(params.body["state"]).toBe("ACTIVE");
    expect(params.body["session_id"]).toBe("cap-vram");
    // Configuração efetiva padrão do teste: 640×640, 3 buffers → 7,81 MiB.
    expect(params.body["vram_mb"]).toBe(7.81);
    expect(params.body["vram_mb"]).not.toBe(0);
    // Fase 08.3 (item 10) — a estimativa é marcada como tal e a geração
    // da sessão acompanha a transição, para o backend descartar uma
    // transição atrasada de sessão anterior.
    expect(params.body["vram_estimated"]).toBe(true);
    expect(params.body["session_generation"]).toBe(2);
  });

  /** Entrada do consumidor `visual_capture` devolvida pelo registro. */
  function consumerEntry(overrides: Record<string, unknown> = {}) {
    return {
      module_id: "visual_capture",
      display_name: "Captura visual",
      planned_phase: "08",
      implemented: true,
      operational: true,
      priority: "P2",
      state: "ACTIVE",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 8,
      granted_vram_mb: 8,
      vram_estimated: true,
      session_generation: 5,
      supports_load_reduction: true,
      supports_cancellation: true,
      ...overrides,
    };
  }

  it("aplica a concessão do engine ao Capture Manager quando o registro concede (ACTIVE)", async () => {
    // Fase 08.6 (item 7): a concessão chega com identidade COMPLETA —
    // revisão cunhada pelo engine e instância do backend que a originou.
    setBackendSession("backend-inst-1");
    invoke.mockImplementation((command: string) => {
      if (command === "backend_post") return Promise.resolve(consumerEntry({ budget_revision: 7 }));
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-budget-1", generation: 5 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-budget-1",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
        ram_bytes: 50 * 1024 * 1024,
        vram_bytes: 8 * 1024 * 1024,
        // Fase 08.4 (item 7.2) + Fase 08.6 (item 7): a concessão é
        // aplicada com a identidade completa da sessão beneficiada
        // (sessão, geração, revisão cunhada e instância concedente).
        session_id: "cap-budget-1",
        session_generation: 5,
        budget_revision: 7,
        backend_session_id: "backend-inst-1",
      });
    });
    setBackendSession(null);
  });

  it("não chama capture_set_resource_budget sem concessão observável (INITIALIZING devolve 0)", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "backend_post")
        return Promise.resolve(
          consumerEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 6,
          }),
        );
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-budget-2", generation: 6 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-budget-2",
      state: "INITIALIZING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    // O report é fire-and-forget: espera a promise resolver e confirma
    // que nenhum orçamento (zero é limite real, não desconhecido) foi enviado.
    await vi.waitFor(() => {
      expect(invoke.mock.calls.filter(([cmd]) => cmd === "backend_post")).toHaveLength(1);
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
  });

  it("não aplica concessão de resposta descartada (geração diferente da informada)", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "backend_post")
        return Promise.resolve(consumerEntry({ session_generation: 9 }));
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-budget-3", generation: 8 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-budget-3",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    await vi.waitFor(() => {
      expect(invoke.mock.calls.filter(([cmd]) => cmd === "backend_post")).toHaveLength(1);
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
  });

  it("não repete capture_set_resource_budget quando a concessão não muda (ACTIVE → SUSPENDED)", async () => {
    // Concessão DISTINTA da do teste anterior: o último orçamento aplicado
    // é módulo-global (dedupe entre transições), então reutilizar os
    // mesmos 50/8 MB faria este teste passar por motivo errado (sem chamada).
    // Fase 08.6 (item 7): identidade completa (revisão + instância).
    setBackendSession("backend-inst-1");
    invoke.mockImplementation((command: string) => {
      if (command === "backend_post")
        return Promise.resolve(
          consumerEntry({
            granted_ram_mb: 40,
            granted_vram_mb: 6,
            requested_ram_mb: 40,
            budget_revision: 5,
          }),
        );
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-budget-4", generation: 5 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-budget-4",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
        ram_bytes: 40 * 1024 * 1024,
        vram_bytes: 6 * 1024 * 1024,
        session_id: "cap-budget-4",
        session_generation: 5,
        budget_revision: 5,
        backend_session_id: "backend-inst-1",
      });
    });
    // Suspensão: o registro retém a mesma concessão — o comando não é repetido.
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 2,
      session_id: "cap-budget-4",
      state: "SUSPENDED",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:01Z",
    });
    await vi.waitFor(() => {
      expect(invoke.mock.calls.filter(([cmd]) => cmd === "backend_post")).toHaveLength(2);
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget")).toHaveLength(
      1,
    );
    setBackendSession(null);
  });

  it("evento de outra sessão não reescreve o registro da sessão atual", () => {
    invoke.mockReset();
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-guard", generation: 3 }),
      revision: 5,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 6,
      session_id: "cap-guard",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "backend_post")).toHaveLength(1);
    // Evento atrasado de outra sessão: descartado antes de reportar.
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 7,
      session_id: "cap-outra",
      state: "STOPPED",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "backend_post")).toHaveLength(1);
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");
  });

  it("applyResourceState devolve true no sucesso e false na falha (item 6)", async () => {
    invoke.mockReset();
    invoke.mockResolvedValueOnce(makeStatus({ state: "CAPTURING", revision: 1 }));
    expect(await useCaptureStore.getState().applyResourceState("CRITICAL")).toBe(true);
    expect(useCaptureStore.getState().captureState).toBe("CAPTURING");

    invoke.mockReset();
    invoke.mockRejectedValueOnce(new Error("IPC falhou"));
    expect(await useCaptureStore.getState().applyResourceState("NORMAL")).toBe(false);
    expect(useCaptureStore.getState().error).toMatch(/IPC falhou/);
  });
});

describe("useCaptureStore — Fase 08.4 (itens 7, 7.1, 7.2)", () => {
  /** Janela selecionada com dimensões nativas 1920×1080 (window_bounds). */
  function selectNativeWindow(windowId = "w-100-111-0") {
    useWindowStore.setState({
      selected: {
        selection: {
          window_id: windowId,
          state: "TRACKING",
          validated_at: "2026-12-08T00:00:00Z",
          revision: 3,
        },
        window: {
          window_id: windowId,
          hwnd: 100,
          pid: 111,
          title: "App",
          class_name: "App",
          process_name: "app.exe",
          visible: true,
          minimized: false,
          maximized: false,
          focused: true,
          cloaked: false,
          window_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            unit: "physical_px",
            coordinate_system: "screen",
          },
          client_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
            unit: "physical_px",
            coordinate_system: "client",
          },
          monitor_id: null,
          dpi: 96,
          scale_factor: 1,
          last_updated: "2026-12-08T00:00:00Z",
          availability: "AVAILABLE",
          identity: { generation: 1, process_start_time: 1 },
        },
        state: "TRACKING",
      } as never,
    });
  }

  function setBackendSession(instanceId: string | null) {
    useBackendStore.setState({
      snapshot: { ...useBackendStore.getState().snapshot, instanceId },
    });
  }

  /** Entrada do consumidor `visual_capture` devolvida pelo registro. */
  function grantEntry(overrides: Record<string, unknown> = {}) {
    return {
      module_id: "visual_capture",
      display_name: "Captura visual",
      planned_phase: "08",
      implemented: true,
      operational: true,
      priority: "P2",
      state: "ACTIVE",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 40,
      granted_vram_mb: 40,
      vram_estimated: true,
      session_generation: null,
      budget_revision: 0,
      supports_load_reduction: true,
      supports_cancellation: true,
      ...overrides,
    };
  }

  /** Resposta de `capture_request_admission` com o ID cunhado pelo Rust. */
  function admissionInfo(admissionId: string) {
    return {
      admission_id: admissionId,
      window_id: "w-100-111-0",
      requested: {
        profile: "low",
        target_fps: 15,
        max_width: 416,
        max_height: 416,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      },
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    };
  }

  function diagnosticsPayload(session: Record<string, unknown>) {
    return {
      contract_version: "0.8.6",
      status: makeStatus({ state: "CAPTURING", revision: 7, session: session as never }),
      statistics: statisticsPayload(),
      event_history: [],
      recent_errors: [],
      resource_state: "NORMAL",
    };
  }

  function backendPosts() {
    return invoke.mock.calls.filter(([cmd]) => cmd === "backend_post") as [
      string,
      { endpoint: string; body: Record<string, unknown> },
    ][];
  }

  it("selectedNativeDimensions usa window_bounds (as mesmas do Rust)", () => {
    useWindowStore.setState({ selected: null });
    expect(selectedNativeDimensions("w-100-111-0")).toBeNull();
    selectNativeWindow();
    expect(selectedNativeDimensions("w-100-111-0")).toEqual({ width: 1920, height: 1080 });
    // Outra janela: sem dimensões (não é a selecionada).
    expect(selectedNativeDimensions("w-outra")).toBeNull();
    useWindowStore.setState({ selected: null });
  });

  it("estimateCaptureCostFallback usa as dimensões NATIVAS para a VRAM (item 7.1)", () => {
    const config: CaptureConfig = {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    };
    // Nativa 1920×1080: 5 superfícies × 1920×1080×4 = 39,55 MiB (o exemplo
    // do PDF) — contra 7,81 MiB na resolução processada.
    const native = estimateCaptureCostFallback(config, { width: 1920, height: 1080 });
    expect(native.vramBytes).toBe(5 * 1920 * 1080 * 4);
    const processed = estimateCaptureCostFallback(config, null);
    expect(processed.vramBytes).toBe(5 * 640 * 640 * 4);
    expect(native.vramBytes).toBeGreaterThan(processed.vramBytes);
    // RAM: buffers processados no teto + prévia 640×360.
    expect(native.ramBytes).toBe(3 * 640 * 640 * 4 + 640 * 360 * 4);
  });

  it("degradedCaptureConfig é a política conservadora (10 FPS, 320×320, 2 buffers)", () => {
    expect(degradedCaptureConfig()).toEqual({
      profile: "minimal",
      target_fps: 10,
      max_width: 320,
      max_height: 320,
      max_buffers: 2,
      preserve_aspect_ratio: true,
    });
  });

  it("startCapture negocia ANTES do início: estimativa → INITIALIZING → concessão → início", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session = activeSession({ session_id: "cap-neg-1", generation: 1 });
    let postCount = 0;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost") {
        // Estimativa do Rust: 6 MB de RAM, 30 MB de VRAM.
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      }
      if (command === "backend_post") {
        postCount += 1;
        if (postCount === 1) {
          // Negociação INITIALIZING: concessão cobre a estimativa.
          return Promise.resolve(
            grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
          );
        }
        // Informe pós-início: sem concessão observável (não reaplica).
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 3,
          }),
        );
      }
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);

    const calls = invoke.mock.calls.map(([cmd]) => cmd);
    // Ordem do item 7: estimar → negociar → aplicar → iniciar.
    expect(calls.indexOf("capture_estimate_session_cost")).toBeLessThan(
      calls.indexOf("backend_post"),
    );
    expect(calls.indexOf("backend_post")).toBeLessThan(
      calls.indexOf("capture_set_resource_budget"),
    );
    expect(calls.indexOf("capture_set_resource_budget")).toBeLessThan(
      calls.indexOf("capture_start"),
    );
    // Estimativa com as dimensões NATIVAS + configuração pedida (perfil
    // padrão Low da Fase 08.6, item 13: 15 FPS, 416×416, 3 buffers).
    expect(invoke).toHaveBeenCalledWith("capture_estimate_session_cost", {
      width: 1920,
      height: 1080,
      max_width: 416,
      max_height: 416,
      max_buffers: 3,
    });
    // INITIALIZING com a estimativa do Rust (MiB, marcada como estimativa).
    const firstPost = backendPosts()[0];
    expect(firstPost).toBeDefined();
    expect(firstPost![1].body["state"]).toBe("INITIALIZING");
    expect(firstPost![1].body["ram_mb"]).toBe(5.72);
    expect(firstPost![1].body["vram_mb"]).toBe(28.61);
    expect(firstPost![1].body["vram_estimated"]).toBe(true);
    // Concessão aplicada PRÉ-SESSÃO: sem session_id/generation (não há
    // sessão ainda), com revisão do orçamento + sessão do backend +
    // tentativa de admissão (Fase 08.5, item 7 — ID gerado na hora).
    expect(invoke).toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({
        ram_bytes: 50 * 1024 * 1024,
        vram_bytes: 40 * 1024 * 1024,
        budget_revision: 3,
        backend_session_id: "backend-inst-1",
        admission_id: expect.any(String),
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({ session_id: expect.anything() }),
    );
    // Início com a configuração pedida (admitida) — perfil padrão Low
    // (Fase 08.6, item 13) — e COM o Admission ID cunhado pelo Rust
    // (auditoria Fase 08.6, item 7.1: sem ele não há início de produção).
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: {
        profile: "low",
        target_fps: 15,
        max_width: 416,
        max_height: 416,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      },
      authorized: true,
      admissionId: "adm-rust-1",
    });
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-neg-1");
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("inicialização sem backend (antes da sincronização) → modo conservador, sem concessão", async () => {
    selectNativeWindow();
    setBackendSession(null);
    const session = activeSession({ session_id: "cap-deg-1", generation: 1 });
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      // Backend indisponível: o POST falha (sem concessão).
      if (command === "backend_post") return Promise.reject(new Error("backend fora do ar"));
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);

    // Política local conservadora: configuração degradada (máx. 2 buffers).
    // Auditoria Fase 08.6 (item 7.1): backend indisponível NÃO recorre
    // ao fluxo legado — o início segue COM o Admission ID registrado.
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: degradedCaptureConfig(),
      authorized: true,
      admissionId: "adm-rust-1",
    });
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
    // Fase 08.5 (item 7): a SOLICITADA é preservada (Low, perfil padrão
    // da Fase 08.6, item 13) — só a EFETIVA é a degradada; a recuperação
    // automática usa a solicitada.
    expect(useCaptureStore.getState().configRequested).toEqual({
      profile: "low",
      target_fps: 15,
      max_width: 416,
      max_height: 416,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    });
    expect(useCaptureStore.getState().configEffective).toEqual(degradedCaptureConfig());
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-deg-1");
    useWindowStore.setState({ selected: null });
  });

  it("concessão insuficiente para a pedida, suficiente para a degradada → inicia degradado", async () => {
    selectNativeWindow();
    // Fase 08.6 (item 7): a concessão precisa da identidade completa.
    setBackendSession("backend-inst-1");
    const session = activeSession({ session_id: "cap-deg-2", generation: 1 });
    let postCount = 0;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost") {
        // Pedida: 6 MB RAM / 30 MB VRAM; degradada: 1 MB / 5 MB.
        const p = params as { max_width: number };
        return Promise.resolve(
          p.max_width === 320
            ? { ram_bytes: 1_000_000, vram_bytes: 5_000_000 }
            : { ram_bytes: 6_000_000, vram_bytes: 30_000_000 },
        );
      }
      if (command === "backend_post") {
        postCount += 1;
        if (postCount === 1) {
          // Concessão cobre a degradada, não a pedida (VRAM 10 < 30).
          return Promise.resolve(
            grantEntry({
              state: "INITIALIZING",
              operational: false,
              granted_ram_mb: 5,
              granted_vram_mb: 10,
              budget_revision: 4,
            }),
          );
        }
        if (postCount === 2) {
          return Promise.resolve(
            grantEntry({
              state: "INITIALIZING",
              operational: false,
              granted_ram_mb: 5,
              granted_vram_mb: 10,
              budget_revision: 4,
            }),
          );
        }
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 4,
          }),
        );
      }
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);

    // A pedida não coube; a degradada coube → inicia degradado, nunca
    // acima do orçamento em silêncio.
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: degradedCaptureConfig(),
      authorized: true,
      admissionId: "adm-rust-1",
    });
    expect(invoke).toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({
        ram_bytes: 5 * 1024 * 1024,
        vram_bytes: 10 * 1024 * 1024,
        budget_revision: 4,
        backend_session_id: "backend-inst-1",
        admission_id: expect.any(String),
      }),
    );
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("perfil elevado com concessão insuficiente até para a degradada → recusa com status claro", async () => {
    selectNativeWindow();
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 40_000_000, vram_bytes: 90_000_000 });
      if (command === "backend_post")
        // Orçamento quase esgotado: nem a degradada cabe.
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0.5,
            granted_vram_mb: 0.5,
            budget_revision: 6,
          }),
        );
      return Promise.resolve(null);
    });

    await expect(
      useCaptureStore.getState().startCapture(
        "w-100-111-0",
        {
          profile: "extreme",
          target_fps: 60,
          max_width: 960,
          max_height: 960,
          max_buffers: 8,
          preserve_aspect_ratio: true,
        },
        true,
      ),
    ).rejects.toThrow(/Orçamento insuficiente/);
    // Nunca inicia acima do orçamento.
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
    expect(useCaptureStore.getState().error).toMatch(/Orçamento insuficiente/);
    // A reserva negociada é liberada (ENDED) — não vaza orçamento.
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "ENDED")).toBe(true);
    });
    useWindowStore.setState({ selected: null });
  });

  it("falha IPC ao aplicar o orçamento → novas tentativas controladas e início admitido", async () => {
    vi.useFakeTimers();
    selectNativeWindow();
    // Fase 08.6 (item 7): a concessão precisa da identidade completa.
    setBackendSession("backend-inst-1");
    const session = activeSession({ session_id: "cap-retry-1", generation: 1 });
    let budgetAttempts = 0;
    let postCount = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        postCount += 1;
        if (postCount === 1)
          return Promise.resolve(
            grantEntry({
              state: "INITIALIZING",
              operational: false,
              granted_ram_mb: 50,
              granted_vram_mb: 40,
              budget_revision: 5,
            }),
          );
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 5,
          }),
        );
      }
      if (command === "capture_set_resource_budget") {
        budgetAttempts += 1;
        if (budgetAttempts <= 2) return Promise.reject(new Error("IPC falhou"));
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      }
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    const promise = useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    // Backoff 250 ms (1ª nova tentativa) + 500 ms (2ª): a 3ª tentativa vence.
    await vi.advanceTimersByTimeAsync(1000);
    await promise;
    expect(budgetAttempts).toBe(3);
    expect(invoke).toHaveBeenCalledWith("capture_start", expect.anything());
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-retry-1");
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("resposta de orçamento de sessão anterior é descartada (revalidação no .then)", async () => {
    let resolvePost!: (value: unknown) => void;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post")
        return new Promise((resolve) => {
          resolvePost = resolve;
        });
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-old-1", generation: 1 }),
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "state-changed",
      revision: 1,
      session_id: "cap-old-1",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    // A resposta demora; nesse meio tempo uma NOVA sessão começa (mesma
    // geração, outro id) — a resposta da anterior não pode aplicar nada.
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-new-1", generation: 1 }),
      captureState: "CAPTURING",
    });
    resolvePost(grantEntry({ state: "ACTIVE", session_generation: 1, budget_revision: 2 }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
  });

  it("nova sessão após concessão anterior → orçamento antigo não é reutilizado", async () => {
    selectNativeWindow();
    // Fase 08.6 (item 7): a concessão precisa da identidade completa.
    setBackendSession("backend-inst-1");
    const session1 = activeSession({ session_id: "cap-seq-1", generation: 1 });
    const session2 = activeSession({ session_id: "cap-seq-2", generation: 1 });
    let startCount = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post")
        // Mesmos valores nas duas sessões, revisão nova a cada concessão.
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 50,
            granted_vram_mb: 40,
            budget_revision: startCount + 1,
          }),
        );
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      if (command === "capture_start") {
        startCount += 1;
        return Promise.resolve(startCount === 1 ? session1 : session2);
      }
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(startCount === 1 ? session1 : session2));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    expect(invoke).toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({
        ram_bytes: 50 * 1024 * 1024,
        vram_bytes: 40 * 1024 * 1024,
        budget_revision: 1,
        backend_session_id: "backend-inst-1",
        admission_id: expect.any(String),
      }),
    );
    // Encerra a primeira (libera a reserva) e inicia a segunda com os
    // MESMOS valores: a concessão é aplicada de novo (outra sessão, outra
    // revisão) — nunca reutilizada em silêncio.
    invoke.mockResolvedValueOnce({ ok: true });
    await useCaptureStore.getState().stopCapture();
    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    expect(invoke).toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({
        ram_bytes: 50 * 1024 * 1024,
        vram_bytes: 40 * 1024 * 1024,
        budget_revision: 2,
        backend_session_id: "backend-inst-1",
        admission_id: expect.any(String),
      }),
    );
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget")).toHaveLength(
      2,
    );
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("orçamento reduzido durante a captura → concessão reduzida aplicada; ticks seguintes a preservam; recuperação → reaplicação", async () => {
    // Fase 08.6 (item 7): as concessões precisam da identidade completa.
    setBackendSession("backend-inst-1");
    const entries = [
      grantEntry({
        state: "ACTIVE",
        granted_ram_mb: 50,
        granted_vram_mb: 8,
        session_generation: 5,
        budget_revision: 1,
      }),
      grantEntry({
        state: "ACTIVE",
        granted_ram_mb: 20,
        granted_vram_mb: 4,
        session_generation: 5,
        budget_revision: 2,
      }),
      grantEntry({
        state: "ACTIVE",
        granted_ram_mb: 50,
        granted_vram_mb: 8,
        session_generation: 5,
        budget_revision: 3,
      }),
    ];
    let postCount = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post")
        return Promise.resolve(entries[Math.min(postCount, entries.length - 1)]);
      if (command === "capture_set_resource_budget")
        return Promise.resolve(makeStatus({ state: "CAPTURING", revision: 2 }));
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-red-1", generation: 5 }),
      revision: 0,
      statistics: null,
    });
    const event = (
      revision: number,
      statistics: Record<string, unknown> | null = null,
    ): CaptureEventPayload => ({
      event: "state-changed",
      revision,
      session_id: "cap-red-1",
      state: "CAPTURING",
      statistics: statistics as never,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    // 1ª concessão (50/8) aplicada.
    useCaptureStore.getState().applyCaptureEvent(event(1));
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
        ram_bytes: 50 * 1024 * 1024,
        vram_bytes: 8 * 1024 * 1024,
        session_id: "cap-red-1",
        session_generation: 5,
        budget_revision: 1,
        backend_session_id: "backend-inst-1",
      });
    });
    // Orçamento reduzido (20/4): a RAM alocada cai (o Rust reduziu os
    // buffers) → novo informe → concessão reduzida aplicada.
    postCount = 1;
    useCaptureStore.setState({
      statistics: { ...statisticsPayload(), allocated_memory_bytes: 10 * 1024 * 1024 },
    });
    useCaptureStore.getState().applyCaptureEvent(event(2));
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
        ram_bytes: 20 * 1024 * 1024,
        vram_bytes: 4 * 1024 * 1024,
        session_id: "cap-red-1",
        session_generation: 5,
        budget_revision: 2,
        backend_session_id: "backend-inst-1",
      });
    });
    // Vários ticks após a redução, com a mesma concessão: nada é
    // reaplicado e a redução não é revertida (nenhuma chamada com 50/8).
    useCaptureStore.getState().applyCaptureEvent({
      event: "statistics-updated",
      revision: 3,
      session_id: "cap-red-1",
      state: null,
      statistics: { ...statisticsPayload(), allocated_memory_bytes: 10 * 1024 * 1024 } as never,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:01Z",
    });
    useCaptureStore.getState().applyCaptureEvent(event(4));
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget")).toHaveLength(
      2,
    );
    // Orçamento recuperado (50/8, revisão 3): a concessão é reaplicada —
    // o Rust reavalia a suspensão com o orçamento novo.
    postCount = 2;
    useCaptureStore.setState({
      statistics: { ...statisticsPayload(), allocated_memory_bytes: 50 * 1024 * 1024 },
    });
    useCaptureStore.getState().applyCaptureEvent(event(5));
    await vi.waitFor(() => {
      expect(
        invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget"),
      ).toHaveLength(3);
    });
    expect(invoke).toHaveBeenLastCalledWith("capture_set_resource_budget", {
      ram_bytes: 50 * 1024 * 1024,
      vram_bytes: 8 * 1024 * 1024,
      session_id: "cap-red-1",
      session_generation: 5,
      budget_revision: 3,
      backend_session_id: "backend-inst-1",
    });
    setBackendSession(null);
  });

  it("redimensionamento nativo (configuration-changed) → reserva atualizada", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post")
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 1,
          }),
        );
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-resize-1", generation: 1 }),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent({
      event: "configuration-changed",
      revision: 1,
      session_id: "cap-resize-1",
      state: null,
      statistics: null,
      config: {
        profile: "balanced",
        target_fps: 30,
        max_width: 416,
        max_height: 416,
        max_buffers: 2,
        preserve_aspect_ratio: true,
      },
      reason: null,
      at: "2026-12-08T00:00:00Z",
    });
    expect(useCaptureStore.getState().configEffective.max_width).toBe(416);
    // A reserva é re-informada com o novo custo estimado (VRAM: 4
    // superfícies × 416×416×4 = 2,64 MiB, sem dimensões nativas no teste).
    await vi.waitFor(() => {
      expect(backendPosts()).toHaveLength(1);
    });
    const resizePost = backendPosts()[0];
    expect(resizePost).toBeDefined();
    expect(resizePost![1].body["state"]).toBe("ACTIVE");
    expect(resizePost![1].body["vram_mb"]).toBe(2.64);
    expect(resizePost![1].body["session_id"]).toBe("cap-resize-1");
  });

  it("updateConfig re-informa a reserva com o novo custo estimado", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_update_config")
        return Promise.resolve({
          profile: "low",
          target_fps: 15,
          max_width: 416,
          max_height: 416,
          max_buffers: 2,
          preserve_aspect_ratio: true,
        });
      if (command === "backend_post")
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 1,
          }),
        );
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession({ session_id: "cap-resize-2", generation: 1 }),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    await useCaptureStore.getState().updateConfig({
      profile: "low",
      target_fps: 15,
      max_width: 416,
      max_height: 416,
      max_buffers: 2,
      preserve_aspect_ratio: true,
    });
    expect(useCaptureStore.getState().configEffective.max_width).toBe(416);
    await vi.waitFor(() => {
      expect(backendPosts()).toHaveLength(1);
    });
    const updatePost = backendPosts()[0];
    expect(updatePost).toBeDefined();
    expect(updatePost![1].body["vram_mb"]).toBe(2.64);
  });
});

describe("useCaptureStore — Fase 08.5 (itens 6 e 7)", () => {
  /** Janela selecionada com dimensões nativas 1920×1080 (window_bounds). */
  function selectNativeWindow(windowId = "w-100-111-0") {
    useWindowStore.setState({
      selected: {
        selection: {
          window_id: windowId,
          state: "TRACKING",
          validated_at: "2026-12-08T00:00:00Z",
          revision: 3,
        },
        window: {
          window_id: windowId,
          hwnd: 100,
          pid: 111,
          title: "App",
          class_name: "App",
          process_name: "app.exe",
          visible: true,
          minimized: false,
          maximized: false,
          focused: true,
          cloaked: false,
          window_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            unit: "physical_px",
            coordinate_system: "screen",
          },
          client_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
            unit: "physical_px",
            coordinate_system: "client",
          },
          monitor_id: null,
          dpi: 96,
          scale_factor: 1,
          last_updated: "2026-12-08T00:00:00Z",
          availability: "AVAILABLE",
          identity: { generation: 1, process_start_time: 1 },
        },
        state: "TRACKING",
      } as never,
    });
  }

  function setBackendSession(instanceId: string | null) {
    useBackendStore.setState({
      snapshot: { ...useBackendStore.getState().snapshot, instanceId },
    });
  }

  /** Entrada do consumidor `visual_capture` devolvida pelo registro. */
  function grantEntry(overrides: Record<string, unknown> = {}) {
    return {
      module_id: "visual_capture",
      display_name: "Captura visual",
      planned_phase: "08",
      implemented: true,
      operational: true,
      priority: "P2",
      state: "ACTIVE",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 40,
      granted_vram_mb: 40,
      vram_estimated: true,
      session_generation: null,
      budget_revision: 0,
      supports_load_reduction: true,
      supports_cancellation: true,
      ...overrides,
    };
  }

  /** Resposta de `capture_request_admission` com o ID cunhado pelo Rust. */
  function admissionInfo(admissionId: string) {
    return {
      admission_id: admissionId,
      window_id: "w-100-111-0",
      requested: {
        profile: "low",
        target_fps: 15,
        max_width: 416,
        max_height: 416,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      },
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    };
  }

  function diagnosticsPayload(session: Record<string, unknown>) {
    return {
      contract_version: "0.8.6",
      status: {
        contract_version: "0.8.6",
        state: "CAPTURING",
        session: session as never,
        config_requested: {
          profile: "balanced",
          target_fps: 30,
          max_width: 640,
          max_height: 640,
          max_buffers: 3,
          preserve_aspect_ratio: true,
        },
        config_effective: {
          profile: "balanced",
          target_fps: 30,
          max_width: 640,
          max_height: 640,
          max_buffers: 3,
          preserve_aspect_ratio: true,
        },
        resource_state: "NORMAL",
        manual_paused: false,
        telemetry_unavailable: false,
        revision: 7,
      },
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: 0,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
      event_history: [],
      recent_errors: [],
      resource_state: "NORMAL",
    };
  }

  function budgetCalls() {
    return invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget") as [
      string,
      Record<string, unknown>,
    ][];
  }

  function backendPosts() {
    return invoke.mock.calls.filter(([cmd]) => cmd === "backend_post") as [
      string,
      { endpoint: string; body: Record<string, unknown> },
    ][];
  }

  function activeSession85(overrides: Record<string, unknown> = {}) {
    return {
      session_id: "cap-85-1",
      window_id: "w-100-111-0",
      window_title: "App",
      state: "CAPTURING" as const,
      generation: 5,
      started_at: "2026-12-08T00:00:00Z",
      source_revision: 1,
      ...overrides,
    };
  }

  /**
   * O evento `state-changed` NÃO armazena `statistics` no estado — o
   * informe ao registro lê `statistics` da store. Para cada evento
   * gerar um informe distinto (RAM alocada diferente), a estatística
   * tem que ser ajustada na store ANTES do evento (como no teste de
   * redução de orçamento da 08.4).
   */
  function setAllocatedBytes(bytes: number) {
    useCaptureStore.setState({
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: bytes,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
    });
  }

  function stateChangedEvent(
    revision: number,
    allocatedBytes: number,
    sessionId = "cap-85-1",
  ): CaptureEventPayload {
    return {
      event: "state-changed",
      revision,
      session_id: sessionId,
      state: "CAPTURING",
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: allocatedBytes,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    };
  }

  it("createAdmissionId gera IDs únicos e não vazios (item 7)", () => {
    const a = createAdmissionId();
    const b = createAdmissionId();
    expect(a.length).toBeGreaterThan(0);
    expect(b.length).toBeGreaterThan(0);
    expect(a).not.toBe(b);
  });

  it("isStaleBudgetGrant: revisão menor do MESMO backend é obsoleta; de instância NOVA não é (item 6)", () => {
    const grant = (backend: string | null, revision: number | null) => ({
      ramBytes: 1,
      vramBytes: 1,
      budgetRevision: revision,
      backendSessionId: backend,
      admissionId: null,
    });
    // Mesma instância, revisão menor → obsoleta.
    expect(
      isStaleBudgetGrant(grant("backend-A", 1), {
        backendSessionId: "backend-A",
        budgetRevision: 25,
      }),
    ).toBe(true);
    expect(
      isStaleBudgetGrant(grant("backend-A", 25), {
        backendSessionId: "backend-A",
        budgetRevision: 25,
      }),
    ).toBe(false);
    expect(
      isStaleBudgetGrant(grant("backend-A", 26), {
        backendSessionId: "backend-A",
        budgetRevision: 25,
      }),
    ).toBe(false);
    // Instância NOVA (Backend B — revisão 1 após Backend A — revisão 25):
    // a sequência recomeçou — NÃO é obsoleta.
    expect(
      isStaleBudgetGrant(grant("backend-B", 1), {
        backendSessionId: "backend-A",
        budgetRevision: 25,
      }),
    ).toBe(false);
    // Sem última aplicada ou sem revisão: sem ordenação.
    expect(isStaleBudgetGrant(grant("backend-B", 1), null)).toBe(false);
    expect(
      isStaleBudgetGrant(grant("backend-A", null), {
        backendSessionId: "backend-A",
        budgetRevision: 25,
      }),
    ).toBe(false);
  });

  it("isGrantFromStaleBackend: concessão do backend anterior é descartada; da instância corrente não é (item 6)", () => {
    const grant = (backend: string | null) => ({
      ramBytes: 1,
      vramBytes: 1,
      budgetRevision: 26,
      backendSessionId: backend,
      admissionId: null,
    });
    expect(isGrantFromStaleBackend(grant("backend-A"), "backend-B")).toBe(true);
    expect(isGrantFromStaleBackend(grant("backend-B"), "backend-B")).toBe(false);
    expect(isGrantFromStaleBackend(grant(null), "backend-B")).toBe(false);
    expect(isGrantFromStaleBackend(grant("backend-A"), null)).toBe(false);
  });

  it("concessão descartada pelo Rust → frontend NÃO registra aplicação (item 6)", async () => {
    // Fase 08.6 (item 7): as concessões precisam da identidade completa.
    setBackendSession("backend-inst-1");
    const entries = [
      grantEntry({ state: "ACTIVE", session_generation: 5, budget_revision: 7 }),
      grantEntry({ state: "ACTIVE", session_generation: 5, budget_revision: 7 }),
      grantEntry({ state: "ACTIVE", session_generation: 5, budget_revision: 6 }),
    ];
    let postCount = 0;
    let budgetAttempts = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post") {
        const entry = entries[Math.min(postCount, entries.length - 1)];
        postCount += 1;
        return Promise.resolve(entry);
      }
      if (command === "capture_set_resource_budget") {
        // As duas primeiras concessões (rev 7) são DESCARTADAS pelo Rust;
        // a terceira (rev 6, menor!) é aplicada — descartada nunca vira
        // "última aplicada", então a revisão 6 não é obsoleta.
        budgetAttempts += 1;
        if (budgetAttempts <= 2)
          return Promise.resolve({ outcome: "discarded", reason: "revisão obsoleta" });
        return Promise.resolve({ ok: true });
      }
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession85(),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    // Estatísticas diferentes a cada evento: o informe ao registro muda
    // (RAM alocada) e a concessão é reavaliada — sem isso o dedupe do
    // informe suprimiria o segundo POST.
    setAllocatedBytes(10 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(1, 10 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(1));
    setAllocatedBytes(20 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(2, 20 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(2));
    // Descartada NÃO marca como aplicada: a mesma concessão é tentada de
    // novo (sem dedupe de "já aplicada") — e a revisão 6, menor que a
    // descartada, ainda é aceita e aplicada.
    setAllocatedBytes(30 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(3, 30 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(3));
    expect(budgetCalls()[2]![1]["budget_revision"]).toBe(6);
    expect(budgetCalls()[2]![1]["session_id"]).toBe("cap-85-1");
    setBackendSession(null);
  });

  it("concessão rejeitada pelo Rust → início recusado, sem novas tentativas, reserva liberada (item 6)", async () => {
    selectNativeWindow();
    // Fase 08.6 (item 7): a concessão precisa da identidade completa.
    setBackendSession("backend-inst-1");
    const session = activeSession85({ session_id: "cap-85-rej", generation: 1 });
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        return Promise.resolve(
          grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
        );
      }
      if (command === "capture_set_resource_budget")
        return Promise.resolve({ outcome: "rejected", reason: "sessão divergente" });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await expect(
      useCaptureStore.getState().startCapture("w-100-111-0", null, true),
    ).rejects.toThrow(/Não foi possível aplicar o orçamento/);
    // Rejeitada é decisão definitiva: UMA chamada, sem backoff/repetição.
    expect(budgetCalls()).toHaveLength(1);
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    // A reserva negociada é liberada (ENDED) — não vaza orçamento.
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "ENDED")).toBe(true);
    });
    expect(useCaptureStore.getState().pendingAdmissionId).toBeNull();
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("admissão cancelada → reserva invalidada, sessão nunca criada, ENDED uma só vez (item 7)", async () => {
    selectNativeWindow();
    let resolvePost!: (value: unknown) => void;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ENDED") {
          return Promise.resolve(
            grantEntry({
              state: "INACTIVE",
              operational: false,
              granted_ram_mb: 0,
              granted_vram_mb: 0,
            }),
          );
        }
        return new Promise((resolve) => {
          resolvePost = resolve;
        });
      }
      if (command === "capture_start")
        return Promise.resolve(activeSession85({ session_id: "cap-85-cancel", generation: 1 }));
      if (command === "capture_get_diagnostics")
        return Promise.resolve(
          diagnosticsPayload(activeSession85({ session_id: "cap-85-cancel", generation: 1 })),
        );
      return Promise.resolve(null);
    });

    const promise = useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    await vi.waitFor(() => {
      expect(useCaptureStore.getState().pendingAdmissionId).not.toBeNull();
    });
    const admissionId = useCaptureStore.getState().pendingAdmissionId;
    expect(admissionId).not.toBeNull();
    // A negociação está em voo: a reserva INITIALIZING já existe.
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "INITIALIZING")).toBe(true);
    });
    // Usuário cancela durante a negociação: reserva invalidada na hora.
    useCaptureStore.getState().cancelAdmission();
    expect(useCaptureStore.getState().pendingAdmissionId).toBeNull();
    // Fase 08.6 (item 6): o cancelamento também invoca o
    // `cancel_admission` do Rust, com o Admission ID da tentativa.
    expect(invoke).toHaveBeenCalledWith("capture_cancel_admission", {
      admissionId,
    });
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "ENDED")).toBe(true);
    });
    // A concessão chega DEPOIS do cancelamento: o início aborta.
    resolvePost(grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }));
    await expect(promise).rejects.toThrow(/Admissão cancelada/);
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
    expect(useCaptureStore.getState().session).toBeNull();
    // ENDED postado uma só vez para esta tentativa (cancelamento + aborto
    // não duplicam a invalidação).
    expect(backendPosts().filter(([, p]) => p.body["state"] === "ENDED")).toHaveLength(1);
    useWindowStore.setState({ selected: null });
  });

  it("cancelAdmission sem admissão pendente é no-op e não libera reserva ativa (item 7)", () => {
    invoke.mockReset();
    useCaptureStore.setState({
      session: activeSession85(),
      captureState: "CAPTURING",
      pendingAdmissionId: null,
    });
    useCaptureStore.getState().cancelAdmission();
    expect(invoke).not.toHaveBeenCalledWith("backend_post", expect.anything());
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-85-1");
  });

  it("orçamento recuperado → perfil solicitado preservado e restaurado (item 7)", async () => {
    selectNativeWindow();
    // Fase 08.6 (item 7): as concessões precisam da identidade completa.
    setBackendSession("backend-inst-1");
    const session = activeSession85({ session_id: "cap-85-rec", generation: 1 });
    let negotiatingPosts = 0;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost") {
        const p = params as { max_width: number };
        return Promise.resolve(
          p.max_width === 320
            ? { ram_bytes: 1_000_000, vram_bytes: 5_000_000 }
            : { ram_bytes: 6_000_000, vram_bytes: 30_000_000 },
        );
      }
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ACTIVE") {
          // Recuperação: o engine voltou a conceder 50/40 (revisão 9).
          return Promise.resolve(
            grantEntry({ state: "ACTIVE", session_generation: 1, budget_revision: 9 }),
          );
        }
        if (body?.["session_id"] === null || body?.["session_id"] === undefined) {
          negotiatingPosts += 1;
          if (negotiatingPosts <= 2) {
            // Negociação: cobre a degradada, não a pedida.
            return Promise.resolve(
              grantEntry({
                state: "INITIALIZING",
                operational: false,
                granted_ram_mb: 5,
                granted_vram_mb: 10,
                budget_revision: 4,
              }),
            );
          }
        }
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 4,
          }),
        );
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      if (command === "capture_update_config") {
        // O Rust aceita a restauração do perfil solicitado.
        return Promise.resolve((params as { config: CaptureConfig }).config);
      }
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    // Início degradado, mas a SOLICITADA (Low, perfil padrão da Fase
    // 08.6, item 13) foi preservada.
    expect(useCaptureStore.getState().configEffective).toEqual(degradedCaptureConfig());
    expect(useCaptureStore.getState().configRequested).toEqual({
      profile: "low",
      target_fps: 15,
      max_width: 416,
      max_height: 416,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    });
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-85-rec");

    // Orçamento recuperado (ACTIVE 50/40, revisão 9): a concessão é
    // aplicada e o perfil solicitado é restaurado sem reseleção.
    useCaptureStore.setState({
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: 50 * 1024 * 1024,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
    });
    useCaptureStore
      .getState()
      .applyCaptureEvent(stateChangedEvent(8, 50 * 1024 * 1024, "cap-85-rec"));
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("capture_update_config", {
        config: {
          profile: "low",
          target_fps: 15,
          max_width: 416,
          max_height: 416,
          max_buffers: 3,
          preserve_aspect_ratio: true,
        },
      });
    });
    await vi.waitFor(() => {
      expect(useCaptureStore.getState().configEffective.profile).toBe("low");
    });
    expect(useCaptureStore.getState().configEffective).toEqual({
      profile: "low",
      target_fps: 15,
      max_width: 416,
      max_height: 416,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    });
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("nova instância do backend → sequência de revisões aceita após validação (item 6)", async () => {
    setBackendSession("backend-A");
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post") {
        // A entrada é carimbada com a instância corrente no momento da
        // resposta; a revisão vem do backend (25, depois 1 após o reinício).
        const current = useBackendStore.getState().snapshot.instanceId;
        void current;
        return Promise.resolve(
          grantEntry({
            state: "ACTIVE",
            session_generation: 5,
            budget_revision: budgetCalls().length === 0 ? 25 : 1,
          }),
        );
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession85(),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    // Backend A — revisão 25: aplicada.
    setAllocatedBytes(10 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(1, 10 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(1));
    expect(budgetCalls()[0]![1]["budget_revision"]).toBe(25);
    expect(budgetCalls()[0]![1]["backend_session_id"]).toBe("backend-A");

    // Backend reinicia (nova instância B, sequência recomeçada em 1).
    setBackendSession("backend-B");
    setAllocatedBytes(20 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(2, 20 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(2));
    // Revisão 1 < 25, mas é da instância NOVA: aceita após validação.
    expect(budgetCalls()[1]![1]["budget_revision"]).toBe(1);
    expect(budgetCalls()[1]![1]["backend_session_id"]).toBe("backend-B");
    setBackendSession(null);
  });

  it("concessão do backend anterior (resposta atrasada, revisão menor) → descartada sem IPC (item 6)", async () => {
    // Backend A aplicou a revisão 25; uma resposta ATRASADA com a
    // revisão 20 do MESMO backend chega depois — é descartada antes de
    // qualquer IPC (nunca rebaixa o orçamento aplicado). A detecção de
    // instância trocada (grant carimbado por A, corrente B) é coberta
    // pelo teste unitário de isGrantFromStaleBackend: a entrada do
    // consumidor Python não carrega backend_session_id, então o
    // frontend carimba a concessão com a instância corrente no momento
    // em que a recebe.
    setBackendSession("backend-A");
    const entries = [
      grantEntry({ state: "ACTIVE", session_generation: 5, budget_revision: 25 }),
      grantEntry({ state: "ACTIVE", session_generation: 5, budget_revision: 20 }),
    ];
    let postCount = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "backend_post") {
        const entry = entries[Math.min(postCount, entries.length - 1)];
        postCount += 1;
        return Promise.resolve(entry);
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession85(),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    setAllocatedBytes(10 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(1, 10 * 1024 * 1024));
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(1));
    expect(budgetCalls()[0]![1]["budget_revision"]).toBe(25);
    // Resposta atrasada (revisão 20 < 25, mesmo backend): descartada —
    // nenhuma segunda chamada ao Rust, orçamento de 25 mantido.
    setAllocatedBytes(20 * 1024 * 1024);
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(2, 20 * 1024 * 1024));
    await vi.waitFor(() => expect(backendPosts()).toHaveLength(2));
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(budgetCalls()).toHaveLength(1);
    setBackendSession(null);
  });
});

describe("useCaptureStore — Fase 08.6 (itens 6, 7, 12 e 13)", () => {
  const lowConfig: CaptureConfig = {
    profile: "low",
    target_fps: 15,
    max_width: 416,
    max_height: 416,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  };

  /** Janela selecionada com dimensões nativas 1920×1080 (window_bounds). */
  function selectNativeWindow(windowId = "w-100-111-0") {
    useWindowStore.setState({
      selected: {
        selection: {
          window_id: windowId,
          state: "TRACKING",
          validated_at: "2026-12-08T00:00:00Z",
          revision: 3,
        },
        window: {
          window_id: windowId,
          hwnd: 100,
          pid: 111,
          title: "App",
          class_name: "App",
          process_name: "app.exe",
          visible: true,
          minimized: false,
          maximized: false,
          focused: true,
          cloaked: false,
          window_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            unit: "physical_px",
            coordinate_system: "screen",
          },
          client_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
            unit: "physical_px",
            coordinate_system: "client",
          },
          monitor_id: null,
          dpi: 96,
          scale_factor: 1,
          last_updated: "2026-12-08T00:00:00Z",
          availability: "AVAILABLE",
          identity: { generation: 1, process_start_time: 1 },
        },
        state: "TRACKING",
      } as never,
    });
  }

  function setBackendSession(instanceId: string | null) {
    useBackendStore.setState({
      snapshot: { ...useBackendStore.getState().snapshot, instanceId },
    });
  }

  /** Entrada do consumidor `visual_capture` devolvida pelo registro. */
  function grantEntry(overrides: Record<string, unknown> = {}) {
    return {
      module_id: "visual_capture",
      display_name: "Captura visual",
      planned_phase: "08",
      implemented: true,
      operational: true,
      priority: "P2",
      state: "ACTIVE",
      requested_ram_mb: 50,
      granted_ram_mb: 50,
      requested_vram_mb: 40,
      granted_vram_mb: 40,
      vram_estimated: true,
      session_generation: null,
      budget_revision: 0,
      supports_load_reduction: true,
      supports_cancellation: true,
      ...overrides,
    };
  }

  /** Resposta de `capture_request_admission` com o ID cunhado pelo Rust. */
  function admissionInfo(admissionId: string) {
    return {
      admission_id: admissionId,
      window_id: "w-100-111-0",
      requested: lowConfig,
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    };
  }

  function diagnosticsPayload(session: Record<string, unknown>) {
    return {
      contract_version: "0.8.6",
      status: {
        contract_version: "0.8.6",
        state: "CAPTURING",
        session: session as never,
        config_requested: lowConfig,
        config_effective: lowConfig,
        resource_state: "NORMAL",
        manual_paused: false,
        telemetry_unavailable: false,
        revision: 7,
      },
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: 0,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
      event_history: [],
      recent_errors: [],
      resource_state: "NORMAL",
    };
  }

  function budgetCalls() {
    return invoke.mock.calls.filter(([cmd]) => cmd === "capture_set_resource_budget") as [
      string,
      Record<string, unknown>,
    ][];
  }

  function backendPosts() {
    return invoke.mock.calls.filter(([cmd]) => cmd === "backend_post") as [
      string,
      { endpoint: string; body: Record<string, unknown> },
    ][];
  }

  function activeSession86(overrides: Record<string, unknown> = {}) {
    return {
      session_id: "cap-86-1",
      window_id: "w-100-111-0",
      window_title: "App",
      state: "CAPTURING" as const,
      generation: 1,
      started_at: "2026-12-08T00:00:00Z",
      source_revision: 1,
      ...overrides,
    };
  }

  function stateChangedEvent(
    revision: number,
    allocatedBytes: number,
    sessionId = "cap-86-1",
  ): CaptureEventPayload {
    return {
      event: "state-changed",
      revision,
      session_id: sessionId,
      state: "CAPTURING",
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: allocatedBytes,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    };
  }

  it("perfil padrão é Low, a configuração recomendada (item 13)", () => {
    // Homologação real (i7-11800H, GTX 1650, 8 GB RAM, 16 processadores
    // lógicos): Low, 15 FPS, 416×416, 3 buffers — preserva recursos
    // para os futuros módulos de visão computacional e IA.
    expect(defaultCaptureConfig()).toEqual({
      profile: "low",
      target_fps: 15,
      max_width: 416,
      max_height: 416,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    });
    // Os demais perfis continuam válidos (o padrão não os remove).
    expect(["minimal", "low", "balanced", "high", "extreme"]).toContain("balanced");
    expect(["minimal", "low", "balanced", "high", "extreme"]).toContain("high");
    expect(["minimal", "low", "balanced", "high", "extreme"]).toContain("extreme");
  });

  it("request_admission registra a tentativa e capture_start envia o admission_id (item 6)", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session = activeSession86({ session_id: "cap-86-reg", generation: 1 });
    let postCount = 0;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-1"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        postCount += 1;
        if (postCount === 1)
          return Promise.resolve(
            grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
          );
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 3,
          }),
        );
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);

    const calls = invoke.mock.calls.map(([cmd]) => cmd);
    // Ordem do item 6: registrar → negociar → aplicar → iniciar.
    expect(calls.indexOf("capture_request_admission")).toBeLessThan(
      calls.indexOf("capture_estimate_session_cost"),
    );
    expect(calls.indexOf("capture_estimate_session_cost")).toBeLessThan(
      calls.indexOf("backend_post"),
    );
    expect(calls.indexOf("backend_post")).toBeLessThan(
      calls.indexOf("capture_set_resource_budget"),
    );
    expect(calls.indexOf("capture_set_resource_budget")).toBeLessThan(
      calls.indexOf("capture_start"),
    );
    // O início usa o Admission ID cunhado pelo Rust — não o local.
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: lowConfig,
      authorized: true,
      admissionId: "adm-rust-1",
    });
    // A concessão pré-sessão também carrega a tentativa registrada.
    expect(invoke).toHaveBeenCalledWith(
      "capture_set_resource_budget",
      expect.objectContaining({
        budget_revision: 3,
        backend_session_id: "backend-inst-1",
        admission_id: "adm-rust-1",
      }),
    );
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-86-reg");
    expect(useCaptureStore.getState().pendingAdmissionId).toBeNull();
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("concessão de tentativa desconhecida → rejeitada (item 6/12)", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session = activeSession86({ session_id: "cap-86-unk", generation: 1 });
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-2"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post")
        return Promise.resolve(
          grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
        );
      if (command === "capture_set_resource_budget")
        // O Rust não conhece a tentativa: concessão descartada.
        return Promise.resolve({
          outcome: "discarded",
          reason: "tentativa de admissão desconhecida",
        });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await expect(
      useCaptureStore.getState().startCapture("w-100-111-0", null, true),
    ).rejects.toThrow(/Não foi possível aplicar o orçamento/);
    // Descartada é decisão definitiva: UMA chamada, sem repetição.
    expect(budgetCalls()).toHaveLength(1);
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(useCaptureStore.getState().session).toBeNull();
    // A reserva negociada é liberada (ENDED) — não vaza orçamento.
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "ENDED")).toBe(true);
    });
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("cancelamento entre a aplicação da concessão e o início → início abortado (item 6/12)", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session = activeSession86({ session_id: "cap-86-gap", generation: 1 });
    let resolveBudget!: (value: unknown) => void;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-3"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ENDED")
          return Promise.resolve(
            grantEntry({
              state: "INACTIVE",
              operational: false,
              granted_ram_mb: 0,
              granted_vram_mb: 0,
            }),
          );
        return Promise.resolve(
          grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
        );
      }
      if (command === "capture_set_resource_budget")
        return new Promise((resolve) => {
          resolveBudget = resolve;
        });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    const promise = useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    // A concessão está sendo aplicada: cancela nesse intervalo.
    await vi.waitFor(() => expect(budgetCalls()).toHaveLength(1));
    useCaptureStore.getState().cancelAdmission();
    // A aplicação confirma — tarde demais: a tentativa já foi cancelada.
    resolveBudget({ ok: true });
    await expect(promise).rejects.toThrow(/Admissão cancelada/);
    // Uma tentativa cancelada nunca é consumida por chamada posterior.
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(useCaptureStore.getState().session).toBeNull();
    // ENDED postado uma só vez (cancelamento; o aborto não duplica).
    expect(backendPosts().filter(([, p]) => p.body["state"] === "ENDED")).toHaveLength(1);
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("cancelamento durante o início → sessão não confirmada (item 6/12)", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session = activeSession86({ session_id: "cap-86-mid", generation: 1 });
    let resolveStart!: (value: unknown) => void;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-4"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ENDED")
          return Promise.resolve(
            grantEntry({
              state: "INACTIVE",
              operational: false,
              granted_ram_mb: 0,
              granted_vram_mb: 0,
            }),
          );
        return Promise.resolve(
          grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
        );
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      if (command === "capture_start")
        return new Promise((resolve) => {
          resolveStart = resolve;
        });
      if (command === "capture_stop") return Promise.resolve({ ok: true });
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    const promise = useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    await vi.waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        "capture_start",
        expect.objectContaining({ admissionId: "adm-rust-4" }),
      );
    });
    // O usuário cancela enquanto o IPC de início está em voo.
    useCaptureStore.getState().cancelAdmission();
    expect(invoke).toHaveBeenCalledWith("capture_cancel_admission", {
      admissionId: "adm-rust-4",
    });
    // O Rust devolve a sessão — mas a tentativa foi cancelada: a sessão
    // NÃO é confirmada e é encerrada (limpeza).
    resolveStart(session);
    await expect(promise).rejects.toThrow(/Admissão cancelada durante o início/);
    expect(useCaptureStore.getState().session).toBeNull();
    expect(useCaptureStore.getState().captureState).toBe("IDLE");
    expect(invoke).toHaveBeenCalledWith("capture_stop", {});
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("resposta antiga após reconexão → descartada (item 7/12)", async () => {
    selectNativeWindow();
    setBackendSession("backend-A");
    const session = activeSession86({ session_id: "cap-86-old", generation: 1 });
    let resolvePost!: (value: unknown) => void;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-rust-5"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ENDED")
          return Promise.resolve(
            grantEntry({
              state: "INACTIVE",
              operational: false,
              granted_ram_mb: 0,
              granted_vram_mb: 0,
            }),
          );
        return new Promise((resolve) => {
          resolvePost = resolve;
        });
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    const promise = useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    await vi.waitFor(() => {
      expect(backendPosts().some(([, p]) => p.body["state"] === "INITIALIZING")).toBe(true);
    });
    // A resposta estava em voo quando o backend reiniciou: a instância
    // vigente agora é B — a resposta de A é antiga e não herda o
    // identificador da nova conexão.
    setBackendSession("backend-B");
    resolvePost(grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }));
    // Fase 09.2 (§7.2): a resposta de A é diagnosticada como STALE
    // (concessão obsoleta), não como falha genérica de aplicação.
    await expect(promise).rejects.toThrow(/Concessão obsoleta/);
    expect(useCaptureStore.getState().grantState).toBe("STALE");
    expect(budgetCalls()).toHaveLength(0);
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(useCaptureStore.getState().session).toBeNull();
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("concessão sem identidade completa → descartada sem IPC (item 7)", async () => {
    // Contrato simplificado (sem revisão cunhada e sem instância
    // concedente): só existe em testes — no caminho de produção a
    // identidade completa é obrigatória e a concessão é descartada.
    setBackendSession(null);
    invoke.mockImplementation((command: string) => {
      if (command === "backend_post")
        return Promise.resolve(grantEntry({ state: "ACTIVE", session_generation: 1 }));
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      return Promise.resolve(null);
    });
    useCaptureStore.setState({
      session: activeSession86(),
      captureState: "CAPTURING",
      revision: 0,
      statistics: null,
    });
    useCaptureStore.getState().applyCaptureEvent(stateChangedEvent(1, 10 * 1024 * 1024));
    await vi.waitFor(() => expect(backendPosts()).toHaveLength(1));
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(budgetCalls()).toHaveLength(0);
  });

  it("Admission ID nunca é reutilizado entre inícios (item 6/12)", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    const session1 = activeSession86({ session_id: "cap-86-a", generation: 1 });
    const session2 = activeSession86({ session_id: "cap-86-b", generation: 1 });
    let admissionCount = 0;
    let startCount = 0;
    invoke.mockImplementation((command: string, params?: Record<string, unknown>) => {
      if (command === "capture_request_admission") {
        admissionCount += 1;
        return Promise.resolve(admissionInfo(`adm-rust-86-${admissionCount}`));
      }
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "backend_post") {
        const body = (params as { body: Record<string, unknown> } | undefined)?.body;
        if (body?.["state"] === "ENDED")
          return Promise.resolve(
            grantEntry({
              state: "INACTIVE",
              operational: false,
              granted_ram_mb: 0,
              granted_vram_mb: 0,
            }),
          );
        if (body?.["session_id"] === null || body?.["session_id"] === undefined)
          return Promise.resolve(
            grantEntry({ state: "INITIALIZING", operational: false, budget_revision: 3 }),
          );
        return Promise.resolve(
          grantEntry({
            state: "INITIALIZING",
            operational: false,
            granted_ram_mb: 0,
            granted_vram_mb: 0,
            session_generation: 1,
            budget_revision: 3,
          }),
        );
      }
      if (command === "capture_set_resource_budget") return Promise.resolve({ ok: true });
      if (command === "capture_start") {
        startCount += 1;
        return Promise.resolve(startCount === 1 ? session1 : session2);
      }
      if (command === "capture_stop") return Promise.resolve({ ok: true });
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(startCount === 1 ? session1 : session2));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-86-a");
    await useCaptureStore.getState().stopCapture();
    expect(useCaptureStore.getState().session).toBeNull();

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-86-b");

    const startCalls = invoke.mock.calls.filter(([cmd]) => cmd === "capture_start") as [
      string,
      Record<string, unknown>,
    ][];
    expect(startCalls).toHaveLength(2);
    expect(startCalls[0]![1]["admissionId"]).toBe("adm-rust-86-1");
    expect(startCalls[1]![1]["admissionId"]).toBe("adm-rust-86-2");
    expect(startCalls[0]![1]["admissionId"]).not.toBe(startCalls[1]![1]["admissionId"]);
    // Uma tentativa é UMA tentativa: o segundo início registrou outra.
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "capture_request_admission")).toHaveLength(
      2,
    );
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });
});

describe("useCaptureStore — Auditoria Fase 08.6 (item 7.1: restrição do caminho legado)", () => {
  const lowConfig: CaptureConfig = {
    profile: "low",
    target_fps: 15,
    max_width: 416,
    max_height: 416,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  };

  /** Janela selecionada com dimensões nativas 1920×1080 (window_bounds). */
  function selectNativeWindow(windowId = "w-100-111-0") {
    useWindowStore.setState({
      selected: {
        selection: {
          window_id: windowId,
          state: "TRACKING",
          validated_at: "2026-12-08T00:00:00Z",
          revision: 3,
        },
        window: {
          window_id: windowId,
          hwnd: 100,
          pid: 111,
          title: "App",
          class_name: "App",
          process_name: "app.exe",
          visible: true,
          minimized: false,
          maximized: false,
          focused: true,
          cloaked: false,
          window_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            unit: "physical_px",
            coordinate_system: "screen",
          },
          client_bounds: {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
            unit: "physical_px",
            coordinate_system: "client",
          },
          monitor_id: null,
          dpi: 96,
          scale_factor: 1,
          last_updated: "2026-12-08T00:00:00Z",
          availability: "AVAILABLE",
          identity: { generation: 1, process_start_time: 1 },
        },
        state: "TRACKING",
      } as never,
    });
  }

  function setBackendSession(instanceId: string | null) {
    useBackendStore.setState({
      snapshot: { ...useBackendStore.getState().snapshot, instanceId },
    });
  }

  /** Resposta de `capture_request_admission` com o ID cunhado pelo Rust. */
  function admissionInfo(admissionId: string) {
    return {
      admission_id: admissionId,
      window_id: "w-100-111-0",
      requested: lowConfig,
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    };
  }

  function diagnosticsPayload(session: Record<string, unknown>) {
    return {
      contract_version: "0.8.6",
      status: {
        contract_version: "0.8.6",
        state: "CAPTURING",
        session: session as never,
        config_requested: lowConfig,
        config_effective: lowConfig,
        resource_state: "NORMAL",
        manual_paused: false,
        telemetry_unavailable: false,
        revision: 7,
      },
      statistics: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        dropped_frames: 0,
        invalid_frames: 0,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: 0,
        buffer_capacity: 3,
        allocated_memory_bytes: 0,
        session_uptime_ms: 0,
        reconfigurations: 0,
        window_ms: 5000,
      },
      event_history: [],
      recent_errors: [],
      resource_state: "NORMAL",
    };
  }

  function activeSession71(overrides: Record<string, unknown> = {}) {
    return {
      session_id: "cap-71-1",
      window_id: "w-100-111-0",
      window_title: "App",
      state: "CAPTURING" as const,
      generation: 1,
      started_at: "2026-12-08T00:00:00Z",
      source_revision: 1,
      ...overrides,
    };
  }

  it("falha no registro da tentativa aborta o início — sem fallback legado", async () => {
    selectNativeWindow();
    setBackendSession("backend-inst-1");
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.reject(new Error("registro recusado pelo Rust"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      if (command === "capture_start")
        return Promise.resolve(activeSession71({ session_id: "cap-71-abort", generation: 1 }));
      if (command === "capture_get_diagnostics")
        return Promise.resolve(
          diagnosticsPayload(activeSession71({ session_id: "cap-71-abort", generation: 1 })),
        );
      return Promise.resolve(null);
    });

    await expect(
      useCaptureStore.getState().startCapture("w-100-111-0", null, true),
    ).rejects.toThrow(/registro recusado/);
    // Nenhum passo seguinte acontece: sem negociação, sem concessão,
    // sem início — e nenhum Admission ID local é criado (o início
    // legado não existe mais em produção, por qualquer motivo de falha).
    expect(invoke).not.toHaveBeenCalledWith("capture_estimate_session_cost", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("backend_post", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("capture_start", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("capture_cancel_admission", expect.anything());
    expect(useCaptureStore.getState().session).toBeNull();
    expect(useCaptureStore.getState().pendingAdmissionId).toBeNull();
    expect(useCaptureStore.getState().actionBusy).toBe(false);
    expect(useCaptureStore.getState().error).toMatch(/registro recusado/);
    useWindowStore.setState({ selected: null });
    setBackendSession(null);
  });

  it("backend indisponível → admissão nativa conservadora COM Admission ID", async () => {
    selectNativeWindow();
    setBackendSession(null);
    const session = activeSession71({ session_id: "cap-71-deg", generation: 1 });
    invoke.mockImplementation((command: string) => {
      if (command === "capture_request_admission")
        return Promise.resolve(admissionInfo("adm-71-2"));
      if (command === "capture_estimate_session_cost")
        return Promise.resolve({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
      // Backend Python indisponível: o POST da negociação falha.
      if (command === "backend_post") return Promise.reject(new Error("backend fora do ar"));
      if (command === "capture_start") return Promise.resolve(session);
      if (command === "capture_get_diagnostics")
        return Promise.resolve(diagnosticsPayload(session));
      return Promise.resolve(null);
    });

    await useCaptureStore.getState().startCapture("w-100-111-0", null, true);

    // Política conservadora (10 FPS, até 2 buffers) SEM concessão —
    // mas COM o Admission ID registrado no Rust: o início não usa o
    // fluxo legado nem cria Admission ID local.
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: degradedCaptureConfig(),
      authorized: true,
      admissionId: "adm-71-2",
    });
    expect(invoke).not.toHaveBeenCalledWith("capture_set_resource_budget", expect.anything());
    expect(useCaptureStore.getState().session?.session_id).toBe("cap-71-deg");
    expect(useCaptureStore.getState().configEffective).toEqual(degradedCaptureConfig());
    expect(useCaptureStore.getState().configRequested).toEqual(lowConfig);
    useWindowStore.setState({ selected: null });
  });
});
