from __future__ import annotations

from enum import Enum
from typing import Literal
from pydantic import BaseModel, Field, model_validator


class ResourceOperationalState(str, Enum):
    INITIALIZING = "INITIALIZING"
    NORMAL = "NORMAL"
    CONSTRAINED = "CONSTRAINED"
    DEGRADED = "DEGRADED"
    CRITICAL = "CRITICAL"
    RECOVERING = "RECOVERING"
    PAUSED = "PAUSED"
    ERROR = "ERROR"


class OperationalProfileId(str, Enum):
    MINIMAL = "Minimal"
    LOW = "Low"
    BALANCED = "Balanced"
    HIGH = "High"
    EXTREME = "Extreme"
    CUSTOM = "Custom"


class ProfileSelectionMode(str, Enum):
    AUTOMATIC = "Automatic"
    MANUAL = "Manual"


class CPUPressureLevel(str, Enum):
    NORMAL = "Normal"
    MODERATE = "Moderada"
    ELEVATED = "Elevada"
    CRITICAL = "Crítica"
    SATURATED = "Saturada"
    UNKNOWN = "Desconhecida"


class VRAMPressureLevel(str, Enum):
    NORMAL = "Normal"
    MODERATE = "Moderada"
    ELEVATED = "Elevada"
    CRITICAL = "Crítica"
    EXHAUSTED = "Esgotada"
    UNKNOWN = "Desconhecida"


class ThermalPolicyState(str, Enum):
    NORMAL = "Normal"
    ELEVATED = "Elevada"
    CRITICAL = "Crítica"
    THROTTLING = "Throttling"
    UNKNOWN = "Desconhecida"


class PowerPolicyMode(str, Enum):
    AC_FULL = "ac_full"
    BATTERY_BALANCED = "battery_balanced"
    BATTERY_REDUCED = "battery_reduced"
    BATTERY_ECO = "battery_eco"
    BATTERY_CRITICAL_SUSPEND = "battery_critical_suspend"
    CONSERVATIVE_UNKNOWN = "conservative_unknown"


class TaskPriority(str, Enum):
    P0 = "P0"
    P1 = "P1"
    P2 = "P2"
    P3 = "P3"
    P4 = "P4"


class DecisionOutcomeStatus(str, Enum):
    RECOMMENDED = "recommended"
    APPLIED = "applied"
    REJECTED = "rejected"
    UNSUPPORTED = "unsupported"


class ProfileTargetsConfig(BaseModel):
    profile: OperationalProfileId
    label: str
    description: str
    target_fps: int = Field(ge=1, le=240)
    processing_resolution: str = Field(min_length=3)
    resolution_width: int = Field(ge=64, le=7680)
    resolution_height: int = Field(ge=64, le=4320)
    min_workers: int = Field(ge=1, le=64)
    max_workers: int = Field(ge=1, le=64)
    experimental: bool = False
    configurable: bool = True


class HysteresisPolicyConfig(BaseModel):
    evaluation_interval_seconds: float = Field(default=2.0, ge=0.2, le=30.0)
    persistent_pressure_seconds: float = Field(default=6.0, ge=1.0, le=120.0)
    recovery_window_seconds: float = Field(default=30.0, ge=2.0, le=600.0)
    min_change_interval_seconds: float = Field(default=10.0, ge=1.0, le=300.0)
    immediate_emergency_bypass: bool = True
    cpu_reduce_threshold_percent: float = Field(default=85.0, ge=40.0, le=99.0)
    cpu_recover_threshold_percent: float = Field(default=65.0, ge=10.0, le=90.0)
    ram_reduce_threshold_percent: float = Field(default=85.0, ge=40.0, le=99.0)
    ram_recover_threshold_percent: float = Field(default=70.0, ge=10.0, le=90.0)

    @model_validator(mode="after")
    def validate_thresholds(self) -> "HysteresisPolicyConfig":
        if self.cpu_recover_threshold_percent >= self.cpu_reduce_threshold_percent:
            raise ValueError("cpu_recover_threshold_percent deve ser estritamente menor que cpu_reduce_threshold_percent.")
        if self.ram_recover_threshold_percent >= self.ram_reduce_threshold_percent:
            raise ValueError("ram_recover_threshold_percent deve ser estritamente menor que ram_reduce_threshold_percent.")
        return self


class PowerPoliciesConfig(BaseModel):
    on_ac_profile_cap: OperationalProfileId = OperationalProfileId.EXTREME
    battery_above_50_profile_cap: OperationalProfileId = OperationalProfileId.BALANCED
    battery_20_to_50_profile_cap: OperationalProfileId = OperationalProfileId.LOW
    battery_below_20_profile_cap: OperationalProfileId = OperationalProfileId.MINIMAL
    battery_below_10_suspend_optional: bool = True
    unknown_power_conservative: bool = True


