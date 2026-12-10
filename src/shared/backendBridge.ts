import { HardwareMetricsResponseSchema } from "@/services/hardwareTypes";
import { z } from "zod";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { detectEnvironment } from "@/desktop/environment";
import type {
  ResourceBudgetResponse,
  ResourceDecisionsResponse,
  ResourceDiagnosticsResponse,
  ResourcePolicyConfig,
  ResourceProfilesResponse,
  ResourceStatusResponse,
  ResourceStreamSummary as ResourceStreamSummaryInterface,
  ResourceWorkloadsResponse,
} from "@/types/resources";

export function isTauriRuntime(): boolean {
  return detectEnvironment().environment === "tauri";
}

export const ConnectionStateSchema = z.enum([
  "DISCONNECTED",
  "STARTING",
  "CONNECTING",
  "CONNECTED",
  "RECONNECTING",
  "ERROR",
  "STOPPING",
]);

export type ConnectionState = z.infer<typeof ConnectionStateSchema>;

export const BackendDiagnosticIssueSchema = z.object({
  code: z.string(),
  severity: z.string(),
  title: z.string(),
  detail: z.string(),
  actionHint: z.string(),
});

export type BackendDiagnosticIssue = z.infer<typeof BackendDiagnosticIssueSchema>;

export const BackendLogEntrySchema = z.object({
  id: z.number(),
  timestampMs: z.number(),
  source: z.string(),
  level: z.string(),
  message: z.string(),
});

export type BackendLogEntry = z.infer<typeof BackendLogEntrySchema>;

// ---------------------------------------------------------------------------
// Contratos de recursos — Fase 06.2
// Espelham os schemas Pydantic de backend/app/schemas/resources.py (fonte de
// verdade). A versão do contrato é validada literalmente: um backend com
// versão diferente é rejeitado em vez de ser aceito com cast inseguro.
// ---------------------------------------------------------------------------

export const CONTRACT_VERSION = "0.8.1" as const;

export const ContractVersionSchema = z.literal(CONTRACT_VERSION);

export const ResourceOperationalStateSchema = z.enum([
  "INITIALIZING",
  "NORMAL",
  "CONSTRAINED",
  "DEGRADED",
  "CRITICAL",
  "RECOVERING",
  "PAUSED",
  "ERROR",
]);

export type ResourceOperationalState = z.infer<typeof ResourceOperationalStateSchema>;

export const OperationalProfileIdSchema = z.enum([
  "Minimal",
  "Low",
  "Balanced",
  "High",
  "Extreme",
  "Custom",
]);

export const ProfileSelectionModeSchema = z.enum(["Automatic", "Manual"]);

export const CPUPressureLevelSchema = z.enum([
  "Normal",
  "Moderada",
  "Elevada",
  "Crítica",
  "Saturada",
  "Desconhecida",
]);

export const VRAMPressureLevelSchema = z.enum([
  "Normal",
  "Moderada",
  "Elevada",
  "Crítica",
  "Esgotada",
  "Desconhecida",
]);

export const ThermalPolicyStateSchema = z.enum([
  "Normal",
  "Elevada",
  "Crítica",
  "Throttling",
  "Desconhecida",
]);

export const PowerPolicyModeSchema = z.enum([
  "ac_full",
  "battery_balanced",
  "battery_reduced",
  "battery_eco",
  "battery_critical_suspend",
  "conservative_unknown",
]);

export const TaskPrioritySchema = z.enum(["P0", "P1", "P2", "P3", "P4"]);

export const DecisionOutcomeStatusSchema = z.enum([
  "recommended",
  "applied",
  "rejected",
  "unsupported",
]);

export const SchedulerLifecycleStateSchema = z.enum([
  "INITIALIZING",
  "RUNNING",
  "PAUSED",
  "STOPPING",
  "STOPPED",
]);

export const RamPressureSchema = z.enum(["low", "moderate", "high", "critical"]);

export const HysteresisPolicyConfigSchema = z.object({
  evaluation_interval_seconds: z.number(),
  persistent_pressure_seconds: z.number(),
  recovery_window_seconds: z.number(),
  min_change_interval_seconds: z.number(),
  immediate_emergency_bypass: z.boolean(),
  cpu_reduce_threshold_percent: z.number(),
  cpu_recover_threshold_percent: z.number(),
  ram_reduce_threshold_percent: z.number(),
  ram_recover_threshold_percent: z.number(),
});

