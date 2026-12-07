export type ResourceOperationalState =
  | 'INITIALIZING'
  | 'NORMAL'
  | 'CONSTRAINED'
  | 'DEGRADED'
  | 'CRITICAL'
  | 'RECOVERING'
  | 'PAUSED'
  | 'ERROR';

export type OperationalProfileId =
  | 'Minimal'
  | 'Low'
  | 'Balanced'
  | 'High'
  | 'Extreme'
  | 'Custom';

export type ProfileSelectionMode = 'Automatic' | 'Manual';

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
  pressure: 'low' | 'moderate' | 'high' | 'critical';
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
  outcome: 'recommended' | 'applied' | 'rejected' | 'unsupported';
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
}

export interface SchedulerStatsSnapshot {
  max_queue_size: number;
  queued_tasks: number;
  running_tasks: number;
  completed_tasks: number;
  cancelled_tasks: number;
  rejected_backpressure_tasks: number;
  timed_out_tasks: number;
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
  ram_pressure: 'low' | 'moderate' | 'high' | 'critical';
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

export interface ResourcePolicyConfig {
  contract_version: string;
  selection_mode: ProfileSelectionMode;
  requested_profile: OperationalProfileId;
  windows_ram_reserve_mb: number;
  vram_reserve_mb: number;
  max_scheduler_queue_size: number;
  max_decision_history: number;
  custom_profile: CustomProfileOverrides;
}