class ThermalPoliciesConfig(BaseModel):
    gpu_elevated_celsius: float = Field(default=78.0, ge=40.0, le=105.0)
    gpu_critical_celsius: float = Field(default=86.0, ge=50.0, le=115.0)
    cpu_elevated_celsius: float = Field(default=82.0, ge=40.0, le=105.0)
    cpu_critical_celsius: float = Field(default=92.0, ge=50.0, le=115.0)

    @model_validator(mode="after")
    def validate_thermal_bounds(self) -> "ThermalPoliciesConfig":
        if self.gpu_elevated_celsius >= self.gpu_critical_celsius:
            raise ValueError("gpu_elevated_celsius deve ser menor que gpu_critical_celsius.")
        if self.cpu_elevated_celsius >= self.cpu_critical_celsius:
            raise ValueError("cpu_elevated_celsius deve ser menor que cpu_critical_celsius.")
        return self


class CustomProfileOverrides(BaseModel):
    target_fps: int = Field(default=24, ge=5, le=120)
    resolution_width: int = Field(default=512, ge=160, le=1920)
    resolution_height: int = Field(default=512, ge=160, le=1920)
    max_workers: int = Field(default=2, ge=1, le=16)


class ResourcePolicyConfig(BaseModel):
    contract_version: str = "0.8.1"
    selection_mode: ProfileSelectionMode = ProfileSelectionMode.AUTOMATIC
    requested_profile: OperationalProfileId = OperationalProfileId.BALANCED
    windows_ram_reserve_mb: int = Field(default=1536, ge=512, le=32768)
    vram_reserve_mb: int = Field(default=512, ge=128, le=16384)
    max_scheduler_queue_size: int = Field(default=64, ge=4, le=512)
    max_decision_history: int = Field(default=500, ge=20, le=500)
    hysteresis: HysteresisPolicyConfig = Field(default_factory=HysteresisPolicyConfig)
    power: PowerPoliciesConfig = Field(default_factory=PowerPoliciesConfig)
    thermal: ThermalPoliciesConfig = Field(default_factory=ThermalPoliciesConfig)
    custom_profile: CustomProfileOverrides = Field(default_factory=CustomProfileOverrides)


class ResourcePolicyUpdateRequest(BaseModel):
    windows_ram_reserve_mb: int | None = Field(default=None, ge=512, le=32768)
    vram_reserve_mb: int | None = Field(default=None, ge=128, le=16384)
    hysteresis: HysteresisPolicyConfig | None = None
    power: PowerPoliciesConfig | None = None
    thermal: ThermalPoliciesConfig | None = None
    custom_profile: CustomProfileOverrides | None = None


class ProfileSelectRequest(BaseModel):
    mode: ProfileSelectionMode
    profile: OperationalProfileId | None = None
    custom_profile: CustomProfileOverrides | None = None

    @model_validator(mode="after")
    def validate_selection(self) -> "ProfileSelectRequest":
        if self.mode == ProfileSelectionMode.MANUAL and self.profile is None:
            raise ValueError("Quando mode='Manual', o campo 'profile' é obrigatório.")
        return self

class RAMBudgetSnapshot(BaseModel):
    total_mb: float
    os_available_mb: float
    used_total_mb: float
    nexa_rss_mb: float
    windows_reserve_mb: float
    nexa_additional_budget_mb: float
    allocated_internal_mb: float
    remaining_internal_budget_mb: float
    usage_percent: float
    pressure: Literal["low", "moderate", "high", "critical"]
    can_allocate_heavy: bool
    reason: str


class VRAMBudgetSnapshot(BaseModel):
    available: bool
    provider: str
    adapter_name: str | None = None
    total_dedicated_mb: float | None = None
    used_mb: float | None = None
    free_mb: float | None = None
    reserve_mb: float
    nexa_additional_budget_mb: float
    allocated_internal_mb: float
    remaining_internal_budget_mb: float
    pressure: VRAMPressureLevel
    recommended_behavior: str
    conservative_policy_active: bool
    reason: str


class CPUBudgetSnapshot(BaseModel):
    logical_cores: int
    physical_cores: int | None = None
    instant_usage_percent: float
    moving_average_percent: float
    process_usage_percent: float
    pressure: CPUPressureLevel
    recommended_max_workers: int
    throttle_non_essential: bool
    reason: str


class ResourceBudgetResponse(BaseModel):
    contract_version: str = "0.8.1"
    timestamp: str
    operational_state: ResourceOperationalState
    effective_profile: OperationalProfileId
    cpu: CPUBudgetSnapshot
    ram: RAMBudgetSnapshot
    vram: VRAMBudgetSnapshot
    target_fps: int
    processing_resolution: str
    allowed_workers: int
    optional_workloads_paused: bool