export const PowerPoliciesConfigSchema = z.object({
  on_ac_profile_cap: OperationalProfileIdSchema,
  battery_above_50_profile_cap: OperationalProfileIdSchema,
  battery_20_to_50_profile_cap: OperationalProfileIdSchema,
  battery_below_20_profile_cap: OperationalProfileIdSchema,
  battery_below_10_suspend_optional: z.boolean(),
  unknown_power_conservative: z.boolean(),
});

export const ThermalPoliciesConfigSchema = z.object({
  gpu_elevated_celsius: z.number(),
  gpu_critical_celsius: z.number(),
  cpu_elevated_celsius: z.number(),
  cpu_critical_celsius: z.number(),
});

export const CustomProfileOverridesSchema = z.object({
  target_fps: z.number().int(),
  resolution_width: z.number().int(),
  resolution_height: z.number().int(),
  max_workers: z.number().int(),
});

export const ResourcePolicyConfigSchema = z.object({
  contract_version: ContractVersionSchema,
  selection_mode: ProfileSelectionModeSchema,
  requested_profile: OperationalProfileIdSchema,
  windows_ram_reserve_mb: z.number().int(),
  vram_reserve_mb: z.number().int(),
  max_scheduler_queue_size: z.number().int(),
  max_decision_history: z.number().int(),
  hysteresis: HysteresisPolicyConfigSchema,
  power: PowerPoliciesConfigSchema,
  thermal: ThermalPoliciesConfigSchema,
  custom_profile: CustomProfileOverridesSchema,
});

export const ProfileTargetsConfigSchema = z.object({
  profile: OperationalProfileIdSchema,
  label: z.string(),
  description: z.string(),
  target_fps: z.number().int(),
  processing_resolution: z.string(),
  resolution_width: z.number().int(),
  resolution_height: z.number().int(),
  min_workers: z.number().int(),
  max_workers: z.number().int(),
  experimental: z.boolean(),
  configurable: z.boolean(),
});

export const RAMBudgetSnapshotSchema = z.object({
  total_mb: z.number(),
  os_available_mb: z.number(),
  used_total_mb: z.number(),
  nexa_rss_mb: z.number(),
  windows_reserve_mb: z.number(),
  nexa_additional_budget_mb: z.number(),
  allocated_internal_mb: z.number(),
  remaining_internal_budget_mb: z.number(),
  usage_percent: z.number(),
  pressure: RamPressureSchema,
  can_allocate_heavy: z.boolean(),
  reason: z.string(),
});

export const VRAMBudgetSnapshotSchema = z.object({
  available: z.boolean(),
  provider: z.string(),
  adapter_name: z.string().nullable(),
  total_dedicated_mb: z.number().nullable(),
  used_mb: z.number().nullable(),
  free_mb: z.number().nullable(),
  reserve_mb: z.number(),
  nexa_additional_budget_mb: z.number(),
  allocated_internal_mb: z.number(),
  remaining_internal_budget_mb: z.number(),
  pressure: VRAMPressureLevelSchema,
  recommended_behavior: z.string(),
  conservative_policy_active: z.boolean(),
  reason: z.string(),
});

export const CPUBudgetSnapshotSchema = z.object({
  logical_cores: z.number().int(),
  physical_cores: z.number().int().nullable(),
  instant_usage_percent: z.number(),
  moving_average_percent: z.number(),
  process_usage_percent: z.number(),
  pressure: CPUPressureLevelSchema,
  recommended_max_workers: z.number().int(),
  throttle_non_essential: z.boolean(),
  reason: z.string(),
});

export const ResourceBudgetResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  timestamp: z.string(),
  operational_state: ResourceOperationalStateSchema,
  effective_profile: OperationalProfileIdSchema,
  cpu: CPUBudgetSnapshotSchema,
  ram: RAMBudgetSnapshotSchema,
  vram: VRAMBudgetSnapshotSchema,
  target_fps: z.number().int(),
  processing_resolution: z.string(),
  allowed_workers: z.number().int(),
  optional_workloads_paused: z.boolean(),
});

