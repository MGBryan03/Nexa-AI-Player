export type ResourceOperationalState =
  | "INITIALIZING"
  | "NORMAL"
  | "CONSTRAINED"
  | "DEGRADED"
  | "CRITICAL"
  | "RECOVERING"
  | "PAUSED"
  | "ERROR";

export type OperationalProfileId = "Minimal" | "Low" | "Balanced" | "High" | "Extreme" | "Custom";

export type ProfileSelectionMode = "Automatic" | "Manual";

export interface ProfileTargetsConfig {
  profile: OperationalProfileId;
  label: string;
  description: string;
  target_fps: number;
  processing_resolution: string;
  resolution_width: number;
  resolution_height: number;
  min_workers: number;
  max_workers: number;
  experimental: boolean;
  configurable: boolean;
}

export interface CustomProfileOverrides {
  target_fps: number;
  resolution_width: number;
  resolution_height: number;
  max_workers: number;
}

export interface RAMBudgetSnapshot {
  total_mb: number;
  os_available_mb: number;
  used_total_mb: number;
  nexa_rss_mb: number;
  windows_reserve_mb: number;
  nexa_additional_budget_mb: number;
  allocated_internal_mb: number;
  remaining_internal_budget_mb: number;
  usage_percent: number;
  pressure: "low" | "moderate" | "high" | "critical";
  can_allocate_heavy: boolean;
  reason: string;
}

export interface VRAMBudgetSnapshot {
  available: boolean;
  provider: string;
  adapter_name: string | null;
  total_dedicated_mb: number | null;
  used_mb: number | null;
  free_mb: number | null;
  reserve_mb: number;
  nexa_additional_budget_mb: number;
  allocated_internal_mb: number;
  remaining_internal_budget_mb: number;
  pressure: string;
  recommended_behavior: string;
  conservative_policy_active: boolean;
  reason: string;
}

export interface CPUBudgetSnapshot {
  logical_cores: number;
  physical_cores: number | null;
  instant_usage_percent: number;
  moving_average_percent: number;
  process_usage_percent: number;
  pressure: string;
  recommended_max_workers: number;
  throttle_non_essential: boolean;
  reason: string;
}

export interface ResourceBudgetResponse {
  contract_version: string;
  timestamp: string;
  operational_state: ResourceOperationalState;
  effective_profile: OperationalProfileId;
  cpu: CPUBudgetSnapshot;
  ram: RAMBudgetSnapshot;
  vram: VRAMBudgetSnapshot;
  target_fps: number;
  processing_resolution: string;
  allowed_workers: number;
  optional_workloads_paused: boolean;
}

export interface ThermalAssessmentSnapshot {
  state: string;
  reliable_sensors_count: number;
  highest_celsius: number | null;
  highest_component: string | null;
  throttling_detected: boolean;
  is_stale: boolean;
  recommended_action: string;
  reason: string;
}

export interface PowerAssessmentSnapshot {
  mode: string;
  on_ac_power: boolean | null;
  battery_present: boolean | null;
  battery_percent: number | null;
  power_plan: string | null;
  profile_cap: OperationalProfileId;
  suspend_optional_recommended: boolean;
  reason: string;
}

export interface ResourceDecisionRecord {
  decision_id: string;
  timestamp: string;
  origin: string;
  reason: string;
  previous_profile: OperationalProfileId;
  recommended_profile: OperationalProfileId;
  applied_profile: OperationalProfileId;
  outcome: "recommended" | "applied" | "rejected" | "unsupported";
  evidence: string[];
  result_summary: string;
  recovery_condition: string;
}

export interface ConsumerModuleEntry {
  module_id: string;
  display_name: string;
  planned_phase: string;
  implemented: boolean;
  operational: boolean;
  priority: string;
  state: string;
  requested_ram_mb: number;
  granted_ram_mb: number;
  requested_vram_mb: number;
  granted_vram_mb: number;
  /**
   * Fase 08.3 (item 10) — a VRAM concedida é estimativa (não medida);
   * espelho do `ConsumerModuleEntrySchema` (`backendBridge.ts`).
   */
  vram_estimated?: boolean;
  /**
   * Fase 08.3 (item 10) — geração da sessão de captura que originou o
   * registro; espelho do `ConsumerModuleEntrySchema`.
   */
  session_generation?: number | null;
  /**
   * Fase 08.4 (item 7.2) — revisão da concessão de orçamento, cunhada
   * pelo Resource Management Engine e incrementada a cada mudança da
   * concessão; 0 = nenhuma concessão cunhada ainda. O frontend a repassa
   * ao Rust (`capture_set_resource_budget`) para ordenar concessões.
   * Espelho do `ConsumerModuleEntrySchema`.
   */
  budget_revision?: number;
  supports_load_reduction: boolean;
  supports_cancellation: boolean;
}

export type SchedulerLifecycleState =
  "INITIALIZING" | "RUNNING" | "PAUSED" | "STOPPING" | "STOPPED";

/** Fase 08.1 (item 11) — estados do ciclo de vida da captura visual. */
export type VisualCaptureState = "INACTIVE" | "INITIALIZING" | "ACTIVE" | "SUSPENDED" | "ENDED";

