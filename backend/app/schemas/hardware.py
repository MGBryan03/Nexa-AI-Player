from datetime import datetime
from enum import Enum
from typing import Literal
from pydantic import BaseModel, Field


class CapabilityState(str, Enum):
    AVAILABLE = "AVAILABLE"
    UNAVAILABLE = "UNAVAILABLE"
    UNSUPPORTED = "UNSUPPORTED"
    NOT_IMPLEMENTED = "NOT_IMPLEMENTED"
    DEGRADED = "DEGRADED"
    ERROR = "ERROR"
    DISABLED = "DISABLED"
    STALE = "STALE"


class HardwareProfileTier(str, Enum):
    MINIMAL = "Minimal"
    LOW = "Low"
    BALANCED = "Balanced"
    HIGH = "High"
    EXTREME = "Extreme"


class CapabilityEntry(BaseModel):
    capability_id: str
    category: str
    display_name: str
    state: CapabilityState
    provider: str
    reason: str | None = None
    last_checked_at: datetime
    contract_version: str = "0.5.2"


class HardwareCapabilitiesResponse(BaseModel):
    contract_version: str = "0.5.2"
    revision: int = Field(default=1, ge=0)
    is_stale: bool = False
    stale_reason: str | None = None
    updated_at: datetime
    summary_by_state: dict[str, int]
    capabilities: list[CapabilityEntry]


class HardwareProfileAssessment(BaseModel):
    tier: HardwareProfileTier
    ram_total_gb: float
    dedicated_vram_gb: float | None = None
    primary_gpu_name: str | None = None
    bottlenecks: list[str]
    guidance: str
    advisory_only: bool = True


class AdvancedCPUInfo(BaseModel):
    vendor: str
    model: str
    architecture: str
    physical_cores: int | None = Field(default=None, ge=1)
    logical_cores: int = Field(ge=1)
    max_freq_mhz: float | None = Field(default=None, ge=0.0)


class AdvancedCPUMetrics(BaseModel):
    usage_percent: float = Field(ge=0.0, le=100.0)
    per_core_percent: list[float]
    current_freq_mhz: float | None = Field(default=None, ge=0.0)
    max_freq_mhz: float | None = Field(default=None, ge=0.0)
    temperature_celsius: float | None = None
    temperature_state: CapabilityState
    power_watts: float | None = None
    throttling: bool | None = None
    throttling_state: CapabilityState


class GPUAdapterType(str, Enum):
    DEDICATED = "dedicated"
    INTEGRATED = "integrated"
    VIRTUAL = "virtual"
    UNKNOWN = "unknown"


class GPUAdapterInfo(BaseModel):
    adapter_id: str
    name: str
    vendor: str
    adapter_type: GPUAdapterType
    device_id: str | None = None
    pci_bus_id: str | None = None
    driver_version: str | None = None
    dedicated_vram_bytes: int | None = Field(default=None, ge=0)
    dedicated_vram_mb: float | None = Field(default=None, ge=0.0)
    shared_system_memory_bytes: int | None = Field(default=None, ge=0)
    shared_system_memory_mb: float | None = Field(default=None, ge=0.0)
    vram_source: str | None = None
    provider: str
    state: CapabilityState
    state_reason: str | None = None
    inference_candidate: bool = False


class GPUAdapterMetrics(BaseModel):
    adapter_id: str
    name: str
    vendor: str
    adapter_type: GPUAdapterType
    provider: str
    state: CapabilityState
    state_reason: str | None = None
    vram_total_bytes: int | None = Field(default=None, ge=0)
    vram_used_bytes: int | None = Field(default=None, ge=0)
    vram_available_bytes: int | None = Field(default=None, ge=0)
    vram_total_mb: float | None = Field(default=None, ge=0.0)
    vram_used_mb: float | None = Field(default=None, ge=0.0)
    vram_available_mb: float | None = Field(default=None, ge=0.0)
    vram_usage_percent: float | None = Field(default=None, ge=0.0, le=100.0)
    gpu_utilization_percent: float | None = Field(default=None, ge=0.0, le=100.0)
    temperature_celsius: float | None = None
    graphics_clock_mhz: float | None = Field(default=None, ge=0.0)
    memory_clock_mhz: float | None = Field(default=None, ge=0.0)
    power_watts: float | None = Field(default=None, ge=0.0)
    fan_speed_percent: float | None = Field(default=None, ge=0.0, le=100.0)
    throttling: bool | None = None
    throttle_reasons: list[str] = Field(default_factory=list)
    metric_states: dict[str, CapabilityState]


class CUDACapabilitiesInfo(BaseModel):
    state: CapabilityState
    nvidia_gpu_detected: bool
    nvidia_driver_available: bool
    driver_version: str | None = None
    nvml_operational: bool
    cuda_driver_compatible: bool
    cuda_driver_version: str | None = None
    compute_capability: str | None = None
    cuda_toolkit_installed: bool
    cuda_toolkit_path: str | None = None
    inference_runtime_available: bool
    inference_runtime_details: str | None = None
    cuda_execution_validated: bool = False
    validation_note: str


