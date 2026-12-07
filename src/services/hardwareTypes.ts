export type CapabilityState =
  | "AVAILABLE"
  | "UNAVAILABLE"
  | "UNSUPPORTED"
  | "NOT_IMPLEMENTED"
  | "DEGRADED"
  | "ERROR"
  | "DISABLED"
  | "STALE";

export type HardwareProfileTier = "Minimal" | "Low" | "Balanced" | "High" | "Extreme";
export type GPUAdapterType = "dedicated" | "integrated" | "virtual" | "unknown";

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

export interface HardwareProfileAssessment {
  tier: HardwareProfileTier;
  ram_total_gb: number;
  dedicated_vram_gb: number | null;
  primary_gpu_name: string | null;
  bottlenecks: string[];
  guidance: string;
  advisory_only: boolean;
}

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

export interface GPUAdapterMetrics {
  adapter_id: string;
  name: string;
  vendor: string;
  adapter_type: GPUAdapterType;
  provider: string;
  state: CapabilityState;
  state_reason: string | null;
  vram_total_mb: number | null;
  vram_used_mb: number | null;
  vram_usage_percent: number | null;
  gpu_utilization_percent: number | null;
  temperature_celsius: number | null;
  power_watts: number | null;
  throttling: boolean | null;
  throttle_reasons: string[];
}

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

export interface StorageVolumeInfo {
  volume_id?: string;
  mount_point?: string;
  device?: string;
  filesystem?: string;
  media_type?: string;
  total_gb: number;
  used_gb?: number;
  free_gb?: number;
  usage_percent?: number;
  state?: CapabilityState;
}

export interface StorageMetricsSummary {
  state?: CapabilityState;
  volumes?: StorageVolumeInfo[];
  read_bytes_per_sec?: number | null;
  write_bytes_per_sec?: number | null;
}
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

export interface HardwareMetricsResponse {
  contract_version: string;
  timestamp: string;
  sample_sequence: number;
  sample_age_seconds: number;
  is_stale: boolean;
  cpu: {
    usage_percent: number;
    current_freq_mhz: number | null;
    temperature_celsius: number | null;
    temperature_state: CapabilityState;
  };
  gpus: GPUAdapterMetrics[];
  primary_gpu_id: string | null;
  ram: {
    total_mb: number;
    used_mb: number;
    usage_percent: number;
    memory_pressure: "low" | "moderate" | "high" | "critical";
    nexa_processes: {
      python_backend_rss_mb: number;
      rust_host_rss_mb: number | null;
      webview_rss_mb: number | null;
      nexa_aggregate_rss_mb: number;
    };
  };
  storage?: StorageMetricsSummary;
  thermal: {
    is_stale: boolean;
    throttling_detected: boolean | null;
    sensors: Array<{
      sensor_id: string;
      label: string;
      component: "cpu" | "gpu" | "storage" | "system";
      source_type?: "cpu_package" | "acpi_thermal_zone" | "gpu_core" | "storage_smart" | "unknown";
      state: CapabilityState;
      temperature_celsius: number | null;
      throttle_limit_celsius?: number | null;
      throttling?: boolean | null;
      throttle_reasons?: string[];
      provider: string;
      reason: string | null;
    }>;
  };
  power: {
    state: CapabilityState;
    on_ac_power: boolean | null;
    battery_present: boolean | null;
    battery_percent: number | null;
    power_plan: string | null;
  };
  profile: HardwareProfileAssessment;
}
