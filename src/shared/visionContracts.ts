import { z } from "zod";
import { ResourcePressureSchema } from "@/shared/captureContracts";

export const VisionStateSchema = z.enum(["IDLE", "RUNNING", "PAUSED", "SUSPENDED", "ERROR"]);

export const VisionEngineModeSchema = z.enum(["NATIVE_SPATIAL_ANALYZER", "LOCAL_MODEL_PIPELINE"]);

export const NormalizedRoiSchema = z.object({
  x: z.number(),
  y: z.number(),
  width: z.number(),
  height: z.number(),
});

export const VisionConfigSchema = z.object({
  mode: VisionEngineModeSchema,
  target_fps: z.number(),
  confidence_threshold: z.number(),
  max_detections: z.number(),
  enable_motion_detection: z.boolean(),
  roi: NormalizedRoiSchema,
  model_id: z.string().nullable(),
  model_label: z.string().nullable(),
});

export const VisionConfigBundleSchema = z.object({
  requested: VisionConfigSchema,
  effective: VisionConfigSchema,
});

export const DetectionBoxSchema = z.object({
  id: z.string(),
  label: z.string(),
  class_id: z.number(),
  confidence: z.number(),
  x: z.number(),
  y: z.number(),
  width: z.number(),
  height: z.number(),
  motion_score: z.number(),
  luminance: z.number(),
});

export const SceneMetricsSchema = z.object({
  mean_luminance: z.number(),
  contrast_score: z.number(),
  motion_ratio: z.number(),
  edge_density: z.number(),
});

export const VisionFrameResultSchema = z.object({
  vision_session_id: z.string(),
  capture_session_id: z.string(),
  capture_session_generation: z.number(),
  capture_generation: z.number(),
  frame_sequence: z.number(),
  source_width: z.number(),
  source_height: z.number(),
  mode: VisionEngineModeSchema,
  model_label: z.string(),
  latency_ms: z.number(),
  inference_fps: z.number(),
  scene: SceneMetricsSchema,
  detections: z.array(DetectionBoxSchema),
  analyzed_at: z.string(),
});

/**
 * Identidade de autorização vigente da captura (item 7.2 da auditoria
 * da Fase 08.6): o snapshot leve `consumer_frame_identity()` devolvido
 * por `vision_get_capture_identity` — sessão, gerações, sequência do
 * quadro mais recente retido e autorização vigente. Sem pixels.
 */
export const CaptureAuthorizationIdentitySchema = z.object({
  capture_session_id: z.string(),
  session_generation: z.number(),
  processed_generation: z.number(),
  frame_sequence: z.number(),
  authorized: z.boolean(),
});

export const VisionStatusSchema = z.object({
  state: VisionStateSchema,
  session_id: z.string().nullable(),
  capture_session_id: z.string().nullable(),
  state_reason: z.string(),
  config_requested: VisionConfigSchema,
  config_effective: VisionConfigSchema,
  resource_state: ResourcePressureSchema,
  telemetry_unavailable: z.boolean(),
  frames_analyzed: z.number(),
  frames_skipped: z.number(),
  average_latency_ms: z.number().nullable(),
  inference_fps: z.number().nullable(),
  allocated_bytes: z.number(),
  revision: z.number(),
});

export const VisionResourceBudgetSchema = z.object({
  ram_bytes: z.number().nullable(),
  vram_bytes: z.number().nullable(),
  max_inference_fps: z.number().nullable(),
});

export const VisionDiagnosticEntrySchema = z.object({
  at: z.string(),
  message: z.string(),
});

export const VisionDiagnosticsSchema = z.object({
  status: VisionStatusSchema,
  granted_budget: VisionResourceBudgetSchema,
  estimated_memory_bytes: z.number(),
  recent_errors: z.array(VisionDiagnosticEntrySchema),
});
