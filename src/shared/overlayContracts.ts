// ---------------------------------------------------------------------------
// Contratos Zod do Overlay Manager — Fase 09.
// Espelham os contratos Rust de src-tauri/src/overlay/overlay_types.rs
// (fonte de verdade; o backend Rust está sendo escrito em paralelo — os
// nomes de campos seguem as seções 19 e 20 do PDF da Fase 09 e as
// suposições estão registradas no relatório de entrega). Métricas
// indisponíveis são `nullable()` — nunca zero como substituto.
// ---------------------------------------------------------------------------

import { z } from "zod";
import { CaptureStateSchema, ResourcePressureSchema } from "@/shared/captureContracts";
import type {
  OverlayAuthorizationIdentity,
  OverlayCapabilities,
  OverlayConfig,
  OverlayConfigPair,
  OverlayDiagnostics,
  OverlayEventPayload,
  OverlayGeometry,
  OverlayMode,
  OverlayMonitorInfo,
  OverlayPositionRequest,
  OverlaySessionInfo,
  OverlaySnapshot,
  OverlayStatus,
} from "@/types/overlay";

export const OVERLAY_CONTRACT_VERSION = "0.9.2" as const;

export const OverlayContractVersionSchema = z.literal(OVERLAY_CONTRACT_VERSION);

export const OverlayStateSchema = z.enum([
  "UNAVAILABLE",
  "IDLE",
  "VALIDATING",
  "INITIALIZING",
  "VISIBLE",
  "INTERACTIVE",
  "HIDDEN",
  "SUSPENDED",
  "REPOSITIONING",
  "STOPPING",
  "STOPPED",
  "ERROR",
]);

export const OverlayModeSchema = z.enum(["Informative", "Interactive", "Compact"]);

export const OverlayThemeSchema = z.enum(["dark", "light"]);

// Fase 09.1: o Rust também emite "none" (efeitos reduzidos sob
// DEGRADED — `overlay_config.rs`); "full" é valor solicitado do
// frontend (o Rust não o valida na entrada: `config_from_ipc` não
// lê `animations` — é campo efetivo do Rust).
export const OverlayAnimationsSchema = z.enum(["minimal", "full", "none"]);

export const OverlayAnchorSchema = z.enum([
  "top-left",
  "top-center",
  "top-right",
  "middle-left",
  "center",
  "middle-right",
  "bottom-left",
  "bottom-center",
  "bottom-right",
  "custom",
]);

export const OverlaySourceStatusSchema = z.enum([
  "AVAILABLE",
  "UNAVAILABLE",
  "MINIMIZED",
  "CLOSED",
]);

export const OverlayPanelsSchema = z.object({
  capture: z.boolean(),
  hardware: z.boolean(),
  resources: z.boolean(),
  diagnostics: z.boolean(),
});

/**
 * Limites da seção 15: opacidade 0–100, margem ≥ 0, escala visual
 * 50–200. Validação ESTRITA: fora dos limites, a configuração é
 * rejeitada (nunca aceita em silêncio). Para normalização explícita
 * (clamp) use `normalizeOverlayConfig` — o caminho de UI que prefere
 * corrigir em vez de rejeitar.
 */
export const OverlayConfigSchema = z.object({
  theme: OverlayThemeSchema,
  opacity: z.number().int().min(0).max(100),
  anchor: OverlayAnchorSchema,
  margin_px: z.number().int().min(0).max(512),
  visual_scale: z.number().int().min(50).max(200),
  mode: OverlayModeSchema,
  panels: OverlayPanelsSchema,
  animations: OverlayAnimationsSchema,
  auto_start: z.boolean(),
});

export const OverlayConfigPairSchema = z.object({
  requested: OverlayConfigSchema,
  effective: OverlayConfigSchema,
});

export const OverlayRectSchema = z.object({
  x: z.number(),
  y: z.number(),
  width: z.number().nonnegative(),
  height: z.number().nonnegative(),
});

