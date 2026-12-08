// ---------------------------------------------------------------------------
// Contratos Zod do Capture Manager — Fase 08.
// Espelham os contratos Rust de src-tauri/src/capture/capture_types.rs (fonte
// de verdade). A versão do contrato é validada literalmente: uma resposta com
// versão diferente é rejeitada em vez de ser aceita com cast inseguro.
// Métricas indisponíveis são `nullable()` — nunca zero como substituto.
// ---------------------------------------------------------------------------

import { z } from "zod";
import type {
  CaptureCapabilities,
  CaptureConfig,
  CaptureConfigPair,
  CaptureDiagnostics,
  CaptureEventPayload,
  CaptureFrameMetadata,
  CaptureSessionInfo,
  CaptureStatistics,
  CaptureStatus,
  CaptureTransition,
  PreviewFrame,
} from "@/types/capture";

export const CAPTURE_CONTRACT_VERSION = "0.8.0" as const;

export const CaptureContractVersionSchema = z.literal(CAPTURE_CONTRACT_VERSION);

export const CaptureStateSchema = z.enum([
  "IDLE",
  "VALIDATING",
  "INITIALIZING",
  "CAPTURING",
  "PAUSED",
  "SUSPENDED",
  "RECONFIGURING",
  "STOPPING",
  "STOPPED",
  "ERROR",
]);

export const CaptureProfileSchema = z.enum([
  "minimal",
  "low",
  "balanced",
  "high",
  "extreme",
  "custom",
]);

export const PixelFormatSchema = z.enum(["bgra8", "rgba8", "unknown"]);

export const FrameAvailabilitySchema = z.enum(["AVAILABLE", "UNAVAILABLE"]);

export const ResourcePressureSchema = z.enum([
  "NORMAL",
  "CONSTRAINED",
  "DEGRADED",
  "CRITICAL",
  "RECOVERING",
]);

export const CaptureFrameMetadataSchema = z.object({
  frame_id: z.number().int().nonnegative(),
  session_id: z.string().min(1),
  sequence: z.number().int().nonnegative(),
  window_id: z.string().min(1),
  captured_at: z.string(),
  received_at: z.string(),
  processed_at: z.string().nullable(),
  presented_at: z.string().nullable(),
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  pixel_format: PixelFormatSchema,
  // Espaçamento REAL entre linhas: pode ser maior que largura × 4.
  row_pitch: z.number().int().nonnegative(),
  buffer_size: z.number().nonnegative(),
  capture_latency_ms: z.number().nullable(),
  geometry_revision: z.number().int().nonnegative(),
  availability: FrameAvailabilitySchema,
});

export const CaptureConfigSchema = z.object({
  profile: CaptureProfileSchema,
  target_fps: z.number().int().min(1).max(60),
  max_width: z.number().int().min(64).max(1920),
  max_height: z.number().int().min(64).max(1920),
  max_buffers: z.number().int().min(1).max(8),
  preserve_aspect_ratio: z.literal(true),
});

export const CaptureSessionInfoSchema = z.object({
  session_id: z.string().min(1),
  window_id: z.string().min(1),
  window_title: z.string().nullable(),
  state: CaptureStateSchema,
  generation: z.number().int().nonnegative(),
  started_at: z.string(),
  source_revision: z.number().int().nonnegative(),
});

export const CaptureStatisticsSchema = z.object({
  capture_fps: z.number().nullable(),
  processing_fps: z.number().nullable(),
  preview_fps: z.number().nullable(),
  dropped_frames: z.number().int().nonnegative(),
  invalid_frames: z.number().int().nonnegative(),
  capture_latency_ms: z.number().nullable(),
  processing_latency_ms: z.number().nullable(),
  frame_age_ms: z.number().int().nonnegative().nullable(),
  buffer_usage: z.number().int().nonnegative(),
  buffer_capacity: z.number().int().nonnegative(),
  allocated_memory_bytes: z.number().nonnegative(),
  session_uptime_ms: z.number().int().nonnegative(),
  reconfigurations: z.number().int().nonnegative(),
  window_ms: z.number().int().nonnegative(),
});

export const CaptureCapabilitiesSchema = z.object({
  supported: z.boolean(),
  platform: z.string(),
  reason: z.string().nullable(),
  wgc_available: z.boolean(),
  d3d11_available: z.boolean(),
  profiles: z.array(CaptureProfileSchema),
  max_buffers: z.number().int().nonnegative(),
});

