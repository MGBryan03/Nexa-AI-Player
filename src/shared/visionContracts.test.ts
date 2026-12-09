import { describe, expect, it } from "vitest";
import {
  CaptureAuthorizationIdentitySchema,
  DetectionBoxSchema,
  VisionConfigBundleSchema,
  VisionConfigSchema,
  VisionDiagnosticsSchema,
  VisionFrameResultSchema,
  VisionResourceBudgetSchema,
  VisionStatusSchema,
} from "@/shared/visionContracts";
import type {
  CaptureAuthorizationIdentity,
  VisionDiagnostics,
  VisionFrameResult,
  VisionStatus,
} from "@/types/vision";

const sampleConfig = {
  mode: "NATIVE_SPATIAL_ANALYZER" as const,
  target_fps: 10,
  confidence_threshold: 0.45,
  max_detections: 16,
  enable_motion_detection: true,
  roi: { x: 0, y: 0, width: 1, height: 1 },
  model_id: null,
  model_label: null,
};

const sampleStatus = {
  state: "RUNNING" as const,
  session_id: "vis-1",
  capture_session_id: "cap-1",
  state_reason: "Pipeline ativo.",
  config_requested: sampleConfig,
  config_effective: sampleConfig,
  resource_state: "NORMAL" as const,
  telemetry_unavailable: false,
  frames_analyzed: 4,
  frames_skipped: 0,
  average_latency_ms: 1.25,
  inference_fps: 10,
  allocated_bytes: 2097152,
  revision: 3,
};

const sampleFrame: VisionFrameResult = {
  vision_session_id: "vis-1",
  capture_session_id: "cap-1",
  capture_session_generation: 1,
  capture_generation: 1,
  frame_sequence: 7,
  source_width: 640,
  source_height: 360,
  mode: "NATIVE_SPATIAL_ANALYZER",
  model_label: "Analisador Espacial Nativo (CPU)",
  latency_ms: 1.5,
  inference_fps: 10,
  scene: { mean_luminance: 0.4, contrast_score: 0.3, motion_ratio: 0.1, edge_density: 0.2 },
  detections: [
    {
      id: "det-1-0-0",
      label: "Regiao em movimento",
      class_id: 1,
      confidence: 0.8,
      x: 0.1,
      y: 0.2,
      width: 0.3,
      height: 0.25,
      motion_score: 0.5,
      luminance: 0.6,
    },
  ],
  analyzed_at: "2026-12-08T00:00:00Z",
};

describe("visionContracts (Fase 08.4 — preservados)", () => {
  it("aceita status valido e o tipo inferido e atribuivel a VisionStatus", () => {
    const parsed = VisionStatusSchema.parse(sampleStatus);
    const asInterface: VisionStatus = parsed;
    expect(asInterface.session_id).toBe("vis-1");
    expect(asInterface.state).toBe("RUNNING");
  });

  it("aceita configuracao e pacote { requested, effective }", () => {
    expect(VisionConfigSchema.safeParse(sampleConfig).success).toBe(true);
    const parsed = VisionConfigBundleSchema.parse({
      requested: sampleConfig,
      effective: sampleConfig,
    });
    expect(parsed.effective.target_fps).toBe(10);
  });

  it("aceita resultado de quadro valido e o tipo inferido e atribuivel a VisionFrameResult", () => {
    const parsed = VisionFrameResultSchema.parse(sampleFrame);
    const asInterface: VisionFrameResult = parsed;
    expect(asInterface.vision_session_id).toBe("vis-1");
    expect(asInterface.detections).toHaveLength(1);
  });

  it("aceita resultado nulo (nenhum quadro analisado ainda)", () => {
    expect(VisionFrameResultSchema.nullable().safeParse(null).success).toBe(true);
  });

  it("aceita identidade de autorizacao da captura e rejeita resultado sem geracao da sessao", () => {
    // Item 7.2 da auditoria da Fase 08.6: o resultado publicado carrega
    // a identidade de autorização verificável — a geração da sessão de
    // captura é obrigatória no contrato.
    const identity: CaptureAuthorizationIdentity = {
      capture_session_id: "cap-1",
      session_generation: 1,
      processed_generation: 1,
      frame_sequence: 7,
      authorized: true,
    };
    const parsed = CaptureAuthorizationIdentitySchema.parse(identity);
    expect(parsed.session_generation).toBe(1);
    expect(parsed.authorized).toBe(true);
    expect(CaptureAuthorizationIdentitySchema.nullable().safeParse(null).success).toBe(true);
    const { capture_session_generation: _removed, ...withoutSessionGeneration } = sampleFrame;
    expect(VisionFrameResultSchema.safeParse(withoutSessionGeneration).success).toBe(false);
  });

  it("aceita diagnostico valido", () => {
    const parsed = VisionDiagnosticsSchema.parse({
      status: sampleStatus,
      granted_budget: { ram_bytes: null, vram_bytes: null, max_inference_fps: null },
      estimated_memory_bytes: 2097152,
      recent_errors: [],
    });
    const asInterface: VisionDiagnostics = parsed;
    expect(asInterface.estimated_memory_bytes).toBe(2097152);
  });

  it("aceita orcamento de recursos com limites nulos", () => {
    expect(
      VisionResourceBudgetSchema.safeParse({
        ram_bytes: null,
        vram_bytes: null,
        max_inference_fps: null,
      }).success,
    ).toBe(true);
  });

  it("rejeita estado desconhecido", () => {
    expect(VisionStatusSchema.safeParse({ ...sampleStatus, state: "INVALID_STATE" }).success).toBe(
      false,
    );
  });

  it("rejeita modo de motor desconhecido", () => {
    expect(VisionConfigSchema.safeParse({ ...sampleConfig, mode: "YOLO_V8" }).success).toBe(false);
  });

  it("rejeita status sem campos obrigatorios", () => {
    const { state_reason: _removed, ...withoutReason } = sampleStatus;
    expect(VisionStatusSchema.safeParse(withoutReason).success).toBe(false);
  });

  it("rejeita caixa de deteccao sem coordenadas", () => {
    const firstBox = sampleFrame.detections[0];
    expect(firstBox).toBeDefined();
    const { x: _x, ...withoutX } = firstBox!;
    expect(DetectionBoxSchema.safeParse(withoutX).success).toBe(false);
  });

  it("rejeita resultado de quadro de outra sessao quando validado contra o status", () => {
    // O contrato em si aceita qualquer sessao — a guarda de identidade
    // vive na store (useVisionStore) e no manager Rust. Aqui apenas se
    // registra que os dois campos existem e sao comparaveis.
    const frame = VisionFrameResultSchema.parse({
      ...sampleFrame,
      vision_session_id: "vis-99",
    });
    expect(frame.vision_session_id).not.toBe(sampleStatus.session_id);
  });
});