export const ThermalAssessmentSnapshotSchema = z.object({
  state: ThermalPolicyStateSchema,
  reliable_sensors_count: z.number().int(),
  highest_celsius: z.number().nullable(),
  highest_component: z.string().nullable(),
  throttling_detected: z.boolean(),
  is_stale: z.boolean(),
  recommended_action: z.string(),
  reason: z.string(),
});

export const PowerAssessmentSnapshotSchema = z.object({
  mode: PowerPolicyModeSchema,
  on_ac_power: z.boolean().nullable(),
  battery_present: z.boolean().nullable(),
  battery_percent: z.number().nullable(),
  power_plan: z.string().nullable(),
  profile_cap: OperationalProfileIdSchema,
  suspend_optional_recommended: z.boolean(),
  reason: z.string(),
});

export const ResourceDecisionRecordSchema = z.object({
  decision_id: z.string(),
  timestamp: z.string(),
  origin: z.string(),
  reason: z.string(),
  previous_profile: OperationalProfileIdSchema,
  recommended_profile: OperationalProfileIdSchema,
  applied_profile: OperationalProfileIdSchema,
  outcome: DecisionOutcomeStatusSchema,
  evidence: z.array(z.string()),
  result_summary: z.string(),
  recovery_condition: z.string(),
});

export const ConsumerModuleEntrySchema = z.object({
  module_id: z.string(),
  display_name: z.string(),
  planned_phase: z.string(),
  implemented: z.boolean(),
  operational: z.boolean(),
  priority: TaskPrioritySchema,
  // Fase 08.1 — o registro do visual_capture devolve também os estados
  // do ciclo de vida da sessão (INACTIVE/INITIALIZING/SUSPENDED).
  state: z.enum([
    "PLANNED_NOT_IMPLEMENTED",
    "READY",
    "ACTIVE",
    "THROTTLED",
    "PAUSED",
    "INACTIVE",
    "INITIALIZING",
    "SUSPENDED",
  ]),
  requested_ram_mb: z.number(),
  granted_ram_mb: z.number(),
  requested_vram_mb: z.number(),
  granted_vram_mb: z.number(),
  // Fase 08.3 (item 10) — VRAM concedida a partir de estimativa (não
  // medida) e geração da sessão de captura que originou o registro.
  vram_estimated: z.boolean().optional().default(false),
  session_generation: z.number().int().nullable().optional().default(null),
  // Fase 08.4 (item 7.2) — revisão da concessão de orçamento, cunhada
  // pelo Resource Management Engine (0 = nenhuma concessão cunhada ainda).
  // O frontend a repassa ao Rust para ordenar concessões.
  budget_revision: z.number().int().nonnegative().optional().default(0),
  supports_load_reduction: z.boolean(),
  supports_cancellation: z.boolean(),
});

/**
 * Fase 08.1 (item 11) — estados do ciclo de vida de uma sessão de
 * captura visual, espelho de `VisualCaptureState` do backend Python
 * (`backend/app/schemas/resources.py`). O frontend informa o estado
 * real da sessão ao Resource Registry por
 * `POST /api/v1/resources/consumers/visual_capture/state`.
 */
export const VisualCaptureStateSchema = z.enum([
  "INACTIVE",
  "INITIALIZING",
  "ACTIVE",
  "SUSPENDED",
  "ENDED",
]);

export type VisualCaptureState = z.infer<typeof VisualCaptureStateSchema>;

export const VisualCaptureStateRequestSchema = z.object({
  state: VisualCaptureStateSchema,
  ram_mb: z.number().nonnegative().default(0),
  vram_mb: z.number().nonnegative().default(0),
  session_id: z.string().nullable().default(null),
  // Fase 08.3 (item 10) — opcionais, compatíveis com o contrato anterior:
  // `vram_estimated` marca a VRAM como estimativa (nunca 0 como ausência
  // de consumo); `session_generation` permite ao backend descartar uma
  // transição atrasada de sessão anterior. O envio efetivo destes campos
  // depende de `resourcesApi` repassá-los (ver relatório da Fase 08.3).
  vram_estimated: z.boolean().optional().default(false),
  session_generation: z.number().int().nonnegative().nullable().optional().default(null),
});

