import { z } from "zod";

export const CapabilityStateSchema = z.enum([
  "AVAILABLE",
  "UNAVAILABLE",
  "UNSUPPORTED",
  "NOT_IMPLEMENTED",
  "DEGRADED",
  "ERROR",
  "DISABLED",
  "STALE",
]);

export type CapabilityState = z.infer<typeof CapabilityStateSchema>;

export const HardwareProfileTierSchema = z.enum([
  "Minimal",
  "Low",
  "Balanced",
  "High",
  "Extreme",
]);

export type HardwareProfileTier = z.infer<typeof HardwareProfileTierSchema>;

export const GPUAdapterTypeSchema = z.enum([
  "dedicated",
  "integrated",
  "virtual",
  "unknown",
]);

export type GPUAdapterType = z.infer<typeof GPUAdapterTypeSchema>;

export interface CapabilityEntry {
  capability_id: string;
  category: string;
  display_name: string;
  state: CapabilityState;
  provider: string;
  reason: string | null;
  last_checked_at: string;
  contract_version: string;
}

export interface HardwareCapabilitiesResponse {
  contract_version: string;
  revision: number;
  is_stale: boolean;
  stale_reason: string | null;
  updated_at: string;
  summary_by_state: Record<string, number>;
  capabilities: CapabilityEntry[];
}

export const HardwareProfileAssessmentSchema = z.object({
  tier: HardwareProfileTierSchema,
  ram_total_gb: z.number(),
  dedicated_vram_gb: z.number().nullable(),
  primary_gpu_name: z.string().nullable(),
  bottlenecks: z.array(z.string()),
  guidance: z.string(),
  advisory_only: z.boolean(),
});

export type HardwareProfileAssessment = z.infer<typeof HardwareProfileAssessmentSchema>;

export interface GPUAdapterInfo {
  adapter_id: string;
  name: string;
  vendor: string;
  adapter_type: GPUAdapterType;
  driver_version: string | null;
  dedicated_vram_mb: number | null;
  shared_system_memory_mb?: number | null;
  provider: string;
  state: CapabilityState;
  state_reason: string | null;
  inference_candidate: boolean;
}

export const GPUAdapterMetricsSchema = z.object({
  adapter_id: z.string().min(1),
  name: z.string(),
  vendor: z.string(),
  adapter_type: GPUAdapterTypeSchema,
  provider: z.string(),
  state: CapabilityStateSchema,
  state_reason: z.string().nullable().optional().default(null),
  vram_total_mb: z.number().nullable().optional().default(null),
  vram_used_mb: z.number().nullable().optional().default(null),
  vram_usage_percent: z.number().nullable().optional().default(null),
  gpu_utilization_percent: z.number().nullable().optional().default(null),
  temperature_celsius: z.number().nullable().optional().default(null),
  power_watts: z.number().nullable().optional().default(null),
  throttling: z.boolean().nullable().optional().default(null),
  throttle_reasons: z.array(z.string()).optional().default([]),
}).passthrough();

export type GPUAdapterMetrics = z.infer<typeof GPUAdapterMetricsSchema>;

export interface CUDACapabilitiesInfo {
  state: CapabilityState;
  nvidia_gpu_detected: boolean;
  driver_version: string | null;
  nvml_operational: boolean;
  cuda_driver_compatible: boolean;
  cuda_driver_version: string | null;
  compute_capability: string | null;
  cuda_toolkit_installed: boolean;
  inference_runtime_available: boolean;
  validation_note: string;
}

export const StorageVolumeInfoSchema = z.object({
  volume_id: z.string().optional(),
  mount_point: z.string().optional(),
  mountpoint: z.string().optional(),
  device: z.string().optional(),
  filesystem: z.string().nullable().optional(),
  media_type: z.string().nullable().optional(),
  total_gb: z.number().optional(),
  used_gb: z.number().optional(),
  free_gb: z.number().optional(),
  total_bytes: z.number().optional(),
  used_bytes: z.number().optional(),
  free_bytes: z.number().optional(),
  usage_percent: z.number().optional(),
  state: CapabilityStateSchema.optional(),
}).passthrough();