export const CaptureStatusSchema = z.object({
  contract_version: CaptureContractVersionSchema,
  state: CaptureStateSchema,
  session: CaptureSessionInfoSchema.nullable(),
  config_requested: CaptureConfigSchema,
  config_effective: CaptureConfigSchema,
  resource_state: ResourcePressureSchema,
  manual_paused: z.boolean(),
  revision: z.number().int().nonnegative(),
});

export const CaptureTransitionSchema = z.object({
  from: CaptureStateSchema.nullable(),
  to: CaptureStateSchema,
  reason: z.string(),
  at: z.string(),
  session_id: z.string().nullable(),
  revision: z.number().int().nonnegative(),
});

export const CaptureDiagnosticsSchema = z.object({
  contract_version: CaptureContractVersionSchema,
  status: CaptureStatusSchema,
  statistics: CaptureStatisticsSchema,
  event_history: z.array(CaptureTransitionSchema),
  recent_errors: z.array(z.string()),
  resource_state: ResourcePressureSchema,
});

export const CaptureEventKindSchema = z.enum([
  "state-changed",
  "statistics-updated",
  "configuration-changed",
  "source-lost",
  "error",
  "session-ended",
]);

export const CaptureEventPayloadSchema = z.object({
  event: CaptureEventKindSchema,
  revision: z.number().int().nonnegative(),
  session_id: z.string().nullable(),
  state: CaptureStateSchema.nullable(),
  statistics: CaptureStatisticsSchema.nullable(),
  config: CaptureConfigSchema.nullable(),
  reason: z.string().nullable(),
  at: z.string(),
});

export const PreviewFrameSchema = z.object({
  metadata: CaptureFrameMetadataSchema,
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  row_pitch: z.number().int().nonnegative(),
  bytes: z.array(z.number().int().min(0).max(255)),
});

export const CaptureConfigPairSchema = z.object({
  requested: CaptureConfigSchema,
  effective: CaptureConfigSchema,
});

export type CaptureFrameMetadataValidated = z.infer<typeof CaptureFrameMetadataSchema>;
export type CaptureConfigValidated = z.infer<typeof CaptureConfigSchema>;
export type CaptureSessionInfoValidated = z.infer<typeof CaptureSessionInfoSchema>;
export type CaptureStatisticsValidated = z.infer<typeof CaptureStatisticsSchema>;
export type CaptureCapabilitiesValidated = z.infer<typeof CaptureCapabilitiesSchema>;
export type CaptureStatusValidated = z.infer<typeof CaptureStatusSchema>;
export type CaptureTransitionValidated = z.infer<typeof CaptureTransitionSchema>;
export type CaptureDiagnosticsValidated = z.infer<typeof CaptureDiagnosticsSchema>;
export type CaptureEventPayloadValidated = z.infer<typeof CaptureEventPayloadSchema>;
export type PreviewFrameValidated = z.infer<typeof PreviewFrameSchema>;
export type CaptureConfigPairValidated = z.infer<typeof CaptureConfigPairSchema>;

// Garantia em tempo de compilação: os tipos inferidos dos schemas Zod devem
// ser atribuíveis às interfaces de src/types/capture.ts. Se um schema
// divergir do contrato Rust, o typecheck falha aqui.
type _AssertAssignable<T, U extends T> = true;
type _CheckFrame = _AssertAssignable<CaptureFrameMetadata, CaptureFrameMetadataValidated>;
type _CheckConfig = _AssertAssignable<CaptureConfig, CaptureConfigValidated>;
type _CheckSession = _AssertAssignable<CaptureSessionInfo, CaptureSessionInfoValidated>;
type _CheckStats = _AssertAssignable<CaptureStatistics, CaptureStatisticsValidated>;
type _CheckCapabilities = _AssertAssignable<CaptureCapabilities, CaptureCapabilitiesValidated>;
type _CheckStatus = _AssertAssignable<CaptureStatus, CaptureStatusValidated>;
type _CheckTransition = _AssertAssignable<CaptureTransition, CaptureTransitionValidated>;
type _CheckDiagnostics = _AssertAssignable<CaptureDiagnostics, CaptureDiagnosticsValidated>;
type _CheckEvent = _AssertAssignable<CaptureEventPayload, CaptureEventPayloadValidated>;
type _CheckPreview = _AssertAssignable<PreviewFrame, PreviewFrameValidated>;
type _CheckPair = _AssertAssignable<CaptureConfigPair, CaptureConfigPairValidated>;