/**
 * Fase 09.2 (§8) — mesmo formato do contrato da captura: o overlay
 * negocia como consumidor P3 próprio (`floating_overlay`), nunca
 * reutilizando a concessão da captura. `session_id` é o ID da sessão de
 * overlay (`ovl-...`) e `session_generation` é a geração dessa sessão —
 * o backend descarta transições atrasadas de uma sessão anterior.
 */
export const FloatingOverlayStateRequestSchema = z.object({
  state: VisualCaptureStateSchema,
  ram_mb: z.number().nonnegative().default(0),
  vram_mb: z.number().nonnegative().default(0),
  session_id: z.string().nullable().default(null),
  vram_estimated: z.boolean().optional().default(false),
  session_generation: z.number().int().nonnegative().nullable().optional().default(null),
});

export const SchedulerStatsSnapshotSchema = z.object({
  lifecycle_state: SchedulerLifecycleStateSchema,
  max_queue_size: z.number().int(),
  max_concurrency: z.number().int(),
  max_p0_concurrency: z.number().int(),
  queued_tasks: z.number().int(),
  running_tasks: z.number().int(),
  active_p0_tasks: z.number().int(),
  completed_tasks: z.number().int(),
  cancelled_tasks: z.number().int(),
  rejected_backpressure_tasks: z.number().int(),
  admission_denied_tasks: z.number().int(),
  timed_out_tasks: z.number().int(),
  reserved_ram_mb: z.number(),
  reserved_vram_mb: z.number(),
  last_admission_reason: z.string().nullable(),
  queue_by_priority: z.record(z.string(), z.number().int()),
  accepting_optional_workloads: z.boolean(),
});

export const ResourceStatusResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  timestamp: z.string(),
  operational_state: ResourceOperationalStateSchema,
  selection_mode: ProfileSelectionModeSchema,
  hardware_tier: z.string(),
  requested_profile: OperationalProfileIdSchema,
  recommended_profile: OperationalProfileIdSchema,
  effective_profile: OperationalProfileIdSchema,
  target_fps: z.number().int(),
  processing_resolution: z.string(),
  allowed_workers: z.number().int(),
  optional_workloads_paused: z.boolean(),
  restriction_reasons: z.array(z.string()),
  cpu_pressure: CPUPressureLevelSchema,
  ram_pressure: RamPressureSchema,
  vram_pressure: VRAMPressureLevelSchema,
  thermal: ThermalAssessmentSnapshotSchema,
  power: PowerAssessmentSnapshotSchema,
  scheduler: SchedulerStatsSnapshotSchema,
  last_evaluation_duration_ms: z.number(),
  evaluation_count: z.number().int(),
});

export const ResourceProfilesResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  selection_mode: ProfileSelectionModeSchema,
  hardware_tier: z.string(),
  requested_profile: OperationalProfileIdSchema,
  effective_profile: OperationalProfileIdSchema,
  profiles: z.array(ProfileTargetsConfigSchema),
});

export const ResourceDecisionsResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  total_recorded: z.number().int(),
  max_history: z.number().int(),
  decisions: z.array(ResourceDecisionRecordSchema),
});

export const ResourceWorkloadsResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  consumers: z.array(ConsumerModuleEntrySchema),
  scheduler: SchedulerStatsSnapshotSchema,
});

export const ResourceDiagnosticsResponseSchema = z.object({
  contract_version: ContractVersionSchema,
  timestamp: z.string(),
  operational_state: ResourceOperationalStateSchema,
  engine_running: z.boolean(),
  evaluation_interval_seconds: z.number(),
  last_evaluation_duration_ms: z.number(),
  avg_evaluation_duration_ms: z.number(),
  evaluation_count: z.number().int(),
  nvml_available: z.boolean(),
  reliable_thermal_sensors: z.number().int(),
  telemetry_stale: z.boolean(),
  hysteresis_active_hold: z.boolean(),
  seconds_since_last_profile_change: z.number(),
  persistent_pressure_duration_seconds: z.number(),
  recovery_stable_duration_seconds: z.number(),
  safety_guarantees: z.array(z.string()),
});

