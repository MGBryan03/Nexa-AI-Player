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
    contract_version: "0.8.0",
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
    revision: 1,
    ...overrides,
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
    previewSequence: 0,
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
});