export type StorageVolumeInfo = z.infer<typeof StorageVolumeInfoSchema>;

export const StorageMetricsSummarySchema = z.object({
  state: CapabilityStateSchema.optional(),
  io_state: CapabilityStateSchema.optional(),
  volumes: z.array(StorageVolumeInfoSchema),
  read_bytes_per_sec: z.number().nullable().optional(),
  write_bytes_per_sec: z.number().nullable().optional(),
}).passthrough();

export type StorageMetricsSummary = z.infer<typeof StorageMetricsSummarySchema>;

export interface HardwareInfoResponse {
  contract_version: string;
  revision: number;
  is_stale: boolean;
  stale_reason: string | null;
  discovered_at: string;
  cpu: {
    vendor: string;
    model: string;
    architecture: string;
    physical_cores: number | null;
    logical_cores: number;
    max_freq_mhz: number | null;
  };
  gpus: GPUAdapterInfo[];
  primary_gpu_id: string | null;
  ram_total_mb: number;
  storage_volumes?: StorageVolumeInfo[];
  cuda: CUDACapabilitiesInfo;
  profile: HardwareProfileAssessment;
}

export const HardwareMetricsResponseSchema = z.object({
  contract_version: z.string().min(1),
  timestamp: z.string().min(1),
  sample_sequence: z.number().int().min(1),
  sample_age_seconds: z.number().min(0),
  is_stale: z.boolean(),
  cpu: z.object({
    usage_percent: z.number(),
    current_freq_mhz: z.number().nullable().optional().default(null),
    temperature_celsius: z.number().nullable().optional().default(null),
    temperature_state: CapabilityStateSchema,
  }).passthrough(),
  gpus: z.array(GPUAdapterMetricsSchema),
  primary_gpu_id: z.string().nullable().optional().default(null),
  ram: z.object({
    total_mb: z.number(),
    used_mb: z.number(),
    usage_percent: z.number(),
    memory_pressure: z.enum(["low", "moderate", "high", "critical"]),
    nexa_processes: z.object({
      python_backend_rss_mb: z.number(),
      rust_host_rss_mb: z.number().nullable().optional().default(null),
      webview_rss_mb: z.number().nullable().optional().default(null),
      nexa_aggregate_rss_mb: z.number(),
    }).passthrough(),
  }).passthrough(),
  storage: StorageMetricsSummarySchema.optional(),
  thermal: z.object({
    is_stale: z.boolean(),
    throttling_detected: z.boolean().nullable().optional().default(null),
    sensors: z.array(z.object({
      sensor_id: z.string().min(1),
      label: z.string(),
      component: z.enum(["cpu", "gpu", "storage", "system"]),
      source_type: z.enum(["cpu_package", "acpi_thermal_zone", "gpu_core", "storage_smart", "unknown"]).nullable().optional(),
      state: CapabilityStateSchema,
      temperature_celsius: z.number().nullable().optional().default(null),
      throttle_limit_celsius: z.number().nullable().optional(),
      throttling: z.boolean().nullable().optional(),
      throttle_reasons: z.array(z.string()).optional(),
      provider: z.string(),
      reason: z.string().nullable().optional().default(null),
    }).passthrough()),
  }).passthrough(),
  power: z.object({
    state: CapabilityStateSchema,
    on_ac_power: z.boolean().nullable().optional().default(null),
    battery_present: z.boolean().nullable().optional().default(null),
    battery_percent: z.number().nullable().optional().default(null),
    power_plan: z.string().nullable().optional().default(null),
  }).passthrough(),
  profile: HardwareProfileAssessmentSchema,
}).passthrough();

export type HardwareMetricsResponse = z.infer<typeof HardwareMetricsResponseSchema>;