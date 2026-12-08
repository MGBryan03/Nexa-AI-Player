import { describe, expect, it } from "vitest";
import {
  AdmissionInfoSchema,
  BudgetApplicationOutcomeSchema,
  BudgetApplicationResultSchema,
  CAPTURE_CONTRACT_VERSION,
  CaptureBudgetIdentitySchema,
  CaptureCapabilitiesSchema,
  CaptureConfigSchema,
  CaptureDiagnosticsSchema,
  CaptureEventPayloadSchema,
  CaptureFrameMetadataSchema,
  CaptureSessionInfoSchema,
  CaptureStatisticsSchema,
  CaptureStatusSchema,
  PreviewConfirmationSchema,
  PreviewFrameHeaderSchema,
  PreviewFrameMetadataSchema,
  PreviewFrameSchema,
  SessionCostEstimateSchema,
} from "@/shared/captureContracts";

const status = {
  contract_version: "0.8.6",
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
  it("usa a versão do contrato 0.8.6", () => {
    expect(CAPTURE_CONTRACT_VERSION).toBe("0.8.6");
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
        contract_version: "0.8.6",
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

describe("contratos da Fase 08.4 (itens 7, 7.2, 13)", () => {
  it("PreviewConfirmationSchema exige a identidade completa (item 13)", () => {
    const full = {
      sequence: 7,
      session_id: "cap-1",
      session_generation: 1,
      config_generation: 2,
    };
    expect(PreviewConfirmationSchema.safeParse(full).success).toBe(true);
    // Confirmação parcial: qualquer campo ausente ou inválido é rejeitado.
    expect(PreviewConfirmationSchema.safeParse({ ...full, session_id: undefined }).success).toBe(
      false,
    );
    expect(
      PreviewConfirmationSchema.safeParse({ ...full, session_generation: undefined }).success,
    ).toBe(false);
    expect(
      PreviewConfirmationSchema.safeParse({ ...full, config_generation: undefined }).success,
    ).toBe(false);
    expect(PreviewConfirmationSchema.safeParse({ ...full, sequence: -1 }).success).toBe(false);
    expect(PreviewConfirmationSchema.safeParse({ ...full, session_id: "" }).success).toBe(false);
  });

  it("SessionCostEstimateSchema valida a estimativa do Rust (item 7)", () => {
    expect(
      SessionCostEstimateSchema.safeParse({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 }).success,
    ).toBe(true);
    expect(SessionCostEstimateSchema.safeParse({ ram_bytes: 6_000_000 }).success).toBe(false);
    expect(SessionCostEstimateSchema.safeParse({ ram_bytes: -1, vram_bytes: 0 }).success).toBe(
      false,
    );
    expect(SessionCostEstimateSchema.safeParse({ ram_bytes: 1.5, vram_bytes: 0 }).success).toBe(
      false,
    );
  });

  it("CaptureBudgetIdentitySchema aceita identidade vazia, parcial e completa (item 7.2)", () => {
    expect(CaptureBudgetIdentitySchema.safeParse({}).success).toBe(true);
    expect(CaptureBudgetIdentitySchema.safeParse({ budget_revision: 3 }).success).toBe(true);
    expect(
      CaptureBudgetIdentitySchema.safeParse({
        session_id: "cap-1",
        session_generation: 2,
        budget_revision: 7,
        backend_session_id: "backend-inst-1",
      }).success,
    ).toBe(true);
    expect(CaptureBudgetIdentitySchema.safeParse({ budget_revision: -1 }).success).toBe(false);
    expect(CaptureBudgetIdentitySchema.safeParse({ session_id: "" }).success).toBe(false);
    expect(CaptureBudgetIdentitySchema.safeParse({ backend_session_id: "" }).success).toBe(false);
  });
});

describe("captureContracts — Fase 08.5 (itens 6 e 7)", () => {
  it("CaptureBudgetIdentitySchema aceita admission_id e rejeita vazio (item 7)", () => {
    const parsed = CaptureBudgetIdentitySchema.safeParse({
      budget_revision: 3,
      backend_session_id: "backend-inst-1",
      admission_id: "adm-123",
    });
    expect(parsed.success).toBe(true);
    expect(parsed.data?.admission_id).toBe("adm-123");
    expect(CaptureBudgetIdentitySchema.safeParse({ admission_id: "" }).success).toBe(false);
    expect(CaptureBudgetIdentitySchema.safeParse({ admission_id: "   " }).success).toBe(false);
  });

  it("BudgetApplicationOutcomeSchema só aceita applied/discarded/rejected (item 6)", () => {
    expect(BudgetApplicationOutcomeSchema.safeParse("applied").success).toBe(true);
    expect(BudgetApplicationOutcomeSchema.safeParse("discarded").success).toBe(true);
    expect(BudgetApplicationOutcomeSchema.safeParse("rejected").success).toBe(true);
    expect(BudgetApplicationOutcomeSchema.safeParse("ok").success).toBe(false);
    expect(BudgetApplicationOutcomeSchema.safeParse(true).success).toBe(false);
  });

  it("BudgetApplicationResultSchema interpreta formato novo, legado e Ack (item 6)", () => {
    // Novo: outcome explícito.
    expect(
      BudgetApplicationResultSchema.safeParse({ outcome: "discarded", reason: "obsoleta" }).data,
    ).toEqual({ outcome: "discarded", status: null, reason: "obsoleta" });
    expect(BudgetApplicationResultSchema.safeParse({ result: "rejected" }).data?.outcome).toBe(
      "rejected",
    );
    expect(BudgetApplicationResultSchema.safeParse("applied").data?.outcome).toBe("applied");
    // Legado: CaptureStatus direto → applied com status.
    expect(BudgetApplicationResultSchema.safeParse(status).data).toEqual({
      outcome: "applied",
      status,
      reason: null,
    });
    // Legado: Ack do comando Tauri real → applied sem status.
    expect(BudgetApplicationResultSchema.safeParse({ ok: true }).data).toEqual({
      outcome: "applied",
      status: null,
      reason: null,
    });
    expect(BudgetApplicationResultSchema.safeParse({ ok: false }).data?.outcome).toBe("rejected");
    expect(BudgetApplicationResultSchema.safeParse(null).data?.outcome).toBe("applied");
    // Status fora do contrato no formato novo: o outcome vale, status vira null.
    expect(
      BudgetApplicationResultSchema.safeParse({ outcome: "applied", status: { foo: 1 } }).data,
    ).toEqual({ outcome: "applied", status: null, reason: null });
    // Fora de todos os formatos: rejeitado.
    expect(BudgetApplicationResultSchema.safeParse({ foo: 1 }).success).toBe(false);
    expect(BudgetApplicationResultSchema.safeParse(42).success).toBe(false);
  });
});

describe("captureContracts — Fase 08.6 (item 6)", () => {
  const admission = {
    admission_id: "adm-rust-1",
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

  it("aceita AdmissionInfo válida (tentativa registrada no Rust)", () => {
    expect(AdmissionInfoSchema.safeParse(admission).success).toBe(true);
  });

  it("rejeita AdmissionInfo sem ID, sem solicitada ou com custo inválido", () => {
    expect(AdmissionInfoSchema.safeParse({ ...admission, admission_id: "" }).success).toBe(false);
    const { requested: _requested, ...withoutRequested } = admission;
    expect(AdmissionInfoSchema.safeParse(withoutRequested).success).toBe(false);
    expect(AdmissionInfoSchema.safeParse({ ...admission, ram_bytes: -1 }).success).toBe(false);
    expect(
      AdmissionInfoSchema.safeParse({
        ...admission,
        requested: { ...admission.requested, target_fps: 0 },
      }).success,
    ).toBe(false);
  });
});