class ThermalAssessmentSnapshot(BaseModel):
    state: ThermalPolicyState
    reliable_sensors_count: int
    highest_celsius: float | None = None
    highest_component: str | None = None
    throttling_detected: bool
    is_stale: bool
    recommended_action: str
    reason: str


class PowerAssessmentSnapshot(BaseModel):
    mode: PowerPolicyMode
    on_ac_power: bool | None = None
    battery_present: bool | None = None
    battery_percent: float | None = None
    power_plan: str | None = None
    profile_cap: OperationalProfileId
    suspend_optional_recommended: bool
    reason: str


class ResourceDecisionRecord(BaseModel):
    decision_id: str
    timestamp: str
    origin: str
    reason: str
    previous_profile: OperationalProfileId
    recommended_profile: OperationalProfileId
    applied_profile: OperationalProfileId
    outcome: DecisionOutcomeStatus
    evidence: list[str]
    result_summary: str
    recovery_condition: str


class VisualCaptureState(str, Enum):
    """Estados do ciclo de vida de uma sessão de captura visual (Fase 08.1, item 11).

    O registro do consumidor ``visual_capture`` acompanha o estado real da
    sessão no Capture Manager (Rust): ``ENDED`` é aceito na entrada, mas o
    registro volta a ``INACTIVE`` com 0 MB concedidos.
    """

    INACTIVE = "INACTIVE"
    INITIALIZING = "INITIALIZING"
    ACTIVE = "ACTIVE"
    SUSPENDED = "SUSPENDED"
    ENDED = "ENDED"


class VisualCaptureStateRequest(BaseModel):
    """Transição de estado da sessão de captura visual, enviada pelo hook do
    frontend quando o estado da sessão muda (Fase 08.1, item 11).

    Fase 08.3 (item 10): ``vram_estimated`` marca a VRAM informada como
    estimativa (o frontend não mede VRAM — nunca 0 como "sem consumo");
    ``session_generation`` é a geração da sessão no Capture Manager e
    permite descartar transições atrasadas de uma sessão anterior.
    Ambos são opcionais para compatibilidade com clientes antigos.
    """

    state: VisualCaptureState
    ram_mb: float = Field(default=0.0, ge=0.0)
    vram_mb: float = Field(default=0.0, ge=0.0)
    session_id: str | None = None
    vram_estimated: bool = False
    session_generation: int | None = Field(default=None, ge=0)


class FloatingOverlayStateRequest(BaseModel):
    """Transição de estado da sessão de overlay, enviada pelo frontend
    quando o estado da sessão muda (Fase 09.2, §8).

    Mesmo formato do contrato da captura: o overlay negocia como
    consumidor P3 próprio (``floating_overlay``), nunca reutilizando a
    concessão da captura. ``session_id`` é o ID da sessão de overlay
    (``ovl-...``) e ``session_generation`` é a geração dessa sessão no
    Overlay Manager — o backend descarta transições atrasadas de uma
    sessão anterior. ``vram_estimated`` marca a VRAM informada como
    estimativa (o frontend não mede VRAM).
    """

    state: VisualCaptureState
    ram_mb: float = Field(default=0.0, ge=0.0)
    vram_mb: float = Field(default=0.0, ge=0.0)
    session_id: str | None = None
    vram_estimated: bool = False
    session_generation: int | None = Field(default=None, ge=0)


class ConsumerModuleEntry(BaseModel):
    module_id: str
    display_name: str
    planned_phase: str
    implemented: bool = False
    operational: bool = False
    priority: TaskPriority
    state: Literal["PLANNED_NOT_IMPLEMENTED", "READY", "INACTIVE", "INITIALIZING", "ACTIVE", "THROTTLED", "PAUSED", "SUSPENDED"] = "PLANNED_NOT_IMPLEMENTED"
    requested_ram_mb: float = 0.0
    granted_ram_mb: float = 0.0
    requested_vram_mb: float = 0.0
    granted_vram_mb: float = 0.0
    # Fase 08.3 (item 10): VRAM concedida a partir de estimativa (não
    # medida) e geração da sessão de captura que originou o registro.
    vram_estimated: bool = False
    session_generation: int | None = None
    # Fase 08.4 (item 7.2): revisão da concessão de orçamento, cunhada
    # pelo Resource Management Engine e incrementada a cada mudança da
    # concessão (0 = nenhuma concessão cunhada ainda). O frontend a
    # repassa ao Rust (`capture_set_resource_budget`) para ordenar
    # concessões; o protocolo Python–Rust permanece 0.8.1.
    budget_revision: int = Field(default=0, ge=0)
    supports_load_reduction: bool = True
    supports_cancellation: bool = True