export const OverlayGeometrySchema = z.object({
  x: z.number(),
  y: z.number(),
  width: z.number().nonnegative(),
  height: z.number().nonnegative(),
  physical_x: z.number(),
  physical_y: z.number(),
  physical_width: z.number().nonnegative(),
  physical_height: z.number().nonnegative(),
  scale_factor: z.number().positive(),
  monitor_id: z.string().nullable(),
  monitor_name: z.string().nullable(),
  // Fase 09.1 (§10.2): `null` sem monitor confiável — nunca o
  // 1920×1080 inventado.
  work_area: OverlayRectSchema.nullable(),
  anchor: OverlayAnchorSchema,
  margin_px: z.number().int().nonnegative(),
  revision: z.number().int().nonnegative(),
  within_work_area: z.boolean(),
});

export const OverlayPositionRequestSchema = z.object({
  anchor: OverlayAnchorSchema,
  margin_px: z.number().int().min(0).max(512).optional(),
  offset_x: z.number().nullable().optional(),
  offset_y: z.number().nullable().optional(),
});

export const OverlaySessionInfoSchema = z.object({
  session_id: z.string().min(1),
  generation: z.number().int().nonnegative(),
  window_id: z.string().min(1),
  window_title: z.string().nullable(),
  selection_generation: z.number().int().nonnegative(),
  // Fase 09.1 (§13.2): tipo da sessão e identidade do processo dono
  // da origem. Opcionais para compatibilidade com fixtures antigas.
  kind: z.enum(["diagnostic", "capture_bound"]).optional(),
  process_start_time: z.number().nonnegative().optional(),
  capture_session_id: z.string().nullable(),
  capture_session_generation: z.number().int().nonnegative().nullable(),
  geometry_revision: z.number().int().nonnegative(),
  config_revision: z.number().int().nonnegative(),
  created_at: z.string(),
  state: OverlayStateSchema,
});

export const OverlayCapabilitiesSchema = z.object({
  supported: z.boolean(),
  reason: z.string().nullable(),
  multi_monitor: z.boolean(),
  dpi_aware: z.boolean(),
  transparent_window: z.boolean(),
  max_update_hz: z.number().nonnegative(),
  vision_manager_enabled: z.boolean(),
});

export const OverlayHardwareMetricsSchema = z.object({
  cpu_name: z.string().nullable(),
  cpu_percent: z.number().nullable(),
  gpu_name: z.string().nullable(),
  gpu_percent: z.number().nullable(),
  ram_percent: z.number().nullable(),
  ram_used_mb: z.number().nullable(),
  ram_total_mb: z.number().nullable(),
  vram_used_mb: z.number().nullable(),
  vram_total_mb: z.number().nullable(),
  cpu_temperature_celsius: z.number().nullable(),
  gpu_temperature_celsius: z.number().nullable(),
});

export const OverlayCaptureMetricsSchema = z.object({
  capture_fps: z.number().nullable(),
  processing_fps: z.number().nullable(),
  preview_fps: z.number().nullable(),
  capture_latency_ms: z.number().nullable(),
  processing_latency_ms: z.number().nullable(),
  frame_age_ms: z.number().nullable(),
  buffer_usage: z.number().int().nonnegative().nullable(),
  buffer_capacity: z.number().int().nonnegative().nullable(),
});

export const OverlayMetricFreshnessSchema = z.object({
  source: z.string(),
  available: z.boolean(),
  stale: z.boolean(),
  age_ms: z.number().int().nonnegative().nullable(),
});

/**
 * Contrato do snapshot (seção 13): `sequence` monotônica dentro da
 * sessão/generation e `generation` para invalidar snapshots de sessões
 * anteriores. A ordenação é feita pela store (`isStaleSnapshot`); o
 * contrato só garante o formato.
 */
