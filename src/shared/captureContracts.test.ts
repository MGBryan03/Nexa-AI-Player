import { describe, expect, it } from "vitest";
import {
  CAPTURE_CONTRACT_VERSION,
  CaptureCapabilitiesSchema,
  CaptureConfigSchema,
  CaptureDiagnosticsSchema,
  CaptureEventPayloadSchema,
  CaptureFrameMetadataSchema,
  CaptureSessionInfoSchema,
  CaptureStatisticsSchema,
  CaptureStatusSchema,
  PreviewFrameHeaderSchema,
  PreviewFrameMetadataSchema,
  PreviewFrameSchema,
} from "@/shared/captureContracts";

const status = {
  contract_version: "0.8.3",
  state: "CAPTURING",
  session: {
    session_id: "cap-1",
    window_id: "w-100-111-0",
    window_title: "App",
    state: "CAPTURING",
    generation: 1,
    started_at: "2026-12-08T00:00:00Z",
    source_revision: 3,
  },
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
  revision: 5,
};

const statistics = {
  capture_fps: 30.0,
  processing_fps: 30.0,
  preview_fps: 10.0,
  dropped_frames: 0,
  invalid_frames: 0,
  capture_latency_ms: 12.5,
  processing_latency_ms: 2.1,
  frame_age_ms: 33,
  buffer_usage: 2,
  buffer_capacity: 3,
  allocated_memory_bytes: 2457600,
  session_uptime_ms: 60000,
  reconfigurations: 0,
  window_ms: 5000,
};

describe("captureContracts (Fase 08)", () => {
  it("usa a versão do contrato 0.8.3", () => {
    expect(CAPTURE_CONTRACT_VERSION).toBe("0.8.3");
  });

  it("aceita status válido", () => {
    expect(CaptureStatusSchema.safeParse(status).success).toBe(true);
  });

  it("rejeita versão divergente", () => {
    const parsed = CaptureStatusSchema.safeParse({ ...status, contract_version: "0.7.2" });
    expect(parsed.success).toBe(false);
  });

  it("aceita métricas indisponíveis como null (nunca zero como substituto)", () => {
    const unavailable = {
      ...statistics,
      capture_fps: null,
      processing_fps: null,
      preview_fps: null,
      capture_latency_ms: null,
      processing_latency_ms: null,
      frame_age_ms: null,
    };
    expect(CaptureStatisticsSchema.safeParse(unavailable).success).toBe(true);
  });

  it("rejeita configuração fora do orçamento", () => {
    const base = {
      profile: "balanced",
      target_fps: 30,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
      preserve_aspect_ratio: true,
    };
    expect(CaptureConfigSchema.safeParse({ ...base, target_fps: 0 }).success).toBe(false);
    expect(CaptureConfigSchema.safeParse({ ...base, target_fps: 61 }).success).toBe(false);
    expect(CaptureConfigSchema.safeParse({ ...base, max_buffers: 9 }).success).toBe(false);
    expect(CaptureConfigSchema.safeParse({ ...base, preserve_aspect_ratio: false }).success).toBe(
      false,
    );
  });

  it("aceita row pitch maior que largura × 4 (alinhamento)", () => {
    const frame = {
      frame_id: 1,
      session_id: "cap-1",
      sequence: 1,
      window_id: "w-100-111-0",
      captured_at: "2026-12-08T00:00:00Z",
      received_at: "2026-12-08T00:00:00Z",
      processed_at: null,
      presented_at: null,
      width: 100,
      height: 10,
      pixel_format: "bgra8",
      row_pitch: 416,
      buffer_size: 4160,
      capture_latency_ms: null,
      geometry_revision: 1,
      availability: "AVAILABLE",
      transfer_latency_ms: null,
      received_frames: 0,
      presented_frames: 0,
    };
    expect(CaptureFrameMetadataSchema.safeParse(frame).success).toBe(true);
  });

  it("aceita sessão, capacidades e diagnósticos", () => {
    expect(CaptureSessionInfoSchema.safeParse(status.session).success).toBe(true);
    expect(
      CaptureCapabilitiesSchema.safeParse({
        supported: true,
        platform: "windows",
        reason: null,
        wgc_available: true,
        d3d11_available: true,
        profiles: ["minimal", "low", "balanced", "high", "extreme", "custom"],
        max_buffers: 8,
      }).success,
    ).toBe(true);
    expect(
      CaptureDiagnosticsSchema.safeParse({
        contract_version: "0.8.3",
        status,
        statistics,
        event_history: [],
        recent_errors: [],
        resource_state: "NORMAL",
      }).success,
    ).toBe(true);
  });

  it("valida eventos de captura e rejeita evento de janela", () => {
    const event = {
      event: "state-changed",
      revision: 5,
      session_id: "cap-1",
      state: "CAPTURING",
      statistics: null,
      config: null,
      reason: null,
      at: "2026-12-08T00:00:00Z",
    };
    expect(CaptureEventPayloadSchema.safeParse(event).success).toBe(true);
    expect(
      CaptureEventPayloadSchema.safeParse({ ...event, event: "geometry-changed" }).success,
    ).toBe(false);
  });

  it("valida prévia binária: metadados do cabeçalho e bytes BGRA8 (Fase 08.1)", () => {
    const metadata = {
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
      capture_latency_ms: 1.0,
      processing_latency_ms: 2.0,
      allocated_memory_bytes: 2457600,
      transfer_latency_ms: 3,
      received_frames: 10,
      presented_frames: 9,
    };
    // Cabeçalho JSON do transporte binário: `{ metadata, width, height, row_pitch }`.
    expect(PreviewFrameMetadataSchema.safeParse(metadata).success).toBe(true);
    expect(
      PreviewFrameMetadataSchema.safeParse({ ...metadata, config_generation: -1 }).success,
    ).toBe(false);
    expect(
      PreviewFrameHeaderSchema.safeParse({ metadata, width: 2, height: 2, row_pitch: 8 }).success,
    ).toBe(true);
    expect(PreviewFrameHeaderSchema.safeParse({ metadata, width: 2, height: 2 }).success).toBe(
      false,
    );
    // Quadro decodificado: `bytes` é Uint8Array (nunca `number[]`).
    const preview = {
      metadata,
      width: 2,
      height: 2,
      row_pitch: 8,
      bytes: new Uint8Array([0, 0, 0, 255, 10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255]),
    };
    expect(PreviewFrameSchema.safeParse(preview).success).toBe(true);
    expect(PreviewFrameSchema.safeParse({ ...preview, bytes: [0, 0, 0, 255] }).success).toBe(false);
  });
});