class SchedulerLifecycleState(str, Enum):
    INITIALIZING = "INITIALIZING"
    RUNNING = "RUNNING"
    PAUSED = "PAUSED"
    STOPPING = "STOPPING"
    STOPPED = "STOPPED"


class SchedulerStatsSnapshot(BaseModel):
    lifecycle_state: SchedulerLifecycleState = SchedulerLifecycleState.RUNNING
    max_queue_size: int
    max_concurrency: int = 2
    max_p0_concurrency: int = 1
    queued_tasks: int
    running_tasks: int
    active_p0_tasks: int = 0
    completed_tasks: int
    cancelled_tasks: int
    rejected_backpressure_tasks: int
    admission_denied_tasks: int = 0
    timed_out_tasks: int
    reserved_ram_mb: float = 0.0
    reserved_vram_mb: float = 0.0
    last_admission_reason: str | None = None
    queue_by_priority: dict[str, int]
    accepting_optional_workloads: bool


class ResourceStatusResponse(BaseModel):
    contract_version: str = "0.8.1"
    timestamp: str
    operational_state: ResourceOperationalState
    selection_mode: ProfileSelectionMode
    hardware_tier: str
    requested_profile: OperationalProfileId
    recommended_profile: OperationalProfileId
    effective_profile: OperationalProfileId
    target_fps: int
    processing_resolution: str
    allowed_workers: int
    optional_workloads_paused: bool
    restriction_reasons: list[str]
    cpu_pressure: CPUPressureLevel
    ram_pressure: Literal["low", "moderate", "high", "critical"]
    vram_pressure: VRAMPressureLevel
    thermal: ThermalAssessmentSnapshot
    power: PowerAssessmentSnapshot
    scheduler: SchedulerStatsSnapshot
    last_evaluation_duration_ms: float
    evaluation_count: int


class ResourceProfilesResponse(BaseModel):
    contract_version: str = "0.8.1"
    selection_mode: ProfileSelectionMode
    hardware_tier: str
    requested_profile: OperationalProfileId
    effective_profile: OperationalProfileId
    profiles: list[ProfileTargetsConfig]


class ResourceDecisionsResponse(BaseModel):
    contract_version: str = "0.8.1"
    total_recorded: int
    max_history: int
    decisions: list[ResourceDecisionRecord]


class ResourceWorkloadsResponse(BaseModel):
    contract_version: str = "0.8.1"
    consumers: list[ConsumerModuleEntry]
    scheduler: SchedulerStatsSnapshot


class ResourceDiagnosticsResponse(BaseModel):
    contract_version: str = "0.8.1"
    timestamp: str
    operational_state: ResourceOperationalState
    engine_running: bool
    evaluation_interval_seconds: float
    last_evaluation_duration_ms: float
    avg_evaluation_duration_ms: float
    evaluation_count: int
    nvml_available: bool
    reliable_thermal_sensors: int
    telemetry_stale: bool
    hysteresis_active_hold: bool
    seconds_since_last_profile_change: float
    persistent_pressure_duration_seconds: float
    recovery_stable_duration_seconds: float
    safety_guarantees: list[str]


class ResourceStreamSummary(BaseModel):
    contract_version: str = "0.8.1"
    operational_state: ResourceOperationalState
    selection_mode: ProfileSelectionMode
    hardware_tier: str
    requested_profile: OperationalProfileId
    effective_profile: OperationalProfileId
    target_fps: int
    processing_resolution: str
    allowed_workers: int
    optional_workloads_paused: bool
    cpu_moving_average_percent: float
    cpu_pressure: CPUPressureLevel
    ram_available_mb: float
    nexa_ram_budget_mb: float
    ram_pressure: Literal["low", "moderate", "high", "critical"]
    vram_available: bool
    vram_free_mb: float | None = None
    nexa_vram_budget_mb: float
    vram_pressure: VRAMPressureLevel
    thermal_state: ThermalPolicyState
    highest_temp_celsius: float | None = None
    power_mode: PowerPolicyMode
    session_id: str = ""
    evaluation_sequence: int = 0
    is_stale: bool = False
    # Fase 08.3 (item 7) — indicadores da cadeia de telemetria, para
    # localizar em qual etapa a informação deixa de avançar no Windows:
    # última amostra de hardware vista pelo engine, idade dela, carimbo
    # da última avaliação e carimbo do último resumo servido ao stream
    # WebSocket (proxy do "último pacote publicado", pois o loop do WS
    # chama ``get_stream_summary`` imediatamente antes de enviar).
    last_hardware_sample_sequence: int | None = None
    last_hardware_sample_age_seconds: float | None = None
    last_evaluation_at: str | None = None
    last_stream_summary_served_at: str | None = None
    restriction_reasons: list[str]
    recent_decisions: list[ResourceDecisionRecord]
    budget: ResourceBudgetResponse | None = None
    scheduler: SchedulerStatsSnapshot | None = None