export const OverlaySnapshotSchema = z.object({
  overlay_session_id: z.string().min(1),
  generation: z.number().int().nonnegative(),
  sequence: z.number().int().nonnegative(),
  timestamp: z.string(),
  source_status: OverlaySourceStatusSchema,
  capture_state: CaptureStateSchema.nullable(),
  resource_pressure: ResourcePressureSchema,
  hardware: OverlayHardwareMetricsSchema,
  capture: OverlayCaptureMetricsSchema,
  data_age_ms: z.number().nonnegative(),
  telemetry_stale: z.boolean(),
  telemetry_available: z.boolean(),
  // Fase 09.1 (§17): proveniência/idade/disponibilidade independentes
  // por conjunto de métricas. Opcional para compatibilidade com
  // fixtures antigas; o Rust sempre envia.
  freshness: z
    .object({
      hardware: OverlayMetricFreshnessSchema,
      capture: OverlayMetricFreshnessSchema,
      resource: OverlayMetricFreshnessSchema,
    })
    .optional(),
  warnings: z.array(z.string()),
});

export const OverlayStatusSchema = z.object({
  state: OverlayStateSchema,
  session: OverlaySessionInfoSchema.nullable(),
  config_requested: OverlayConfigSchema,
  config_effective: OverlayConfigSchema,
  geometry: OverlayGeometrySchema.nullable(),
  visible: z.boolean(),
  mode: OverlayModeSchema,
  resource_pressure: ResourcePressureSchema,
  telemetry_unavailable: z.boolean(),
  effective_update_hz: z.number().nullable(),
  state_reason: z.string(),
  revision: z.number().int().nonnegative(),
});

export const OverlayMonitorInfoSchema = z.object({
  monitor_id: z.string().min(1),
  name: z.string(),
  scale_factor: z.number().positive(),
  is_primary: z.boolean(),
  work_area: OverlayRectSchema,
});

export const OverlayDiagnosticsSchema = z.object({
  state: OverlayStateSchema,
  session: z
    .object({
      session_id: z.string().min(1),
      generation: z.number().int().nonnegative(),
      window_id: z.string().min(1),
      window_title: z.string().nullable(),
    })
    .nullable(),
  telemetry_available: z.boolean(),
  telemetry_stale: z.boolean(),
  snapshot_age_ms: z.number().nonnegative().nullable(),
  events_discarded: z.number().int().nonnegative(),
  // Fase 09.2 (§11): contadores reais do agendador/consulta — construídos
  // ≠ emitidos (a dedução semântica pode emitir menos que a frequência
  // configurada). Opcionais para compatibilidade com fixtures antigas.
  snapshots_built: z.number().int().nonnegative().optional(),
  snapshots_emitted: z.number().int().nonnegative().optional(),
  snapshots_coalesced: z.number().int().nonnegative().optional(),
  cache_hits: z.number().int().nonnegative().optional(),
  native_hardware_reads: z.number().int().nonnegative().optional(),
  rejected_snapshots: z.number().int().nonnegative().optional(),
  authorization_checks: z.number().int().nonnegative().optional(),
  configured_update_hz: z.number().nullable().optional(),
  observed_update_hz: z.number().nullable().optional(),
  // Fase 09.1 (§11, §19): posição validada, estado do encerramento e
  // timeouts de join. Opcionais para compatibilidade com fixtures antigas.
  geometry_validated: z.boolean().optional(),
  shutdown_state: z.string().optional(),
  shutdown_timeouts: z.number().int().nonnegative().optional(),
  last_error: z.string().nullable(),
  monitors: z.array(OverlayMonitorInfoSchema),
  scale_factor: z.number().positive().nullable(),
  effective_update_hz: z.number().nullable(),
  revision: z.number().int().nonnegative(),
});

// Fase 09.2 (§8.2): resultado explícito da aplicação de uma concessão
// do overlay — descarte ou rejeição nunca parecem sucesso.
export const OverlayGrantOutcomeSchema = z.enum(["applied", "discarded", "rejected"]);
export type OverlayGrantOutcome = z.infer<typeof OverlayGrantOutcomeSchema>;

