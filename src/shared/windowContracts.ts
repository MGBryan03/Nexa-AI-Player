// ---------------------------------------------------------------------------
// Contratos Zod do Window Manager — Fase 07.
// Espelham os contratos Rust de src-tauri/src/windows/window_types.rs (fonte
// de verdade). A versão do contrato é validada literalmente: uma resposta com
// versão diferente é rejeitada em vez de ser aceita com cast inseguro.
// ---------------------------------------------------------------------------

import { z } from "zod";
import type {
  MonitorInfo,
  SelectedWindowInfo,
  StateTransition,
  WindowDiagnostics,
  WindowEventPayload,
  WindowGeometryResponse,
  WindowInfo,
  WindowListResponse,
  WindowManagerStatus,
} from "@/types/windows";

export const WINDOW_CONTRACT_VERSION = "0.7.2" as const;

export const WindowContractVersionSchema = z.literal(WINDOW_CONTRACT_VERSION);

export const CoordinateUnitSchema = z.enum(["physical_px", "logical_px"]);

export const CoordinateSystemSchema = z.enum(["screen", "client"]);

export const BoundsSchema = z.object({
  x: z.number().int(),
  y: z.number().int(),
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  unit: CoordinateUnitSchema,
  coordinate_system: CoordinateSystemSchema,
});

export const WindowAvailabilitySchema = z.enum([
  "AVAILABLE",
  "MINIMIZED",
  "HIDDEN",
  "CLOAKED",
  "UNAVAILABLE",
  "LOST",
]);

export const WindowTrackingStateSchema = z.enum([
  "UNSELECTED",
  "VALIDATING",
  "TRACKING",
  "MINIMIZED",
  "HIDDEN",
  "UNAVAILABLE",
  "LOST",
  "ERROR",
]);

export const WindowIdentitySchema = z.object({
  hwnd: z.number().int().nonnegative(),
  pid: z.number().int().nonnegative(),
  // FILETIME (u64, ~1,33e17) excede o intervalo de inteiro seguro do JS
  // (2^53): o frontend o trata como número opaco, sem cálculo ou
  // comparação exata — a validação real da identidade é do Rust.
  process_start_time: z.number().nonnegative(),
  generation: z.number().int().nonnegative(),
});

export const WindowInfoSchema = z.object({
  window_id: z.string().min(1),
  hwnd: z.number().int().nonnegative(),
  pid: z.number().int().nonnegative(),
  title: z.string(),
  class_name: z.string(),
  process_name: z.string().nullable(),
  visible: z.boolean(),
  minimized: z.boolean(),
  maximized: z.boolean(),
  focused: z.boolean(),
  cloaked: z.boolean(),
  window_bounds: BoundsSchema,
  client_bounds: BoundsSchema,
  monitor_id: z.string().nullable(),
  dpi: z.number().int().positive(),
  scale_factor: z.number().positive(),
  last_updated: z.string(),
  availability: WindowAvailabilitySchema,
  identity: WindowIdentitySchema,
});

export const MonitorInfoSchema = z.object({
  monitor_id: z.string().min(1),
  is_primary: z.boolean(),
  x: z.number().int(),
  y: z.number().int(),
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  work_x: z.number().int(),
  work_y: z.number().int(),
  work_width: z.number().int().nonnegative(),
  work_height: z.number().int().nonnegative(),
  dpi: z.number().int().positive(),
  scale_factor: z.number().positive(),
  orientation: z.string().nullable(),
  refresh_rate_hz: z.number().int().positive().nullable(),
});

export const WindowFilterSchema = z.object({
  query: z.string().nullable().optional(),
  monitor_id: z.string().nullable().optional(),
  visibility: z.enum(["all", "visible", "minimized"]).nullable().optional(),
  include_cloaked: z.boolean().optional(),
  include_untitled: z.boolean().optional(),
});

export const WindowListResponseSchema = z.object({
  contract_version: WindowContractVersionSchema,
  revision: z.number().int().nonnegative(),
  timestamp: z.string(),
  windows: z.array(WindowInfoSchema),
  total: z.number().int().nonnegative(),
  truncated: z.boolean(),
});

export const WindowSelectionSchema = z.object({
  window_id: z.string().min(1),
  state: WindowTrackingStateSchema,
  validated_at: z.string(),
  revision: z.number().int().nonnegative(),
});

export const SelectedWindowInfoSchema = z.object({
  selection: WindowSelectionSchema,
  window: WindowInfoSchema,
  state: WindowTrackingStateSchema,
});