export const ResourceStreamSummarySchema = z.object({
  contract_version: ContractVersionSchema,
  operational_state: ResourceOperationalStateSchema,
  selection_mode: ProfileSelectionModeSchema,
  hardware_tier: z.string(),
  requested_profile: OperationalProfileIdSchema,
  effective_profile: OperationalProfileIdSchema,
  target_fps: z.number().int(),
  processing_resolution: z.string(),
  allowed_workers: z.number().int(),
  optional_workloads_paused: z.boolean(),
  cpu_moving_average_percent: z.number(),
  cpu_pressure: CPUPressureLevelSchema,
  ram_available_mb: z.number(),
  nexa_ram_budget_mb: z.number(),
  ram_pressure: RamPressureSchema,
  vram_available: z.boolean(),
  vram_free_mb: z.number().nullable(),
  nexa_vram_budget_mb: z.number(),
  vram_pressure: VRAMPressureLevelSchema,
  thermal_state: ThermalPolicyStateSchema,
  highest_temp_celsius: z.number().nullable(),
  power_mode: PowerPolicyModeSchema,
  session_id: z.string().default(""),
  evaluation_sequence: z.number().int().default(0),
  is_stale: z.boolean().default(false),
  // Fase 08.3 (item 7) — indicadores da cadeia de telemetria (opcionais:
  // backends anteriores não os enviam). Permitem localizar em qual etapa
  // a informação deixa de avançar no Windows.
  last_hardware_sample_sequence: z.number().int().nullable().default(null),
  last_hardware_sample_age_seconds: z.number().nullable().default(null),
  last_evaluation_at: z.string().nullable().default(null),
  last_stream_summary_served_at: z.string().nullable().default(null),
  restriction_reasons: z.array(z.string()),
  recent_decisions: z.array(ResourceDecisionRecordSchema),
  budget: ResourceBudgetResponseSchema.nullable().default(null),
  scheduler: SchedulerStatsSnapshotSchema.nullable().default(null),
});

export const ProfileSelectRequestSchema = z
  .object({
    mode: ProfileSelectionModeSchema,
    profile: OperationalProfileIdSchema.optional(),
    custom_profile: CustomProfileOverridesSchema.optional(),
  })
  .refine((v) => v.mode !== "Manual" || v.profile !== undefined, {
    message: "Quando mode='Manual', o campo 'profile' é obrigatório.",
  });

export const ResourcePolicyUpdateRequestSchema = z.object({
  windows_ram_reserve_mb: z.number().int().min(512).max(32768).optional(),
  vram_reserve_mb: z.number().int().min(128).max(16384).optional(),
  hysteresis: HysteresisPolicyConfigSchema.optional(),
  power: PowerPoliciesConfigSchema.optional(),
  thermal: ThermalPoliciesConfigSchema.optional(),
  custom_profile: CustomProfileOverridesSchema.optional(),
});

export type ProfileSelectRequest = z.infer<typeof ProfileSelectRequestSchema>;
export type ResourcePolicyUpdateRequest = z.infer<typeof ResourcePolicyUpdateRequestSchema>;

export type ResourceStreamSummary = z.infer<typeof ResourceStreamSummarySchema>;
export type ResourceStatusResponseValidated = z.infer<typeof ResourceStatusResponseSchema>;
export type ResourceBudgetResponseValidated = z.infer<typeof ResourceBudgetResponseSchema>;
export type ResourcePolicyConfigValidated = z.infer<typeof ResourcePolicyConfigSchema>;
export type ResourceProfilesResponseValidated = z.infer<typeof ResourceProfilesResponseSchema>;
export type ResourceWorkloadsResponseValidated = z.infer<typeof ResourceWorkloadsResponseSchema>;
export type ResourceDecisionsResponseValidated = z.infer<typeof ResourceDecisionsResponseSchema>;
export type ResourceDiagnosticsResponseValidated = z.infer<
  typeof ResourceDiagnosticsResponseSchema
>;

