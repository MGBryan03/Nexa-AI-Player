// ---------------------------------------------------------------------------
// Tipos do Window Manager — Fase 07.
//
// Espelham os contratos Rust de src-tauri/src/windows/window_types.rs (fonte
// de verdade). Todos os campos usam snake_case, mesmo padrão dos contratos de
// recursos da Fase 06.2. O HWND nativo é exposto como número (u64) e a
// identidade da janela é o conjunto (HWND, PID, início do processo, geração
// interna) — nunca o título.
// ---------------------------------------------------------------------------

export type CoordinateUnit = "physical_px" | "logical_px";

export type CoordinateSystem = "screen" | "client";

export interface Bounds {
  x: number;
  y: number;
  width: number;
  height: number;
  unit: CoordinateUnit;
  coordinate_system: CoordinateSystem;
}

export type WindowAvailability =
  "AVAILABLE" | "MINIMIZED" | "HIDDEN" | "CLOAKED" | "UNAVAILABLE" | "LOST";

export type WindowTrackingState =
  | "UNSELECTED"
  | "VALIDATING"
  | "TRACKING"
  | "MINIMIZED"
  | "HIDDEN"
  | "UNAVAILABLE"
  | "LOST"
  | "ERROR";

export interface WindowIdentity {
  hwnd: number;
  pid: number;
  process_start_time: number;
  generation: number;
}

export interface WindowInfo {
  window_id: string;
  hwnd: number;
  pid: number;
  title: string;
  class_name: string;
  process_name: string | null;
  visible: boolean;
  minimized: boolean;
  maximized: boolean;
  focused: boolean;
  cloaked: boolean;
  window_bounds: Bounds;
  client_bounds: Bounds;
  monitor_id: string | null;
  dpi: number;
  scale_factor: number;
  last_updated: string;
  availability: WindowAvailability;
  identity: WindowIdentity;
}

export interface MonitorInfo {
  monitor_id: string;
  is_primary: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
  work_x: number;
  work_y: number;
  work_width: number;
  work_height: number;
  dpi: number;
  scale_factor: number;
  orientation: string | null;
  refresh_rate_hz: number | null;
}

export type WindowVisibilityFilter = "all" | "visible" | "minimized";

export interface WindowFilter {
  query?: string | null;
  monitor_id?: string | null;
  visibility?: WindowVisibilityFilter | null;
  include_cloaked?: boolean;
  include_untitled?: boolean;
}

export interface WindowListResponse {
  contract_version: string;
  revision: number;
  timestamp: string;
  windows: WindowInfo[];
  total: number;
  truncated: boolean;
}

export interface WindowSelection {
  window_id: string;
  state: WindowTrackingState;
  validated_at: string;
  revision: number;
}

export interface SelectedWindowInfo {
  selection: WindowSelection;
  window: WindowInfo;
  state: WindowTrackingState;
}

export interface WindowGeometryResponse {
  window_id: string;
  window_bounds: Bounds;
  client_bounds: Bounds;
  monitor_id: string | null;
  dpi: number;
  scale_factor: number;
}

export interface WindowManagerStatus {
  contract_version: string;
  state: string;
  revision: number;
  tracked_window_id: string | null;
  inventory_count: number;
  monitors_count: number;
  reconciliation_interval_ms: number;
  optional_discovery_suspended: boolean;
  hook_active: boolean;
  /** Estado de encerramento do hook (Fase 07.2, item 10): "idle" | "active" | "stopping" | "failed". */
  hook_shutdown_state: string;
  provider: string;
  last_error: string | null;
  /** Contexto de DPI Awareness verificado da thread de consulta (Fase 07.1, item 13). */
  dpi_awareness: string;
  /** Eventos nativos descartados por saturação da fila do hook (Fase 07.1, item 8). */
  hook_events_dropped: number;
}

export interface StateTransition {
  from: WindowTrackingState | null;
  to: WindowTrackingState;
  reason: string;
  at: string;
  window_id: string | null;
  revision: number;
}

export interface WindowDiagnostics {
  contract_version: string;
  status: WindowManagerStatus;
  event_history: StateTransition[];
  recent_errors: string[];
  resource_profile: string;
}

export type WindowEventKind =
  | "inventory-changed"
  | "selection-changed"
  | "geometry-changed"
  | "state-changed"
  | "monitor-changed"
  | "target-lost";

export interface WindowEventPayload {
  event: WindowEventKind;
  revision: number;
  window_id: string | null;
  state: WindowTrackingState | null;
  window: WindowInfo | null;
  windows: WindowInfo[] | null;
  monitors: MonitorInfo[] | null;
  at: string;
}