export const WindowGeometryResponseSchema = z.object({
  window_id: z.string().min(1),
  window_bounds: BoundsSchema,
  client_bounds: BoundsSchema,
  monitor_id: z.string().nullable(),
  dpi: z.number().int().positive(),
  scale_factor: z.number().positive(),
});

export const WindowManagerStatusSchema = z.object({
  contract_version: WindowContractVersionSchema,
  state: z.string().min(1),
  revision: z.number().int().nonnegative(),
  tracked_window_id: z.string().nullable(),
  inventory_count: z.number().int().nonnegative(),
  monitors_count: z.number().int().nonnegative(),
  reconciliation_interval_ms: z.number().int().nonnegative(),
  optional_discovery_suspended: z.boolean(),
  hook_active: z.boolean(),
  // Fase 07.2 (item 10): estado de encerramento do hook — "idle" (nunca
  // iniciado ou encerramento confirmado), "active", "stopping"
  // (encerramento solicitado, não confirmado) ou "failed".
  hook_shutdown_state: z.string(),
  provider: z.string(),
  last_error: z.string().nullable(),
  // Fase 07.1: contexto de DPI Awareness (item 13) e eventos descartados
  // por saturação da fila do hook (item 8).
  dpi_awareness: z.string(),
  hook_events_dropped: z.number().int().nonnegative(),
});

export const StateTransitionSchema = z.object({
  from: WindowTrackingStateSchema.nullable(),
  to: WindowTrackingStateSchema,
  reason: z.string(),
  at: z.string(),
  window_id: z.string().nullable(),
  revision: z.number().int().nonnegative(),
});

export const WindowDiagnosticsSchema = z.object({
  contract_version: WindowContractVersionSchema,
  status: WindowManagerStatusSchema,
  event_history: z.array(StateTransitionSchema),
  recent_errors: z.array(z.string()),
  resource_profile: z.string(),
});

export const WindowEventKindSchema = z.enum([
  "inventory-changed",
  "selection-changed",
  "geometry-changed",
  "state-changed",
  "monitor-changed",
  "target-lost",
]);

export const WindowEventPayloadSchema = z.object({
  event: WindowEventKindSchema,
  revision: z.number().int().nonnegative(),
  window_id: z.string().nullable(),
  state: WindowTrackingStateSchema.nullable(),
  window: WindowInfoSchema.nullable(),
  windows: z.array(WindowInfoSchema).nullable(),
  monitors: z.array(MonitorInfoSchema).nullable(),
  at: z.string(),
});

export type WindowInfoValidated = z.infer<typeof WindowInfoSchema>;
export type MonitorInfoValidated = z.infer<typeof MonitorInfoSchema>;
export type WindowListResponseValidated = z.infer<typeof WindowListResponseSchema>;
export type SelectedWindowInfoValidated = z.infer<typeof SelectedWindowInfoSchema>;
export type WindowGeometryResponseValidated = z.infer<typeof WindowGeometryResponseSchema>;
export type WindowManagerStatusValidated = z.infer<typeof WindowManagerStatusSchema>;
export type StateTransitionValidated = z.infer<typeof StateTransitionSchema>;
export type WindowDiagnosticsValidated = z.infer<typeof WindowDiagnosticsSchema>;
export type WindowEventPayloadValidated = z.infer<typeof WindowEventPayloadSchema>;

// Garantia em tempo de compilação: os tipos inferidos dos schemas Zod devem
// ser atribuíveis às interfaces de src/types/windows.ts. Se um schema
// divergir do contrato Rust, o typecheck falha aqui.
type _AssertAssignable<T, U extends T> = true;
type _CheckWindowInfo = _AssertAssignable<WindowInfo, WindowInfoValidated>;
type _CheckMonitorInfo = _AssertAssignable<MonitorInfo, MonitorInfoValidated>;
type _CheckList = _AssertAssignable<WindowListResponse, WindowListResponseValidated>;
type _CheckSelected = _AssertAssignable<SelectedWindowInfo, SelectedWindowInfoValidated>;
type _CheckGeometry = _AssertAssignable<WindowGeometryResponse, WindowGeometryResponseValidated>;
type _CheckStatus = _AssertAssignable<WindowManagerStatus, WindowManagerStatusValidated>;
type _CheckTransition = _AssertAssignable<StateTransition, StateTransitionValidated>;
type _CheckDiagnostics = _AssertAssignable<WindowDiagnostics, WindowDiagnosticsValidated>;
type _CheckEvent = _AssertAssignable<WindowEventPayload, WindowEventPayloadValidated>;
