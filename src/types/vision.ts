import type { ResourcePressure } from "@/types/capture";

export type VisionState = "IDLE" | "RUNNING" | "PAUSED" | "SUSPENDED" | "ERROR";

export type VisionEngineMode = "NATIVE_SPATIAL_ANALYZER" | "LOCAL_MODEL_PIPELINE";

export interface NormalizedRoi {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface VisionConfig {
  mode: VisionEngineMode;
  target_fps: number;
  confidence_threshold: number;
  max_detections: number;
  enable_motion_detection: boolean;
  roi: NormalizedRoi;
  model_id: string | null;
  model_label: string | null;
}

export interface VisionConfigBundle {
  requested: VisionConfig;
  effective: VisionConfig;
}

export interface DetectionBox {
  id: string;
  label: string;
  class_id: number;
  confidence: number;
  x: number;
  y: number;
  width: number;
  height: number;
  motion_score: number;
  luminance: number;
}

export interface SceneMetrics {
  mean_luminance: number;
  contrast_score: number;
  motion_ratio: number;
  edge_density: number;
}

export interface VisionFrameResult {
  vision_session_id: string;
  capture_session_id: string;
  /**
   * Geração da sessão de captura que originou o resultado (item 7.2
   * da auditoria da Fase 08.6): junto com `capture_session_id`,
   * `capture_generation` e `frame_sequence`, forma a identidade de
   * autorização verificável carregada pelo resultado publicado. O
   * consumidor revalida essa identidade contra a autorização vigente
   * da captura (`CaptureAuthorizationIdentity`) e descarta o resultado
   * quando a sessão foi revogada ou a geração mudou entre a validação
   * e a entrega.
   */
  capture_session_generation: number;
  capture_generation: number;
  frame_sequence: number;
  source_width: number;
  source_height: number;
  mode: VisionEngineMode;
  model_label: string;
  latency_ms: number;
  inference_fps: number;
  scene: SceneMetrics;
  detections: DetectionBox[];
  analyzed_at: string;
}

/**
 * Identidade de autorização VIGENTE da captura (item 7.2 da auditoria
 * da Fase 08.6): o snapshot leve `consumer_frame_identity()` do
 * backend, sem pixels. É a autorização contra a qual a identidade
 * carregada por cada evento visual é revalidada no momento da entrega.
 * `authorized: false` (ou ausência da identidade) significa que
 * nenhum resultado derivado dela pode ser aceito.
 */
export interface CaptureAuthorizationIdentity {
  capture_session_id: string;
  session_generation: number;
  processed_generation: number;
  frame_sequence: number;
  authorized: boolean;
}

export interface VisionStatus {
  state: VisionState;
  session_id: string | null;
  capture_session_id: string | null;
  state_reason: string;
  config_requested: VisionConfig;
  config_effective: VisionConfig;
  resource_state: ResourcePressure;
  telemetry_unavailable: boolean;
  frames_analyzed: number;
  frames_skipped: number;
  average_latency_ms: number | null;
  inference_fps: number | null;
  allocated_bytes: number;
  revision: number;
}

export interface VisionResourceBudget {
  ram_bytes: number | null;
  vram_bytes: number | null;
  max_inference_fps: number | null;
}

export interface VisionDiagnosticEntry {
  at: string;
  message: string;
}

export interface VisionDiagnostics {
  status: VisionStatus;
  granted_budget: VisionResourceBudget;
  estimated_memory_bytes: number;
  recent_errors: VisionDiagnosticEntry[];
}