export const OverlaySetResourceBudgetResponseSchema = z.object({
  outcome: OverlayGrantOutcomeSchema,
  grant_state: z.enum(["UNKNOWN", "NEGOTIATED", "LOCAL_FALLBACK"]),
});
export type OverlaySetResourceBudgetResponse = z.infer<
  typeof OverlaySetResourceBudgetResponseSchema
>;

export const OverlayRequestAdmissionResponseSchema = z.object({
  admission_id: z.string().min(1),
  window_id: z.string().min(1),
});
export type OverlayRequestAdmissionResponse = z.infer<
  typeof OverlayRequestAdmissionResponseSchema
>;

export const OverlayAuthorizationIdentitySchema = z.object({
  overlay_session_id: z.string().min(1),
  generation: z.number().int().nonnegative(),
  window_id: z.string().min(1),
  selection_generation: z.number().int().nonnegative(),
  // Fase 09.1 (§13.2): tipo da sessão. Opcional para compatibilidade
  // com fixtures antigas.
  kind: z.enum(["diagnostic", "capture_bound"]).optional(),
  capture_session_id: z.string().nullable(),
  capture_session_generation: z.number().int().nonnegative().nullable(),
  authorized: z.boolean(),
});

const OverlayEventBaseSchema = z.object({
  session_id: z.string().nullable(),
  generation: z.number().int().nonnegative(),
  revision: z.number().int().nonnegative(),
  at: z.string(),
});

/** Eventos `overlay://*` (seção 20), união discriminada por `event`. */
export const OverlayEventPayloadSchema = z.discriminatedUnion("event", [
  OverlayEventBaseSchema.extend({
    event: z.literal("state-changed"),
    state: OverlayStateSchema,
    reason: z.string(),
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("snapshot-updated"),
    sequence: z.number().int().nonnegative(),
    snapshot: OverlaySnapshotSchema,
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("geometry-changed"),
    geometry: OverlayGeometrySchema,
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("configuration-changed"),
    config: OverlayConfigSchema,
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("authorization-revoked"),
    reason: z.string(),
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("resource-constrained"),
    pressure: ResourcePressureSchema,
    effective_update_hz: z.number().nullable(),
    reason: z.string(),
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("session-ended"),
    reason: z.string(),
  }),
  OverlayEventBaseSchema.extend({
    event: z.literal("error"),
    reason: z.string(),
  }),
]);

// ---------------------------------------------------------------------------
// Utilitários puros (testáveis) — ordenação e normalização.
// ---------------------------------------------------------------------------

function clampInt(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.min(max, Math.max(min, Math.round(value)));
}

/**
 * Normalização EXPLÍCITA de uma configuração fora dos limites (seção 26:
 * "opacidade fora dos limites — rejeitada ou normalizada"): opacidade
 * presa a 0–100, escala visual a 50–200, margem a 0–512. O caminho de
 * produção (`overlayService.updateConfig`) REJEITA em vez de normalizar
 * em silêncio; esta função existe para o caminho de UI que prefere
 * corrigir o valor digitado e mostrar o resultado ao usuário.
 */
export function normalizeOverlayConfig(config: OverlayConfig): OverlayConfig {
  return {
    ...config,
    opacity: clampInt(config.opacity, 0, 100),
    margin_px: clampInt(config.margin_px, 0, 512),
    visual_scale: clampInt(config.visual_scale, 50, 200),
  };
}

/** Opacidade presa a 0–100 (normalização pontual, sem tocar o resto). */
export function normalizeOverlayOpacity(opacity: number): number {
  return clampInt(opacity, 0, 100);
}

/**
 * Ordenação de snapshots (seção 13): dentro da mesma sessão, geração
 * menor é antiga; na mesma geração, sequência menor ou igual é antiga
 * ou repetida (snapshots repetidos são coalescidos, nunca republicados).
 * Outra sessão: só vale se o timestamp for posterior ao último aceito.
 */