// Garantia em tempo de compilação: os tipos inferidos dos schemas Zod devem
// ser atribuíveis às interfaces de src/types/resources.ts. Se um schema
// divergir do contrato Pydantic, o typecheck falha aqui.
type _AssertAssignable<T, U extends T> = true;
type _CheckStatus = _AssertAssignable<ResourceStatusResponse, ResourceStatusResponseValidated>;
type _CheckBudget = _AssertAssignable<ResourceBudgetResponse, ResourceBudgetResponseValidated>;
type _CheckPolicy = _AssertAssignable<ResourcePolicyConfig, ResourcePolicyConfigValidated>;
type _CheckProfiles = _AssertAssignable<
  ResourceProfilesResponse,
  ResourceProfilesResponseValidated
>;
type _CheckWorkloads = _AssertAssignable<
  ResourceWorkloadsResponse,
  ResourceWorkloadsResponseValidated
>;
type _CheckDecisions = _AssertAssignable<
  ResourceDecisionsResponse,
  ResourceDecisionsResponseValidated
>;
type _CheckDiagnostics = _AssertAssignable<
  ResourceDiagnosticsResponse,
  ResourceDiagnosticsResponseValidated
>;
type _CheckStream = _AssertAssignable<ResourceStreamSummaryInterface, ResourceStreamSummary>;

export const HardwareMetricsSnapshotSchema = z.object({
  cpu_percent: z.number(),
  cpu_per_core: z.array(z.number()).optional().default([]),
  ram_percent: z.number(),
  ram_used_mb: z.number(),
  ram_total_mb: z.number(),
  disk_percent: z.number(),
  disk_used_gb: z.number(),
  disk_total_gb: z.number(),
  gpu: z
    .object({
      status: z.string(),
      reason: z.string().optional(),
    })
    .passthrough(),
  timestamp: z.string(),
  stale: z.boolean(),
});

export type HardwareMetricsSnapshot = z.infer<typeof HardwareMetricsSnapshotSchema>;

function normalizeTelemetryEnvelope(raw: unknown): unknown {
  if (!raw || typeof raw !== "object") return raw;
  const pkt = { ...(raw as Record<string, unknown>) };
  const rawMetrics = pkt["metrics"];
  const isMetricsStale =
    rawMetrics && typeof rawMetrics === "object" && "cache" in rawMetrics
      ? Boolean((rawMetrics as { cache?: { is_stale?: boolean } }).cache?.is_stale)
      : rawMetrics && typeof rawMetrics === "object" && "stale" in rawMetrics
        ? Boolean((rawMetrics as { stale?: boolean }).stale)
        : false;

  if (!pkt["health"] || typeof pkt["health"] !== "object") {
    pkt["health"] = {
      status: "ok",
      version: typeof pkt["protocol_version"] === "string" ? pkt["protocol_version"] : "0.8.1",
      uptime_seconds: 0,
      monitoring_enabled: true,
      stale: isMetricsStale,
    };
  }

  if (rawMetrics && typeof rawMetrics === "object" && !("cpu_percent" in rawMetrics)) {
    // Formato aninhado do backend Python (SystemMetricsResponse): cpu /
    // ram / disk / gpu aninhados. Tipado explicitamente — sem `any`.
    type NestedMetrics = {
      cpu?: { usage_percent?: unknown; per_core_percent?: unknown };
      ram?: { usage_percent?: unknown; used_mb?: unknown; total_mb?: unknown };
      disk?: { usage_percent?: unknown; used_gb?: unknown; total_gb?: unknown };
      gpu?: { status?: unknown; state?: unknown; [key: string]: unknown };
    };
    const m = rawMetrics as NestedMetrics;
    pkt["metrics"] = {
      cpu_percent: Number(m.cpu?.usage_percent ?? 0),
      cpu_per_core: Array.isArray(m.cpu?.per_core_percent) ? m.cpu.per_core_percent : [],
      ram_percent: Number(m.ram?.usage_percent ?? 0),
      ram_used_mb: Number(m.ram?.used_mb ?? 0),
      ram_total_mb: Number(m.ram?.total_mb ?? 0),
      disk_percent: Number(m.disk?.usage_percent ?? 0),
      disk_used_gb: Number(m.disk?.used_gb ?? 0),
      disk_total_gb: Number(m.disk?.total_gb ?? 0),
      gpu:
        m.gpu && typeof m.gpu === "object"
          ? { status: String(m.gpu.status ?? m.gpu.state ?? "unknown"), ...m.gpu }
          : { status: "unavailable" },
      timestamp: typeof pkt["timestamp"] === "string" ? pkt["timestamp"] : new Date().toISOString(),
      stale: isMetricsStale,
    };
  }

  return pkt;
}