export interface SchedulerStatsSnapshot {
  lifecycle_state: SchedulerLifecycleState;
  max_queue_size: number;
  max_concurrency: number;
  max_p0_concurrency: number;
  queued_tasks: number;
  running_tasks: number;
  active_p0_tasks: number;
  completed_tasks: number;
  cancelled_tasks: number;
  rejected_backpressure_tasks: number;
  admission_denied_tasks: number;
  timed_out_tasks: number;
  reserved_ram_mb: number;
  reserved_vram_mb: number;
  last_admission_reason: string | null;
  queue_by_priority: Record<string, number>;
  accepting_optional_workloads: boolean;
}

export interface ResourceStatusResponse {
  contract_version: string;
  timestamp: string;
  operational_state: ResourceOperationalState;
  selection_mode: ProfileSelectionMode;
  hardware_tier: string;
  requested_profile: OperationalProfileId;
  recommended_profile: OperationalProfileId;
  effective_profile: OperationalProfileId;
  target_fps: number;
  processing_resolution: string;
  allowed_workers: number;
  optional_workloads_paused: boolean;
  restriction_reasons: string[];
  cpu_pressure: string;
  ram_pressure: "low" | "moderate" | "high" | "critical";
  vram_pressure: string;
  thermal: ThermalAssessmentSnapshot;
  power: PowerAssessmentSnapshot;
  scheduler: SchedulerStatsSnapshot;
  last_evaluation_duration_ms: number;
  evaluation_count: number;
}

export interface ResourceProfilesResponse {
  contract_version: string;
  selection_mode: ProfileSelectionMode;
  hardware_tier: string;
  requested_profile: OperationalProfileId;
  effective_profile: OperationalProfileId;
  profiles: ProfileTargetsConfig[];
}

export interface ResourceDecisionsResponse {
  contract_version: string;
  total_recorded: number;
  max_history: number;
  decisions: ResourceDecisionRecord[];
}

export interface ResourceWorkloadsResponse {
  contract_version: string;
  consumers: ConsumerModuleEntry[];
  scheduler: SchedulerStatsSnapshot;
}

export interface HysteresisPolicyConfig {
  evaluation_interval_seconds: number;
  persistent_pressure_seconds: number;
  recovery_window_seconds: number;
  min_change_interval_seconds: number;
  immediate_emergency_bypass: boolean;
  cpu_reduce_threshold_percent: number;
  cpu_recover_threshold_percent: number;
  ram_reduce_threshold_percent: number;
  ram_recover_threshold_percent: number;
}

export interface PowerPoliciesConfig {
  on_ac_profile_cap: OperationalProfileId;
  battery_above_50_profile_cap: OperationalProfileId;
  battery_20_to_50_profile_cap: OperationalProfileId;
  battery_below_20_profile_cap: OperationalProfileId;
  battery_below_10_suspend_optional: boolean;
  unknown_power_conservative: boolean;
}

export interface ThermalPoliciesConfig {
  gpu_elevated_celsius: number;
  gpu_critical_celsius: number;
  cpu_elevated_celsius: number;
  cpu_critical_celsius: number;
}

export interface ResourcePolicyConfig {
  contract_version: string;
  selection_mode: ProfileSelectionMode;
  requested_profile: OperationalProfileId;
  windows_ram_reserve_mb: number;
  vram_reserve_mb: number;
  max_scheduler_queue_size: number;
  max_decision_history: number;
  hysteresis: HysteresisPolicyConfig;
  power: PowerPoliciesConfig;
  thermal: ThermalPoliciesConfig;
  custom_profile: CustomProfileOverrides;
}

export interface ResourceDiagnosticsResponse {
  contract_version: string;
  timestamp: string;
  operational_state: ResourceOperationalState;
  engine_running: boolean;
  evaluation_interval_seconds: number;
  last_evaluation_duration_ms: number;
  avg_evaluation_duration_ms: number;
  evaluation_count: number;
  nvml_available: boolean;
  reliable_thermal_sensors: number;
  telemetry_stale: boolean;
  hysteresis_active_hold: boolean;
  seconds_since_last_profile_change: number;
  persistent_pressure_duration_seconds: number;
  recovery_stable_duration_seconds: number;
  safety_guarantees: string[];
}

export interface ResourceStreamSummary {
  contract_version: string;
  operational_state: ResourceOperationalState;
  selection_mode: ProfileSelectionMode;
  hardware_tier: string;
  requested_profile: OperationalProfileId;
  effective_profile: OperationalProfileId;
  target_fps: number;
  processing_resolution: string;
  allowed_workers: number;
  optional_workloads_paused: boolean;
  cpu_moving_average_percent: number;
  cpu_pressure: string;
  ram_available_mb: number;
  nexa_ram_budget_mb: number;
  ram_pressure: "low" | "moderate" | "high" | "critical";
  vram_available: boolean;
  vram_free_mb: number | null;
  nexa_vram_budget_mb: number;
  vram_pressure: string;
  thermal_state: string;
  highest_temp_celsius: number | null;
  power_mode: string;
  session_id: string;
  evaluation_sequence: number;
  is_stale: boolean;
  restriction_reasons: string[];
  recent_decisions: ResourceDecisionRecord[];
  budget: ResourceBudgetResponse | null;
  scheduler: SchedulerStatsSnapshot | null;
}
