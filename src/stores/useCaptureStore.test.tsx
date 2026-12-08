import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { acquireCaptureSubscription, useCaptureStore } from "@/stores/useCaptureStore";
import type { CaptureEventPayload, CaptureStatus } from "@/types/capture";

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
    contract_version: "0.8.2",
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
    invoke.mockResolvedValueOnce(newSession);
    invoke.mockResolvedValueOnce({
      contract_version: "0.8.2",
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