export const TelemetryPacketSchema = z.preprocess(
  normalizeTelemetryEnvelope,
  z.object({
    type: z.literal("telemetry"),
    timestamp: z.string(),
    // Fase 08.3 (item 7) — sequência da amostra de hardware do envelope
    // (== metrics.cache.sample_sequence no backend) e sessão do backend.
    // Opcionais: envelopes antigos não os trazem; sem eles, a detecção
    // de perda/inversão de pacotes fica indisponível (não inventada).
    sequence: z.number().int().optional(),
    instance_id: z.string().optional(),
    health: z
      .object({
        status: z.string(),
        version: z.string(),
        uptime_seconds: z.number(),
        monitoring_enabled: z.boolean(),
        stale: z.boolean(),
      })
      .passthrough(),
    metrics: HardwareMetricsSnapshotSchema.nullable(),
    hardware: HardwareMetricsResponseSchema.nullable().optional(),
    resources: ResourceStreamSummarySchema.nullable().optional(),
  }),
);

export type TelemetryPacket = z.infer<typeof TelemetryPacketSchema>;

export const BackendBridgeSnapshotSchema = z.object({
  state: ConnectionStateSchema,
  managedPid: z.number().nullable(),
  instanceId: z.string().nullable().optional().default(null),
  backendVersion: z.string().nullable(),
  expectedVersion: z.string(),
  host: z.string(),
  port: z.number(),
  httpLatencyMs: z.number().nullable(),
  wsConnected: z.boolean(),
  reconnectAttempts: z.number(),
  lastError: BackendDiagnosticIssueSchema.nullable(),
  lastTelemetry: z.unknown().nullable(),
  lastUpdatedMs: z.number(),
});

export type BackendBridgeSnapshot = z.infer<typeof BackendBridgeSnapshotSchema>;

export const SystemInfoSchema = z
  .object({
    os: z.string(),
    os_release: z.string(),
    architecture: z.string(),
    python_version: z.string(),
    cpu_logical_cores: z.number(),
    cpu_physical_cores: z.number().nullable(),
    ram_total_gb: z.number(),
    gpu: z
      .object({
        status: z.string(),
        reason: z.string().optional(),
      })
      .passthrough(),
  })
  .passthrough();

export type SystemInfoPayload = z.infer<typeof SystemInfoSchema>;

export const ServiceDescriptorSchema = z.object({
  name: z.string(),
  status: z.string(),
  enabled: z.boolean(),
  active_in_phase: z.boolean(),
  description: z.string(),
});

export const ServicesRegistrySchema = z.object({
  services: z.array(ServiceDescriptorSchema),
});

export type ServiceDescriptor = z.infer<typeof ServiceDescriptorSchema>;

export function createDisconnectedSnapshot(): BackendBridgeSnapshot {
  return {
    state: "DISCONNECTED",
    managedPid: null,
    instanceId: null,
    backendVersion: null,
    expectedVersion: "0.8.1",
    host: "127.0.0.1",
    port: 8765,
    httpLatencyMs: null,
    wsConnected: false,
    reconnectAttempts: 0,
    lastError: null,
    lastTelemetry: null,
    lastUpdatedMs: Date.now(),
  };
}

export function parseTelemetryPacket(raw: unknown): TelemetryPacket | null {
  const res = TelemetryPacketSchema.safeParse(raw);
  return res.success ? res.data : null;
}

export async function invokeBackendStatus(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_status");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendStart(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_start");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendStop(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_stop");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendRestart(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_restart");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendFetchSystemInfo(): Promise<SystemInfoPayload | null> {
  if (!isTauriRuntime()) return null;
  const raw = await invoke<unknown>("backend_fetch", { endpoint: "/api/v1/system/info" });
  const parsed = SystemInfoSchema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}