export function isStaleSnapshot(prev: OverlaySnapshot, next: OverlaySnapshot): boolean {
  if (prev.overlay_session_id === next.overlay_session_id) {
    if (next.generation < prev.generation) return true;
    if (next.generation === prev.generation && next.sequence <= prev.sequence) return true;
    return false;
  }
  return Date.parse(next.timestamp) <= Date.parse(prev.timestamp);
}

/**
 * Ordenação de geometria: revisão menor que a aceita é defasada e deve
 * ser descartada (seção 26.2 — "geometria defasada").
 */
export function isStaleGeometry(prevRevision: number, nextRevision: number): boolean {
  return nextRevision <= prevRevision;
}

/**
 * A identidade de autorização VIGENTE autoriza o snapshot/evento quando
 * TODOS estes itens valem — mesma sessão de overlay, mesma geração,
 * mesma origem e mesma geração de seleção — e a autorização vigente
 * afirma `authorized`. Espelha `isAuthorizedFor` da `useVisionStore`
 * (Fase 08.6, item 7.2). Um evento cuja sessão foi revogada, ou cuja
 * geração mudou entre validação e entrega, é descartado no momento da
 * entrega.
 */
export function isAuthorizedForSnapshot(
  identity: OverlayAuthorizationIdentity,
  snapshot: OverlaySnapshot,
  windowId: string,
  selectionGeneration: number,
): boolean {
  if (!identity.authorized) return false;
  if (identity.overlay_session_id !== snapshot.overlay_session_id) return false;
  if (identity.generation !== snapshot.generation) return false;
  if (identity.window_id !== windowId) return false;
  if (identity.selection_generation !== selectionGeneration) return false;
  return true;
}

// Garantia em tempo de compilação: os tipos inferidos dos schemas Zod
// devem ser atribuíveis às interfaces de src/types/overlay.ts.
type _AssertAssignable<T, U extends T> = true;
type _CheckCapabilities = _AssertAssignable<
  OverlayCapabilities,
  z.infer<typeof OverlayCapabilitiesSchema>
>;
type _CheckConfig = _AssertAssignable<OverlayConfig, z.infer<typeof OverlayConfigSchema>>;
type _CheckConfigPair = _AssertAssignable<
  OverlayConfigPair,
  z.infer<typeof OverlayConfigPairSchema>
>;
type _CheckGeometry = _AssertAssignable<OverlayGeometry, z.infer<typeof OverlayGeometrySchema>>;
type _CheckPosition = _AssertAssignable<
  OverlayPositionRequest,
  z.infer<typeof OverlayPositionRequestSchema>
>;
type _CheckSession = _AssertAssignable<
  OverlaySessionInfo,
  z.infer<typeof OverlaySessionInfoSchema>
>;
type _CheckSnapshot = _AssertAssignable<OverlaySnapshot, z.infer<typeof OverlaySnapshotSchema>>;
type _CheckStatus = _AssertAssignable<OverlayStatus, z.infer<typeof OverlayStatusSchema>>;
type _CheckDiagnostics = _AssertAssignable<
  OverlayDiagnostics,
  z.infer<typeof OverlayDiagnosticsSchema>
>;
type _CheckMonitor = _AssertAssignable<
  OverlayMonitorInfo,
  z.infer<typeof OverlayMonitorInfoSchema>
>;
type _CheckIdentity = _AssertAssignable<
  OverlayAuthorizationIdentity,
  z.infer<typeof OverlayAuthorizationIdentitySchema>
>;
type _CheckEvent = _AssertAssignable<
  OverlayEventPayload,
  z.infer<typeof OverlayEventPayloadSchema>
>;
type _CheckMode = _AssertAssignable<OverlayMode, z.infer<typeof OverlayModeSchema>>;