class NexaProcessMemoryBreakdown(BaseModel):
    python_backend_rss_bytes: int = Field(ge=0)
    python_backend_rss_mb: float = Field(ge=0.0)
    rust_host_rss_bytes: int | None = Field(default=None, ge=0)
    rust_host_rss_mb: float | None = Field(default=None, ge=0.0)
    webview_processes_count: int = Field(ge=0)
    webview_rss_bytes: int | None = Field(default=None, ge=0)
    webview_rss_mb: float | None = Field(default=None, ge=0.0)
    nexa_aggregate_rss_bytes: int = Field(ge=0)
    nexa_aggregate_rss_mb: float = Field(ge=0.0)
    attribution_note: str


class AdvancedRAMMetrics(BaseModel):
    total_bytes: int = Field(ge=0)
    available_bytes: int = Field(ge=0)
    used_bytes: int = Field(ge=0)
    usage_percent: float = Field(ge=0.0, le=100.0)
    total_mb: float = Field(ge=0.0)
    available_mb: float = Field(ge=0.0)
    used_mb: float = Field(ge=0.0)
    virtual_total_bytes: int | None = Field(default=None, ge=0)
    virtual_used_bytes: int | None = Field(default=None, ge=0)
    virtual_usage_percent: float | None = Field(default=None, ge=0.0, le=100.0)
    swap_total_bytes: int = Field(ge=0)
    swap_used_bytes: int = Field(ge=0)
    swap_usage_percent: float = Field(ge=0.0, le=100.0)
    memory_pressure: Literal["low", "moderate", "high", "critical"]
    nexa_processes: NexaProcessMemoryBreakdown


class StorageVolumeInfo(BaseModel):
    volume_id: str
    mountpoint: str
    device: str
    filesystem: str | None = None
    media_type: str | None = None
    total_bytes: int = Field(ge=0)
    used_bytes: int = Field(ge=0)
    free_bytes: int = Field(ge=0)
    usage_percent: float = Field(ge=0.0, le=100.0)
    is_project_volume: bool = False


class StorageMetrics(BaseModel):
    volumes: list[StorageVolumeInfo]
    read_bytes_per_sec: float | None = Field(default=None, ge=0.0)
    write_bytes_per_sec: float | None = Field(default=None, ge=0.0)
    io_state: CapabilityState


class ThermalSensorReading(BaseModel):
    sensor_id: str
    label: str
    component: Literal["cpu", "gpu", "storage", "system"]
    source_type: Literal["cpu_package", "acpi_thermal_zone", "gpu_core", "storage_smart", "unknown"] | None = None
    state: CapabilityState
    temperature_celsius: float | None = None
    throttle_limit_celsius: float | None = None
    throttling: bool | None = None
    throttle_reasons: list[str] = Field(default_factory=list)
    provider: str
    reason: str | None = None


class ThermalDiagnostics(BaseModel):
    sampled_at: datetime
    sampling_interval_seconds: float
    is_stale: bool
    sensors: list[ThermalSensorReading]
    throttling_detected: bool | None = None


class PowerBatteryMetrics(BaseModel):
    state: CapabilityState
    on_ac_power: bool | None = None
    battery_present: bool | None = None
    battery_percent: float | None = Field(default=None, ge=0.0, le=100.0)
    estimated_minutes_remaining: int | None = Field(default=None, ge=0)
    power_plan: str | None = None
    provider: str
    reason: str | None = None


class HardwareInfoResponse(BaseModel):
    contract_version: str = "0.5.2"
    revision: int = Field(default=1, ge=0)
    is_stale: bool = False
    stale_reason: str | None = None
    discovered_at: datetime
    discovery_duration_ms: float = Field(ge=0.0)
    cpu: AdvancedCPUInfo
    gpus: list[GPUAdapterInfo]
    primary_gpu_id: str | None = None
    ram_total_bytes: int = Field(ge=0)
    ram_total_mb: float = Field(ge=0.0)
    storage_volumes: list[StorageVolumeInfo]
    cuda: CUDACapabilitiesInfo
    profile: HardwareProfileAssessment


class HardwareMetricsResponse(BaseModel):
    contract_version: str = "0.5.2"
    timestamp: datetime
    sample_sequence: int = Field(ge=1)
    sample_age_seconds: float = Field(ge=0.0)
    is_stale: bool
    cpu: AdvancedCPUMetrics
    gpus: list[GPUAdapterMetrics]
    primary_gpu_id: str | None = None
    ram: AdvancedRAMMetrics
    storage: StorageMetrics
    thermal: ThermalDiagnostics
    power: PowerBatteryMetrics
    profile: HardwareProfileAssessment


class HardwareGPUsResponse(BaseModel):
    contract_version: str = "0.5.2"
    updated_at: datetime
    primary_gpu_id: str | None = None
    adapters: list[GPUAdapterInfo]
    metrics: list[GPUAdapterMetrics]


class HardwareDiagnosticsResponse(BaseModel):
    contract_version: str = "0.5.2"
    generated_at: datetime
    overall_state: CapabilityState
    nvml_available: bool
    nvml_initialized: bool
    nvml_error: str | None = None
    capabilities: HardwareCapabilitiesResponse
    thermal: ThermalDiagnostics
    cuda: CUDACapabilitiesInfo
    power: PowerBatteryMetrics
    profile: HardwareProfileAssessment
    notes: list[str]


class HardwareRefreshResponse(BaseModel):
    status: Literal["refreshed"] = "refreshed"
    revision: int = Field(default=1, ge=0)
    is_stale: bool = False
    stale_reason: str | None = None
    discovered_at: datetime
    discovery_duration_ms: float = Field(ge=0.0)
    capabilities_summary: dict[str, int]
    profile_tier: HardwareProfileTier