export async function invokeBackendFetchServices(): Promise<ServiceDescriptor[]> {
  if (!isTauriRuntime()) return [];
  const raw = await invoke<unknown>("backend_fetch", { endpoint: "/api/v1/services" });
  const parsed = ServicesRegistrySchema.safeParse(raw);
  return parsed.success ? parsed.data.services : [];
}

export async function invokeBackendLogs(limit = 150): Promise<BackendLogEntry[]> {
  if (!isTauriRuntime()) return [];
  const raw = await invoke<unknown>("backend_logs", { limit });
  const parsed = z.array(BackendLogEntrySchema).safeParse(raw);
  return parsed.success ? parsed.data : [];
}

export async function subscribeBackendEvents(handlers: {
  onState: (snapshot: BackendBridgeSnapshot) => void;
  onTelemetry: (packet: TelemetryPacket) => void;
  onLog: (entry: BackendLogEntry) => void;
  /**
   * Fase 08.3 (item 7) — chamado quando um evento chega fora do contrato
   * e é descartado (nunca quebra a assinatura). `where` é o nome do
   * evento (`nexa://telemetry`, ...); sem ele, rejeições de contrato
   * seriam invisíveis no diagnóstico.
   */
  onContractError?: (where: string, detail: string) => void;
}): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];

  unlisteners.push(
    await listen<unknown>("nexa://backend-state", (event) => {
      const parsed = BackendBridgeSnapshotSchema.safeParse(event.payload);
      if (parsed.success) handlers.onState(parsed.data);
      else
        handlers.onContractError?.(
          "nexa://backend-state",
          parsed.error.issues.map((i) => i.message).join("; "),
        );
    }),
  );

  unlisteners.push(
    await listen<unknown>("nexa://telemetry", (event) => {
      const parsed = TelemetryPacketSchema.safeParse(event.payload);
      if (parsed.success) handlers.onTelemetry(parsed.data);
      else
        handlers.onContractError?.(
          "nexa://telemetry",
          parsed.error.issues.map((i) => i.message).join("; "),
        );
    }),
  );

  unlisteners.push(
    await listen<unknown>("nexa://backend-log", (event) => {
      const parsed = BackendLogEntrySchema.safeParse(event.payload);
      if (parsed.success) handlers.onLog(parsed.data);
      else
        handlers.onContractError?.(
          "nexa://backend-log",
          parsed.error.issues.map((i) => i.message).join("; "),
        );
    }),
  );

  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

export function buildSanitizedDiagnosticsReport(params: {
  snapshot: BackendBridgeSnapshot;
  systemInfo: SystemInfoPayload | null;
  services: ServiceDescriptor[];
  logs: BackendLogEntry[];
}): string {
  const report = {
    generatedAt: new Date().toISOString(),
    appVersion: "0.9.2",
    runtime: isTauriRuntime() ? "tauri-desktop" : "browser-preview",
    connection: {
      state: params.snapshot.state,
      host: params.snapshot.host,
      port: params.snapshot.port,
      managedPid: params.snapshot.managedPid,
      instanceId: params.snapshot.instanceId ?? null,
      backendVersion: params.snapshot.backendVersion,
      expectedVersion: params.snapshot.expectedVersion,
      httpLatencyMs: params.snapshot.httpLatencyMs,
      wsConnected: params.snapshot.wsConnected,
      reconnectAttempts: params.snapshot.reconnectAttempts,
      lastError: params.snapshot.lastError,
    },
    hardwareSummary: params.systemInfo
      ? {
          os: params.systemInfo.os,
          osRelease: params.systemInfo.os_release,
          architecture: params.systemInfo.architecture,
          pythonVersion: params.systemInfo.python_version,
          cpuLogicalCores: params.systemInfo.cpu_logical_cores,
          ramTotalGb: params.systemInfo.ram_total_gb,
          gpuStatus: params.systemInfo.gpu.status,
        }
      : null,
    services: params.services.map((s) => ({
      name: s.name,
      status: s.status,
      activeInPhase: s.active_in_phase,
    })),
    recentSanitizedLogs: params.logs.slice(-50),
  };
  return JSON.stringify(report, null, 2);
}
