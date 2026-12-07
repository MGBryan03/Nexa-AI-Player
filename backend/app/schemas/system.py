from datetime import datetime
from enum import Enum
from typing import Literal
from pydantic import BaseModel, Field

class ServiceStatus(str, Enum):
    NOT_IMPLEMENTED = "NOT_IMPLEMENTED"
    INITIALIZING = "INITIALIZING"
    AVAILABLE = "AVAILABLE"
    RUNNING = "RUNNING"
    STOPPED = "STOPPED"
    DISABLED = "DISABLED"
    DEGRADED = "DEGRADED"
    ERROR = "ERROR"

class ServiceInfo(BaseModel):
    name: str
    display_name: str
    status: ServiceStatus
    implemented: bool
    enabled: bool
    phase_target: str
    details: str | None = None
    updated_at: datetime

class ServicesSummaryResponse(BaseModel):
    total: int
    by_status: dict[str, int]
    services: list[ServiceInfo]

class RootIdentityResponse(BaseModel):
    name: str
    version: str
    environment: str
    status: Literal["online"] = "online"
    api_prefix: str = "/api/v1"
    docs_url: str = "/docs"
    openapi_url: str = "/openapi.json"

class HealthResponse(BaseModel):
    status: Literal["healthy", "degraded"]
    version: str
    protocol_version: str = "0.5.1"
    instance_id: str
    pid: int = Field(ge=1)
    environment: str
    uptime_seconds: float = Field(ge=0)
    timestamp: datetime
    services_summary: dict[str, int]

class OSInfo(BaseModel):
    system: str
    release: str
    version: str
    architecture: str
    machine: str

class ProcessorInfo(BaseModel):
    name: str
    physical_cores: int | None = Field(default=None, ge=1)
    logical_cores: int = Field(ge=1)

class PythonRuntimeInfo(BaseModel):
    version: str
    implementation: str

class GPUImplementationStatus(BaseModel):
    implemented: bool = False
    monitored: bool = False
    status: ServiceStatus = ServiceStatus.NOT_IMPLEMENTED
    target_phase: str = "Fase 05"
    message: str = "GPU (GTX 1650) nÃ£o monitorada nesta fase; implementaÃ§Ã£o planejada para a Fase 05."

class SystemInfoResponse(BaseModel):
    os: OSInfo
    processor: ProcessorInfo
    python: PythonRuntimeInfo
    gpu: GPUImplementationStatus
    collected_at: datetime

class CPUMetrics(BaseModel):
    usage_percent: float = Field(ge=0.0, le=100.0)
    current_freq_mhz: float | None = Field(default=None, ge=0.0)
    min_freq_mhz: float | None = Field(default=None, ge=0.0)
    max_freq_mhz: float | None = Field(default=None, ge=0.0)
    per_core_percent: list[float]

class RAMMetrics(BaseModel):
    total_bytes: int = Field(ge=0)
    used_bytes: int = Field(ge=0)
    available_bytes: int = Field(ge=0)
    total_mb: float = Field(ge=0.0)
    used_mb: float = Field(ge=0.0)
    available_mb: float = Field(ge=0.0)
    usage_percent: float = Field(ge=0.0, le=100.0)

class ProcessMetrics(BaseModel):
    pid: int = Field(ge=1)
    memory_rss_bytes: int = Field(ge=0)
    memory_rss_mb: float = Field(ge=0.0)
    threads_count: int = Field(ge=1)
    cpu_percent: float = Field(ge=0.0)

class BackendRuntimeMetrics(BaseModel):
    status: ServiceStatus
    uptime_seconds: float = Field(ge=0.0)
    within_limits: bool
    warnings: list[str]

class CacheSampleMetadata(BaseModel):
    sample_sequence: int = Field(ge=1)
    collected_at: datetime
    sample_age_seconds: float = Field(ge=0.0)
    sampling_interval_seconds: float = Field(gt=0.0)
    is_stale: bool

class SystemMetricsResponse(BaseModel):
    timestamp: datetime
    cache: CacheSampleMetadata
    cpu: CPUMetrics
    ram: RAMMetrics
    process: ProcessMetrics
    backend: BackendRuntimeMetrics
    gpu: GPUImplementationStatus

class HeartbeatResponse(BaseModel):
    status: Literal["alive"] = "alive"
    instance_id: str
    protocol_version: str = "0.5.1"
    pid: int = Field(ge=1)
    timestamp: datetime

