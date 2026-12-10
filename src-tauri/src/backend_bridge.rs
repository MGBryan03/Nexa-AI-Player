use futures_util::{SinkExt, StreamExt};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::{oneshot, Mutex as AsyncMutex},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message},
};

pub const BACKEND_HOST: &str = "127.0.0.1";
pub const BACKEND_PORT: u16 = 8765;
pub const EXPECTED_BACKEND_VERSION: &str = "0.8.1";
pub const EXPECTED_PROTOCOL_VERSION: &str = "0.8.1";
pub const MAX_LOG_ENTRIES: usize = 500;
pub const MAX_RECONNECT_ATTEMPTS: u32 = 5;

pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: u64 = 5;
pub const DEFAULT_HEARTBEAT_TIMEOUT_SECS: u64 = 10;
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 5;
pub const DEFAULT_TELEMETRY_STALE_SECS: u64 = 15;
pub const DEFAULT_STABLE_WINDOW_SECS: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeTimingConfig {
    pub heartbeat_interval: Duration,
    pub heartbeat_timeout: Duration,
    pub connect_timeout: Duration,
    pub telemetry_stale_after: Duration,
    pub stable_connection_window: Duration,
    pub max_reconnect_attempts: u32,
}

impl Default for BridgeTimingConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(DEFAULT_HEARTBEAT_INTERVAL_SECS),
            heartbeat_timeout: Duration::from_secs(DEFAULT_HEARTBEAT_TIMEOUT_SECS),
            connect_timeout: Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            telemetry_stale_after: Duration::from_secs(DEFAULT_TELEMETRY_STALE_SECS),
            stable_connection_window: Duration::from_secs(DEFAULT_STABLE_WINDOW_SECS),
            max_reconnect_attempts: MAX_RECONNECT_ATTEMPTS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectionState {
    Disconnected,
    Starting,
    Connecting,
    Connected,
    Reconnecting,
    Error,
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendDiagnosticIssue {
    pub code: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub action_hint: String,
}

impl BackendDiagnosticIssue {
    pub fn is_permanent(&self) -> bool {
        matches!(
            self.code.as_str(),
            "AUTH_REJECTED"
                | "PROTOCOL_MISMATCH"
                | "VERSION_MISMATCH"
                | "PID_MISMATCH"
                | "INSTANCE_MISMATCH"
                | "PORT_OCCUPIED"
                | "PYTHON_MISSING"
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendLogEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub source: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendBridgeSnapshot {
    pub state: ConnectionState,
    pub session_id: Option<u64>,
    pub managed_pid: Option<u32>,
    pub instance_id: Option<String>,
    pub backend_version: Option<String>,
    pub expected_version: String,
    pub host: String,
    pub port: u16,
    pub http_latency_ms: Option<u64>,
    pub ws_connected: bool,
    pub telemetry_stale: bool,
    pub reconnect_attempts: u32,
    pub last_error: Option<BackendDiagnosticIssue>,
    pub last_telemetry: Option<Value>,
    pub last_updated_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackendIdentity {
    pub name: String,
    pub version: String,
    pub environment: String,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub protocol_version: String,
    pub instance_id: String,
    pub pid: u32,
    pub environment: String,
    pub uptime_seconds: f64,
    pub timestamp: String,
    pub services_summary: HashMap<String, u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemInformation {
    pub os: Value,
    pub processor: Value,
    pub python: Value,
    pub gpu: Value,
    pub collected_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareMetrics {
    pub timestamp: String,
    pub cache: Value,
    pub cpu: Value,
    pub ram: Value,
    pub process: Value,
    pub backend: Value,
    pub gpu: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareCapabilityEntry {
    pub capability_id: String,
    pub category: String,
    pub display_name: String,
    pub state: String,
    pub provider: String,
    #[serde(default)]
    pub reason: Option<String>,
    pub last_checked_at: String,
    pub contract_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareCapabilitiesResponse {
    pub contract_version: String,
    pub updated_at: String,
    pub summary_by_state: HashMap<String, u32>,
    pub capabilities: Vec<HardwareCapabilityEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareProfileAssessment {
    pub tier: String,
    pub ram_total_gb: f64,
    #[serde(default)]
    pub dedicated_vram_gb: Option<f64>,
    #[serde(default)]
    pub primary_gpu_name: Option<String>,
    pub bottlenecks: Vec<String>,
    pub guidance: String,
    pub advisory_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareInfoResponse {
    pub contract_version: String,
    pub discovered_at: String,
    pub discovery_duration_ms: f64,
    pub cpu: Value,
    pub gpus: Vec<Value>,
    #[serde(default)]
    pub primary_gpu_id: Option<String>,
    pub ram_total_bytes: u64,
    pub ram_total_mb: f64,
    pub storage_volumes: Vec<Value>,
    pub cuda: Value,
    pub profile: HardwareProfileAssessment,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdvancedCPUMetricsPayload {
    pub usage_percent: f64,
    #[serde(default)]
    pub per_core_percent: Vec<f64>,
    #[serde(default)]
    pub current_freq_mhz: Option<f64>,
    #[serde(default)]
    pub max_freq_mhz: Option<f64>,
    #[serde(default)]
    pub temperature_celsius: Option<f64>,
    pub temperature_state: String,
    #[serde(default)]
    pub power_watts: Option<f64>,
    #[serde(default)]
    pub throttling: Option<bool>,
    #[serde(default)]
    pub throttling_state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GPUAdapterMetricsPayload {
    pub adapter_id: String,
    pub name: String,
    pub vendor: String,
    pub adapter_type: String,
    pub provider: String,
    pub state: String,
    #[serde(default)]
    pub state_reason: Option<String>,
    #[serde(default)]
    pub vram_total_mb: Option<f64>,
    #[serde(default)]
    pub vram_used_mb: Option<f64>,
    #[serde(default)]
    pub vram_available_mb: Option<f64>,
    #[serde(default)]
    pub vram_usage_percent: Option<f64>,
    #[serde(default)]
    pub gpu_utilization_percent: Option<f64>,
    #[serde(default)]
    pub temperature_celsius: Option<f64>,
    #[serde(default)]
    pub power_watts: Option<f64>,
    #[serde(default)]
    pub throttling: Option<bool>,
    #[serde(default)]
    pub throttle_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NexaProcessMemoryBreakdownPayload {
    #[serde(default)]
    pub python_backend_rss_bytes: Option<u64>,
    pub python_backend_rss_mb: f64,
    #[serde(default)]
    pub rust_host_rss_bytes: Option<u64>,
    #[serde(default)]
    pub rust_host_rss_mb: Option<f64>,
    #[serde(default)]
    pub webview_processes_count: Option<u32>,
    #[serde(default)]
    pub webview_rss_bytes: Option<u64>,
    #[serde(default)]
    pub webview_rss_mb: Option<f64>,
    #[serde(default)]
    pub nexa_aggregate_rss_bytes: Option<u64>,
    pub nexa_aggregate_rss_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdvancedRAMMetricsPayload {
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub available_bytes: Option<u64>,
    #[serde(default)]
    pub used_bytes: Option<u64>,
    pub usage_percent: f64,
    pub total_mb: f64,
    #[serde(default)]
    pub available_mb: Option<f64>,
    pub used_mb: f64,
    #[serde(default)]
    pub swap_total_bytes: Option<u64>,
    #[serde(default)]
    pub swap_used_bytes: Option<u64>,
    #[serde(default)]
    pub swap_usage_percent: Option<f64>,
    pub memory_pressure: String,
    pub nexa_processes: NexaProcessMemoryBreakdownPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StorageVolumePayload {
    #[serde(default)]
    pub volume_id: Option<String>,
    #[serde(default)]
    pub mountpoint: Option<String>,
    #[serde(default)]
    pub mount_point: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub filesystem: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub used_bytes: Option<u64>,
    #[serde(default)]
    pub free_bytes: Option<u64>,
    #[serde(default)]
    pub total_gb: Option<f64>,
    #[serde(default)]
    pub used_gb: Option<f64>,
    #[serde(default)]
    pub free_gb: Option<f64>,
    #[serde(default)]
    pub usage_percent: Option<f64>,
    #[serde(default)]
    pub is_project_volume: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StorageMetricsPayload {
    pub volumes: Vec<StorageVolumePayload>,
    #[serde(default)]
    pub read_bytes_per_sec: Option<f64>,
    #[serde(default)]
    pub write_bytes_per_sec: Option<f64>,
    #[serde(default)]
    pub io_state: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThermalSensorPayload {
    pub sensor_id: String,
    pub label: String,
    pub component: String,
    #[serde(default)]
    pub source_type: Option<String>,
    pub state: String,
    #[serde(default)]
    pub temperature_celsius: Option<f64>,
    #[serde(default)]
    pub throttle_limit_celsius: Option<f64>,
    #[serde(default)]
    pub throttling: Option<bool>,
    #[serde(default)]
    pub throttle_reasons: Vec<String>,
    pub provider: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThermalDiagnosticsPayload {
    #[serde(default)]
    pub sampled_at: Option<String>,
    #[serde(default)]
    pub sampling_interval_seconds: Option<f64>,
    pub is_stale: bool,
    pub sensors: Vec<ThermalSensorPayload>,
    #[serde(default)]
    pub throttling_detected: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PowerBatteryMetricsPayload {
    pub state: String,
    #[serde(default)]
    pub on_ac_power: Option<bool>,
    #[serde(default)]
    pub battery_present: Option<bool>,
    #[serde(default)]
    pub battery_percent: Option<f64>,
    #[serde(default)]
    pub estimated_minutes_remaining: Option<u64>,
    #[serde(default)]
    pub power_plan: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareMetricsResponse {
    pub contract_version: String,
    pub timestamp: String,
    pub sample_sequence: u64,
    pub sample_age_seconds: f64,
    pub is_stale: bool,
    pub cpu: AdvancedCPUMetricsPayload,
    pub gpus: Vec<GPUAdapterMetricsPayload>,
    #[serde(default)]
    pub primary_gpu_id: Option<String>,
    pub ram: AdvancedRAMMetricsPayload,
    pub storage: StorageMetricsPayload,
    pub thermal: ThermalDiagnosticsPayload,
    pub power: PowerBatteryMetricsPayload,
    pub profile: HardwareProfileAssessment,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareGPUsResponse {
    pub contract_version: String,
    pub updated_at: String,
    #[serde(default)]
    pub primary_gpu_id: Option<String>,
    pub adapters: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareDiagnosticsResponse {
    pub contract_version: String,
    pub generated_at: String,
    pub profile: HardwareProfileAssessment,
    pub capabilities_summary: HashMap<String, u32>,
    pub thermal: Value,
    pub power: Value,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceDescriptor {
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub implemented: bool,
    pub enabled: bool,
    pub phase_target: String,
    #[serde(default)]
    pub details: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServicesListResponse {
    pub services: Vec<ServiceDescriptor>,
}
// ---------------------------------------------------------------------------
// Contratos de recursos — Fase 06.2
// Espelham os schemas Pydantic de backend/app/schemas/resources.py (fonte de
// verdade). Sem `Value` genérico, sem `#[serde(flatten)] extra`: payloads com
// tipos errados, campos ausentes ou versão divergente são rejeitados na
// desserialização. Campos enumerados chegam como String (toleram novos
// valores do backend); a validação de valores permitidos acontece nas
// funções de validação de corpo/contrato abaixo e nos schemas Zod.
// ---------------------------------------------------------------------------

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HysteresisPolicyConfig {
    pub evaluation_interval_seconds: f64,
    pub persistent_pressure_seconds: f64,
    pub recovery_window_seconds: f64,
    pub min_change_interval_seconds: f64,
    pub immediate_emergency_bypass: bool,
    pub cpu_reduce_threshold_percent: f64,
    pub cpu_recover_threshold_percent: f64,
    pub ram_reduce_threshold_percent: f64,
    pub ram_recover_threshold_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PowerPoliciesConfig {
    pub on_ac_profile_cap: String,
    pub battery_above_50_profile_cap: String,
    pub battery_20_to_50_profile_cap: String,
    pub battery_below_20_profile_cap: String,
    pub battery_below_10_suspend_optional: bool,
    pub unknown_power_conservative: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThermalPoliciesConfig {
    pub gpu_elevated_celsius: f64,
    pub gpu_critical_celsius: f64,
    pub cpu_elevated_celsius: f64,
    pub cpu_critical_celsius: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomProfileOverrides {
    pub target_fps: u32,
    pub resolution_width: u32,
    pub resolution_height: u32,
    pub max_workers: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourcePolicyConfig {
    pub contract_version: String,
    pub selection_mode: String,
    pub requested_profile: String,
    pub windows_ram_reserve_mb: u32,
    pub vram_reserve_mb: u32,
    pub max_scheduler_queue_size: u32,
    pub max_decision_history: u32,
    pub hysteresis: HysteresisPolicyConfig,
    pub power: PowerPoliciesConfig,
    pub thermal: ThermalPoliciesConfig,
    pub custom_profile: CustomProfileOverrides,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileTargetsConfig {
    pub profile: String,
    pub label: String,
    pub description: String,
    pub target_fps: u32,
    pub processing_resolution: String,
    pub resolution_width: u32,
    pub resolution_height: u32,
    pub min_workers: u32,
    pub max_workers: u32,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default = "default_true")]
    pub configurable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RAMBudgetSnapshot {
    pub total_mb: f64,
    pub os_available_mb: f64,
    pub used_total_mb: f64,
    pub nexa_rss_mb: f64,
    pub windows_reserve_mb: f64,
    pub nexa_additional_budget_mb: f64,
    pub allocated_internal_mb: f64,
    pub remaining_internal_budget_mb: f64,
    pub usage_percent: f64,
    pub pressure: String,
    pub can_allocate_heavy: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VRAMBudgetSnapshot {
    pub available: bool,
    pub provider: String,
    pub adapter_name: Option<String>,
    pub total_dedicated_mb: Option<f64>,
    pub used_mb: Option<f64>,
    pub free_mb: Option<f64>,
    pub reserve_mb: f64,
    pub nexa_additional_budget_mb: f64,
    pub allocated_internal_mb: f64,
    pub remaining_internal_budget_mb: f64,
    pub pressure: String,
    pub recommended_behavior: String,
    pub conservative_policy_active: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CPUBudgetSnapshot {
    pub logical_cores: u32,
    pub physical_cores: Option<u32>,
    pub instant_usage_percent: f64,
    pub moving_average_percent: f64,
    pub process_usage_percent: f64,
    pub pressure: String,
    pub recommended_max_workers: u32,
    pub throttle_non_essential: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceBudgetResponse {
    pub contract_version: String,
    pub timestamp: String,
    pub operational_state: String,
    pub effective_profile: String,
    pub cpu: CPUBudgetSnapshot,
    pub ram: RAMBudgetSnapshot,
    pub vram: VRAMBudgetSnapshot,
    pub target_fps: u32,
    pub processing_resolution: String,
    pub allowed_workers: u32,
    pub optional_workloads_paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThermalAssessmentSnapshot {
    pub state: String,
    pub reliable_sensors_count: u32,
    pub highest_celsius: Option<f64>,
    pub highest_component: Option<String>,
    pub throttling_detected: bool,
    pub is_stale: bool,
    pub recommended_action: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PowerAssessmentSnapshot {
    pub mode: String,
    pub on_ac_power: Option<bool>,
    pub battery_present: Option<bool>,
    pub battery_percent: Option<f64>,
    pub power_plan: Option<String>,
    pub profile_cap: String,
    pub suspend_optional_recommended: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceDecisionRecord {
    pub decision_id: String,
    pub timestamp: String,
    pub origin: String,
    pub reason: String,
    pub previous_profile: String,
    pub recommended_profile: String,
    pub applied_profile: String,
    pub outcome: String,
    pub evidence: Vec<String>,
    pub result_summary: String,
    pub recovery_condition: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConsumerModuleEntry {
    pub module_id: String,
    pub display_name: String,
    pub planned_phase: String,
    pub implemented: bool,
    pub operational: bool,
    pub priority: String,
    pub state: String,
    pub requested_ram_mb: f64,
    pub granted_ram_mb: f64,
    pub requested_vram_mb: f64,
    pub granted_vram_mb: f64,
    #[serde(default = "default_true")]
    pub supports_load_reduction: bool,
    #[serde(default = "default_true")]
    pub supports_cancellation: bool,
    // Fase 09.2 (§7/§8): identidade da concessão, cunhada pelo Resource
    // Management Engine (Fase 08.4, item 7.2). Sem estes campos o bridge
    // desserializava a entrada do consumidor e a re-serializava sem
    // eles — `budget_revision`, `session_generation` e `vram_estimated`
    // nunca chegavam ao frontend, que precisa deles para ordenar
    // concessões e descartar transições atrasadas. Todos com `default`
    // para compatibilidade com respostas antigas.
    #[serde(default)]
    pub vram_estimated: bool,
    #[serde(default)]
    pub session_generation: Option<u64>,
    #[serde(default)]
    pub budget_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SchedulerStatsSnapshot {
    pub lifecycle_state: String,
    pub max_queue_size: u32,
    pub max_concurrency: u32,
    pub max_p0_concurrency: u32,
    pub queued_tasks: u32,
    pub running_tasks: u32,
    pub active_p0_tasks: u32,
    pub completed_tasks: u32,
    pub cancelled_tasks: u32,
    pub rejected_backpressure_tasks: u32,
    pub admission_denied_tasks: u32,
    pub timed_out_tasks: u32,
    pub reserved_ram_mb: f64,
    pub reserved_vram_mb: f64,
    pub last_admission_reason: Option<String>,
    pub queue_by_priority: HashMap<String, u32>,
    pub accepting_optional_workloads: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceStatusResponse {
    pub contract_version: String,
    pub timestamp: String,
    pub operational_state: String,
    pub selection_mode: String,
    pub hardware_tier: String,
    pub requested_profile: String,
    pub recommended_profile: String,
    pub effective_profile: String,
    pub target_fps: u32,
    pub processing_resolution: String,
    pub allowed_workers: u32,
    pub optional_workloads_paused: bool,
    pub restriction_reasons: Vec<String>,
    pub cpu_pressure: String,
    pub ram_pressure: String,
    pub vram_pressure: String,
    pub thermal: ThermalAssessmentSnapshot,
    pub power: PowerAssessmentSnapshot,
    pub scheduler: SchedulerStatsSnapshot,
    pub last_evaluation_duration_ms: f64,
    pub evaluation_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceProfilesResponse {
    pub contract_version: String,
    pub selection_mode: String,
    pub hardware_tier: String,
    pub requested_profile: String,
    pub effective_profile: String,
    pub profiles: Vec<ProfileTargetsConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceDecisionsResponse {
    pub contract_version: String,
    pub total_recorded: usize,
    pub max_history: usize,
    pub decisions: Vec<ResourceDecisionRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceWorkloadsResponse {
    pub contract_version: String,
    pub consumers: Vec<ConsumerModuleEntry>,
    pub scheduler: SchedulerStatsSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceDiagnosticsResponse {
    pub contract_version: String,
    pub timestamp: String,
    pub operational_state: String,
    pub engine_running: bool,
    pub evaluation_interval_seconds: f64,
    pub last_evaluation_duration_ms: f64,
    pub avg_evaluation_duration_ms: f64,
    pub evaluation_count: u64,
    pub nvml_available: bool,
    pub reliable_thermal_sensors: u32,
    pub telemetry_stale: bool,
    pub hysteresis_active_hold: bool,
    pub seconds_since_last_profile_change: f64,
    pub persistent_pressure_duration_seconds: f64,
    pub recovery_stable_duration_seconds: f64,
    pub safety_guarantees: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceStreamSummary {
    pub contract_version: String,
    pub operational_state: String,
    pub selection_mode: String,
    pub hardware_tier: String,
    pub requested_profile: String,
    pub effective_profile: String,
    pub target_fps: u32,
    pub processing_resolution: String,
    pub allowed_workers: u32,
    pub optional_workloads_paused: bool,
    pub cpu_moving_average_percent: f64,
    pub cpu_pressure: String,
    pub ram_available_mb: f64,
    pub nexa_ram_budget_mb: f64,
    pub ram_pressure: String,
    pub vram_available: bool,
    pub vram_free_mb: Option<f64>,
    pub nexa_vram_budget_mb: f64,
    pub vram_pressure: String,
    pub thermal_state: String,
    pub highest_temp_celsius: Option<f64>,
    pub power_mode: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub evaluation_sequence: u64,
    #[serde(default)]
    pub is_stale: bool,
    pub restriction_reasons: Vec<String>,
    pub recent_decisions: Vec<ResourceDecisionRecord>,
    #[serde(default)]
    pub budget: Option<ResourceBudgetResponse>,
    #[serde(default)]
    pub scheduler: Option<SchedulerStatsSnapshot>,
}

/// Corpo de POST /consumers/visual_capture/state (Fase 09.2, §7).
/// Validado antes do envio: o estado tem de ser um dos cinco do ciclo
/// de vida da captura; RAM/VRAM nunca negativas; a geração da sessão,
/// quando informada, ordena transições (descarte de atrasadas).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VisualCaptureStateRequest {
    pub state: String,
    #[serde(default)]
    pub ram_mb: f64,
    #[serde(default)]
    pub vram_mb: f64,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub vram_estimated: bool,
    #[serde(default)]
    pub session_generation: Option<u64>,
}

/// Corpo de POST /consumers/floating_overlay/state (Fase 09.2, §8).
/// Mesmo formato do contrato da captura: o overlay negocia como
/// consumidor P3 próprio, nunca reutilizando a concessão da captura.
pub type FloatingOverlayStateRequest = VisualCaptureStateRequest;

/// Corpo de POST /profile/select (e /profile). Validado antes do envio.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileSelectRequest {
    pub mode: String,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub custom_profile: Option<CustomProfileOverrides>,
}

/// Corpo de POST /policies. Todos os campos são opcionais; intervalos
/// validados em `validate_post_body`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ResourcePolicyUpdateRequest {
    #[serde(default)]
    pub windows_ram_reserve_mb: Option<u32>,
    #[serde(default)]
    pub vram_reserve_mb: Option<u32>,
    #[serde(default)]
    pub hysteresis: Option<HysteresisPolicyConfig>,
    #[serde(default)]
    pub power: Option<PowerPoliciesConfig>,
    #[serde(default)]
    pub thermal: Option<ThermalPoliciesConfig>,
    #[serde(default)]
    pub custom_profile: Option<CustomProfileOverrides>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetryPacket {
    #[serde(rename = "type")]
    pub packet_type: String,
    pub timestamp: String,
    pub sequence: u64,
    pub instance_id: String,
    pub pid: u32,
    pub protocol_version: String,
    pub metrics: HardwareMetrics,
    pub services: Value,
    #[serde(default)]
    pub hardware: Option<HardwareMetricsResponse>,
    #[serde(default)]
    pub resources: Option<ResourceStreamSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeartbeatResponse {
    #[serde(rename = "type", default)]
    pub packet_type: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    pub instance_id: String,
    #[serde(default)]
    pub protocol_version: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ApiError {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub detail: Option<Value>,
}

pub fn parse_and_validate_telemetry_packet(
    raw_text: &str,
    expected_instance_id: &str,
    expected_pid: Option<u32>,
) -> Result<TelemetryPacket, String> {
    let packet: TelemetryPacket = serde_json::from_str(raw_text)
        .map_err(|e| format!("Contrato TelemetryPacket invÃ¡lido: {e}"))?;

    if packet.packet_type != "telemetry" {
        return Err(format!("Tipo de pacote inesperado: {}", packet.packet_type));
    }
    if packet.protocol_version.trim() != EXPECTED_PROTOCOL_VERSION {
        return Err(format!(
            "Protocolo incompatÃ­vel no telemetria: esperado {}, recebido {}",
            EXPECTED_PROTOCOL_VERSION, packet.protocol_version
        ));
    }
    if packet.instance_id != expected_instance_id {
        return Err(format!(
            "instance_id divergente no stream: esperado {}, recebido {}",
            expected_instance_id, packet.instance_id
        ));
    }
    if let Some(ref hw) = packet.hardware {
        if hw.contract_version.trim().is_empty() {
            return Err("Contrato hardware invalido: contract_version vazio.".to_string());
        }
        if hw.sample_sequence == 0 {
            return Err("Contrato hardware invalido: sample_sequence deve ser >= 1.".to_string());
        }
    }
    if let Some(ref res) = packet.resources {
        if !res.contract_version.trim().is_empty()
            && res.contract_version.trim() != EXPECTED_PROTOCOL_VERSION
        {
            return Err(format!(
                "Contrato resources incompativel: esperado {}, recebido {}",
                EXPECTED_PROTOCOL_VERSION, res.contract_version
            ));
        }
        if res.evaluation_sequence == 0 && !res.session_id.is_empty() {
            return Err(
                "Contrato resources invalido: evaluation_sequence deve ser >= 1 quando há sessão.".to_string(),
            );
        }
    }
    if let Some(pid) = expected_pid {
        if packet.pid != pid {
            return Err(format!(
                "PID divergente no stream: esperado {}, recebido {}",
                pid, packet.pid
            ));
        }
    }

    Ok(packet)
}

pub fn parse_and_validate_heartbeat(
    raw_text: &str,
    expected_instance_id: &str,
) -> Result<HeartbeatResponse, String> {
    let hb: HeartbeatResponse = serde_json::from_str(raw_text)
        .map_err(|e| format!("Contrato HeartbeatResponse invÃ¡lido: {e}"))?;

    if hb.instance_id != expected_instance_id {
        return Err(format!(
            "instance_id divergente no pong: esperado {}, recebido {}",
            expected_instance_id, hb.instance_id
        ));
    }
    if let Some(ref proto) = hb.protocol_version {
        if !proto.is_empty() && proto.trim() != EXPECTED_PROTOCOL_VERSION {
            return Err(format!(
                "Protocolo incompatÃ­vel no pong: esperado {}, recebido {}",
                EXPECTED_PROTOCOL_VERSION, proto
            ));
        }
    }
    Ok(hb)
}

type SessionCancel = CancellationToken;

struct SessionContext {
    session_id: u64,
    token: String,
    child: Option<Child>,
    pid: Option<u32>,
    instance_id: Option<String>,
    cancel: Arc<SessionCancel>,
    task_handles: Vec<JoinHandle<()>>,
}

impl SessionContext {
    fn new(session_id: u64, token: String) -> Self {
        Self {
            session_id,
            token,
            child: None,
            pid: None,
            instance_id: None,
            cancel: Arc::new(CancellationToken::new()),
            task_handles: Vec::new(),
        }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn sanitize_log_line(raw: &str, session_token: Option<&str>) -> String {
    let mut cleaned = raw.trim().to_string();
    if let Some(tok) = session_token {
        if !tok.is_empty() {
            cleaned = cleaned.replace(tok, "[REDACTED]");
        }
    }
    if cleaned.len() > 1500 {
        let mut end = 1500;
        while !cleaned.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        cleaned.truncate(end);
        cleaned.push_str("...[truncated]");
    }
    cleaned
}

pub fn is_ipv4_port_available(port: u16) -> bool {
    TcpListener::bind((BACKEND_HOST, port)).is_ok()
}

pub fn is_local_port_in_use(port: u16) -> bool {
    !is_ipv4_port_available(port)
}

pub fn validate_backend_version(version: &str) -> Result<(), BackendDiagnosticIssue> {
    if version.trim() != EXPECTED_BACKEND_VERSION {
        return Err(BackendDiagnosticIssue {
            code: "VERSION_MISMATCH".into(),
            severity: "error".into(),
            title: "VersÃ£o incompatÃ­vel do backend".into(),
            detail: format!(
                "Esperada versÃ£o {}, mas o backend respondeu {}.",
                EXPECTED_BACKEND_VERSION, version
            ),
            action_hint: "Atualize o ambiente Python com 'bun run backend:setup'.".into(),
        });
    }
    Ok(())
}

pub fn resolve_backend_paths() -> Result<(PathBuf, PathBuf), BackendDiagnosticIssue> {
    let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();

    if let Ok(cwd) = std::env::current_dir() {
        for base in [cwd.clone(), cwd.parent().map(Path::to_path_buf).unwrap_or(cwd)] {
            let py = if cfg!(windows) {
                base.join("backend").join(".venv").join("Scripts").join("python.exe")
            } else {
                base.join("backend").join(".venv").join("bin").join("python")
            };
            let script = base.join("backend").join("run.py");
            candidates.push((py, script));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let py = if cfg!(windows) {
                dir.join("backend").join(".venv").join("Scripts").join("python.exe")
            } else {
                dir.join("backend").join(".venv").join("bin").join("python")
            };
            let script = dir.join("backend").join("run.py");
            candidates.push((py, script));
        }
    }

    for (py, script) in candidates {
        if py.is_file() && script.is_file() {
            return Ok((py, script));
        }
    }

    Err(BackendDiagnosticIssue {
        code: "PYTHON_MISSING".into(),
        severity: "error".into(),
        title: "Interpretador Python 3.11 nÃ£o encontrado".into(),
        detail: "O ambiente virtual 'backend/.venv' ou 'backend/run.py' nÃ£o foi localizado.".into(),
        action_hint: "Execute 'bun run backend:setup' na raiz do projeto para preparar o ambiente Python.".into(),
    })
}
struct InnerBridge {
    state: ConnectionState,
    next_session_seq: u64,
    active_session: Option<SessionContext>,
    backend_version: Option<String>,
    http_latency_ms: Option<u64>,
    ws_connected: bool,
    last_telemetry_at: Option<Instant>,
    reconnect_attempts: u32,
    last_error: Option<BackendDiagnosticIssue>,
    last_telemetry: Option<Value>,
    last_updated_ms: u64,
    logs: VecDeque<BackendLogEntry>,
    next_log_id: u64,
}

fn kill_process_tree_sync(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

async fn kill_child_tree(pid: Option<u32>, child: &mut Child) {
    if let Some(target_pid) = pid.or_else(|| child.id()) {
        let _ = tokio::task::spawn_blocking(move || kill_process_tree_sync(target_pid)).await;
    }
    let _ = child.kill().await;
}

impl Drop for InnerBridge {
    fn drop(&mut self) {
        if let Some(mut session) = self.active_session.take() {
            session.cancel.cancel();
            for h in session.task_handles.drain(..) {
                h.abort();
            }
            if let Some(mut child) = session.child.take() {
                let _ = child.start_kill();
            }
        }
    }
}

#[derive(Clone)]
pub struct BackendBridge {
    inner: Arc<Mutex<InnerBridge>>,
    lifecycle_lock: Arc<AsyncMutex<()>>,
    http: reqwest::Client,
    port: u16,
    timing: BridgeTimingConfig,
}

impl BackendBridge {
    pub fn new() -> Self {
        Self::with_port_and_timing(BACKEND_PORT, BridgeTimingConfig::default())
    }

    pub fn with_port_and_timing(port: u16, timing: BridgeTimingConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(timing.connect_timeout)
            .no_proxy()
            .build()
            .expect("Falha ao construir cliente HTTP local");

        Self {
            inner: Arc::new(Mutex::new(InnerBridge {
                state: ConnectionState::Disconnected,
                next_session_seq: 1,
                active_session: None,
                backend_version: None,
                http_latency_ms: None,
                ws_connected: false,
                last_telemetry_at: None,
                reconnect_attempts: 0,
                last_error: None,
                last_telemetry: None,
                last_updated_ms: now_epoch_ms(),
                logs: VecDeque::with_capacity(MAX_LOG_ENTRIES),
                next_log_id: 1,
            })),
            lifecycle_lock: Arc::new(AsyncMutex::new(())),
            http,
            port,
            timing,
        }
    }

    fn build_snapshot_locked(
        guard: &InnerBridge,
        port: u16,
        stale_after: Duration,
    ) -> BackendBridgeSnapshot {
        let telemetry_stale = match guard.last_telemetry_at {
            Some(ts) => ts.elapsed() > stale_after,
            None => true,
        };
        let (session_id, managed_pid, instance_id) = match &guard.active_session {
            Some(s) => (Some(s.session_id), s.pid, s.instance_id.clone()),
            None => (None, None, None),
        };
        BackendBridgeSnapshot {
            state: guard.state,
            session_id,
            managed_pid,
            instance_id,
            backend_version: guard.backend_version.clone(),
            expected_version: EXPECTED_BACKEND_VERSION.to_string(),
            host: BACKEND_HOST.to_string(),
            port,
            http_latency_ms: guard.http_latency_ms,
            ws_connected: guard.ws_connected,
            telemetry_stale,
            reconnect_attempts: guard.reconnect_attempts,
            last_error: guard.last_error.clone(),
            last_telemetry: guard.last_telemetry.clone(),
            last_updated_ms: guard.last_updated_ms,
        }
    }

    pub fn snapshot(&self) -> BackendBridgeSnapshot {
        let guard = self.inner.lock().unwrap();
        Self::build_snapshot_locked(&guard, self.port, self.timing.telemetry_stale_after)
    }

    /// Instância do backend AUTENTICADA e ATUALMENTE CONECTADA
    /// (Fase 08.6, item 7) — o Backend Session ID VIGENTE.
    ///
    /// Devolve `Some(instance_id)` SOMENTE quando há sessão ativa com
    /// `instance_id` conhecido E o estado é `Connected`: a instância
    /// vigente é a da conexão atual, confirmada pelo ciclo de conexão
    /// do backend (o `instance_id` só é conhecido após o handshake de
    /// saúde com o backend). `None` quando desconectado, reconectando,
    /// sem sessão ativa ou sem identidade confirmada.
    ///
    /// É ESTA a fonte da verdade sobre "qual instância está conectada
    /// agora" — nunca o histórico de instâncias que já concederam algo.
    /// Uma concessão que chegue com outro identificador, ou quando não
    /// há instância vigente, não pode ser validada contra a instância
    /// atual e é descartada pelo Capture Manager. A troca de instância
    /// é confirmada pelo ciclo de conexão do backend (uma nova conexão
    /// com handshake), não pela chegada de uma concessão com outro
    /// identificador.
    pub fn current_backend_session_id(&self) -> Option<String> {
        let guard = self.inner.lock().ok()?;
        if guard.state != ConnectionState::Connected {
            return None;
        }
        guard.active_session.as_ref()?.instance_id.clone()
    }

    pub fn recent_logs(&self, limit: usize) -> Vec<BackendLogEntry> {
        let guard = self.inner.lock().unwrap();
        let take = limit.clamp(1, MAX_LOG_ENTRIES);
        guard
            .logs
            .iter()
            .rev()
            .take(take)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    fn emit_snapshot(&self, app: Option<&AppHandle>, snap: &BackendBridgeSnapshot) {
        if let Some(handle) = app {
            let _ = handle.emit("nexa://backend-state", snap);
        }
    }

    fn push_session_log(
        &self,
        app: Option<&AppHandle>,
        session_token: Option<&str>,
        source: &str,
        level: &str,
        raw_msg: &str,
    ) {
        let entry = {
            let mut guard = self.inner.lock().unwrap();
            let active_tok = guard
                .active_session
                .as_ref()
                .map(|s| s.token.as_str());
            let effective_tok = session_token.or(active_tok);
            let clean = sanitize_log_line(raw_msg, effective_tok);
            if clean.is_empty() {
                return;
            }
            if guard.logs.len() >= MAX_LOG_ENTRIES {
                guard.logs.pop_front();
            }
            let entry = BackendLogEntry {
                id: guard.next_log_id,
                timestamp_ms: now_epoch_ms(),
                source: source.to_string(),
                level: level.to_string(),
                message: clean,
            };
            guard.next_log_id += 1;
            guard.logs.push_back(entry.clone());
            entry
        };

        if let Some(handle) = app {
            let _ = handle.emit("nexa://backend-log", &entry);
        }
    }

    fn set_session_state(
        &self,
        app: Option<&AppHandle>,
        session_id: Option<u64>,
        state: ConnectionState,
        error: Option<BackendDiagnosticIssue>,
    ) -> Option<BackendBridgeSnapshot> {
        let snap = {
            let mut guard = self.inner.lock().unwrap();
            if let Some(sid) = session_id {
                let current_sid = guard.active_session.as_ref().map(|s| s.session_id);
                if current_sid != Some(sid) {
                    return None;
                }
            }
            guard.state = state;
            guard.last_error = error;
            guard.last_updated_ms = now_epoch_ms();
            if matches!(
                state,
                ConnectionState::Disconnected | ConnectionState::Stopping | ConnectionState::Error
            ) {
                guard.ws_connected = false;
            }
            Self::build_snapshot_locked(&guard, self.port, self.timing.telemetry_stale_after)
        };
        self.emit_snapshot(app, &snap);
        Some(snap)
    }

    async fn fail_and_cleanup_session(
        &self,
        app: Option<&AppHandle>,
        session_id: u64,
        session_token: &str,
        issue: BackendDiagnosticIssue,
    ) -> BackendDiagnosticIssue {
        self.push_session_log(
            app,
            Some(session_token),
            "rust.orchestrator",
            "ERROR",
            &format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
        );

        let failed_session = {
            let mut guard = self.inner.lock().unwrap();
            let matches_session = guard
                .active_session
                .as_ref()
                .map(|s| s.session_id == session_id)
                .unwrap_or(false);
            if matches_session {
                guard.state = ConnectionState::Error;
                guard.ws_connected = false;
                guard.backend_version = None;
                guard.http_latency_ms = None;
                guard.last_telemetry_at = None;
                guard.last_error = Some(issue.clone());
                guard.last_updated_ms = now_epoch_ms();
                let snap = Self::build_snapshot_locked(
                    &guard,
                    self.port,
                    self.timing.telemetry_stale_after,
                );
                let taken = guard.active_session.take();
                drop(guard);
                self.emit_snapshot(app, &snap);
                taken
            } else {
                None
            }
        };

        if let Some(session) = failed_session {
            self.teardown_session(app, session).await;
        }

        issue
    }

    async fn teardown_session(&self, app: Option<&AppHandle>, mut session: SessionContext) {
        let sid = session.session_id;
        let tok = session.token.clone();
        session.cancel.cancel();

        if let Some(pid) = session.pid {
            let shutdown_url = format!("http://{}:{}/api/v1/system/shutdown", BACKEND_HOST, self.port);
            let _ = timeout(
                Duration::from_millis(600),
                self.http
                    .post(&shutdown_url)
                    .header("X-Nexa-Token", &tok)
                    .send(),
            )
            .await;

            if let Some(mut child) = session.child.take() {
                match timeout(Duration::from_secs(2), child.wait()).await {
                    Ok(Ok(status)) => {
                        self.push_session_log(
                            app,
                            Some(&tok),
                            "rust.orchestrator",
                            "INFO",
                            &format!("Sessao #{sid} (PID {pid}) encerrada graciosamente ({status})."),
                        );
                    }
                    Ok(Err(wait_err)) => {
                        self.push_session_log(
                            app,
                            Some(&tok),
                            "rust.orchestrator",
                            "ERROR",
                            &format!("Falha ao confirmar encerramento da sessao #{sid} (PID {pid}): {wait_err}"),
                        );
                        kill_child_tree(Some(pid), &mut child).await;
                        let _ = timeout(Duration::from_secs(2), child.wait()).await;
                    }
                    Err(_) => {
                        kill_child_tree(Some(pid), &mut child).await;
                        let kill_confirmed = timeout(Duration::from_secs(2), child.wait()).await;
                        let confirm_msg = match kill_confirmed {
                            Ok(Ok(status)) => format!("confirmado ({status})"),
                            Ok(Err(e)) => format!("erro ao aguardar termino ({e})"),
                            Err(_) => "timeout ao confirmar termino do processo".into(),
                        };
                        self.push_session_log(
                            app,
                            Some(&tok),
                            "rust.orchestrator",
                            "WARN",
                            &format!("Sessao #{sid} (PID {pid}) finalizada forcadamente apos timeout ({confirm_msg})."),
                        );
                    }
                }
            }
        } else if let Some(mut child) = session.child.take() {
            kill_child_tree(None, &mut child).await;
            let _ = timeout(Duration::from_secs(1), child.wait()).await;
        }

        for mut handle in session.task_handles.drain(..) {
            if timeout(Duration::from_secs(2), &mut handle).await.is_err() {
                handle.abort();
                let _ = handle.await;
                self.push_session_log(
                    app,
                    Some(&tok),
                    "rust.orchestrator",
                    "WARN",
                    &format!("Tarefa assincrona residual da sessao #{sid} cancelada forcadamente apos timeout."),
                );
            }
        }
    }
    pub async fn start_managed(
        &self,
        app: Option<AppHandle>,
    ) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        let _guard = self.lifecycle_lock.lock().await;
        self.start_managed_inner(app.as_ref()).await
    }

    async fn start_managed_inner(
        &self,
        app: Option<&AppHandle>,
    ) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        let existing_connected_snapshot: Option<BackendBridgeSnapshot> = {
            let guard = self.inner.lock().unwrap();
            if guard.state == ConnectionState::Connected
                && guard.active_session.is_some()
                && guard.ws_connected
            {
                Some(Self::build_snapshot_locked(
                    &guard,
                    self.port,
                    self.timing.telemetry_stale_after,
                ))
            } else {
                None
            }
        };

        if let Some(snap) = existing_connected_snapshot {
            return Ok(snap);
        }

        let stale_session = {
            let mut guard = self.inner.lock().unwrap();
            guard.ws_connected = false;
            guard.backend_version = None;
            guard.http_latency_ms = None;
            guard.last_telemetry_at = None;
            guard.active_session.take()
        };
        if let Some(prev) = stale_session {
            self.teardown_session(app, prev).await;
        }

        let token = generate_session_token();
        let (session_id, cancel_arc) = {
            let mut guard = self.inner.lock().unwrap();
            let sid = guard.next_session_seq;
            guard.next_session_seq += 1;
            let ctx = SessionContext::new(sid, token.clone());
            let cancel = ctx.cancel.clone();
            guard.active_session = Some(ctx);
            guard.state = ConnectionState::Starting;
            guard.last_error = None;
            guard.reconnect_attempts = 0;
            guard.last_updated_ms = now_epoch_ms();
            let snap =
                Self::build_snapshot_locked(&guard, self.port, self.timing.telemetry_stale_after);
            drop(guard);
            self.emit_snapshot(app, &snap);
            (sid, cancel)
        };

        self.push_session_log(
            app,
            Some(&token),
            "rust.orchestrator",
            "INFO",
            &format!(
                "Iniciando sessÃ£o #{session_id} do backend Python local em {}:{}...",
                BACKEND_HOST, self.port
            ),
        );

        if is_local_port_in_use(self.port) {
            let issue = self.diagnose_port_conflict().await;
            return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
        }

        if cancel_arc.is_cancelled() {
            return Ok(self.snapshot());
        }

        let (python_exe, run_script) = match resolve_backend_paths() {
            Ok(paths) => paths,
            Err(issue) => return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await),
        };

        let mut cmd = Command::new(&python_exe);
        cmd.arg(&run_script)
            .env("NEXA_SESSION_TOKEN", &token)
            .env("NEXA_HOST", BACKEND_HOST)
            .env("NEXA_PORT", self.port.to_string())
            .env("PYTHONUNBUFFERED", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let issue = BackendDiagnosticIssue {
                    code: "SPAWN_FAILED".into(),
                    severity: "error".into(),
                    title: "Falha ao iniciar processo Python".into(),
                    detail: format!("NÃ£o foi possÃ­vel executar '{}': {}", python_exe.display(), err),
                    action_hint: "Verifique permissÃµes e integridade do ambiente 'backend/.venv'.".into(),
                };
                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
            }
        };
        let pid = child.id();

        let mut handles: Vec<JoinHandle<()>> = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            let bridge_clone = self.clone();
            let app_clone = app.cloned();
            let tok_clone = token.clone();
            let cancel_clone = cancel_arc.clone();
            handles.push(tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                loop {
                    tokio::select! {
                        _ = cancel_clone.cancelled() => break,
                        res = lines.next_line() => {
                            match res {
                                Ok(Some(line)) => {
                                    bridge_clone.push_session_log(app_clone.as_ref(), Some(&tok_clone), "python.stdout", "INFO", &line);
                                }
                                _ => break,
                            }
                        }
                    }
                }
            }));
        }

        if let Some(stderr) = child.stderr.take() {
            let bridge_clone = self.clone();
            let app_clone = app.cloned();
            let tok_clone = token.clone();
            let cancel_clone = cancel_arc.clone();
            handles.push(tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                loop {
                    tokio::select! {
                        _ = cancel_clone.cancelled() => break,
                        res = lines.next_line() => {
                            match res {
                                Ok(Some(line)) => {
                                    bridge_clone.push_session_log(app_clone.as_ref(), Some(&tok_clone), "python.stderr", "WARN", &line);
                                }
                                _ => break,
                            }
                        }
                    }
                }
            }));
        }

        {
            let mut guard = self.inner.lock().unwrap();
            if let Some(ref mut sess) = guard.active_session {
                if sess.session_id == session_id {
                    sess.child = Some(child);
                    sess.pid = pid;
                    sess.task_handles.extend(handles);
                }
            }
        }

        let _ = self.set_session_state(app, Some(session_id), ConnectionState::Connecting, None);

        let health_url = format!("http://{}:{}/api/v1/health", BACKEND_HOST, self.port);
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut verified_health: Option<(HealthResponse, u64)> = None;
        while Instant::now() < deadline {
            if cancel_arc.is_cancelled() {
                return Ok(self.snapshot());
            }

            let exited_early = {
                let mut guard = self.inner.lock().unwrap();
                if let Some(ref mut sess) = guard.active_session {
                    if sess.session_id == session_id {
                        if let Some(ref mut c) = sess.child {
                            matches!(c.try_wait(), Ok(Some(_)))
                        } else {
                            false
                        }
                    } else {
                        true
                    }
                } else {
                    true
                }
            };

            if exited_early {
                let issue = BackendDiagnosticIssue {
                    code: "BACKEND_EXITED_EARLY".into(),
                    severity: "error".into(),
                    title: "Backend Python encerrou durante a inicializaÃ§Ã£o".into(),
                    detail: "O processo filho terminou antes de responder ao healthcheck autenticado.".into(),
                    action_hint: "Inspecione os logs 'python.stderr' na Central de DiagnÃ³stico.".into(),
                };
                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
            }

            let t0 = Instant::now();
            if let Ok(resp) = self
                .http
                .get(&health_url)
                .header("X-Nexa-Token", &token)
                .send()
                .await
            {
                let latency = t0.elapsed().as_millis() as u64;
                if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                    let issue = BackendDiagnosticIssue {
                        code: "AUTH_REJECTED".into(),
                        severity: "error".into(),
                        title: "Falha de autenticaÃ§Ã£o local".into(),
                        detail: "O servidor na porta 8765 rejeitou o token efÃªmero da sessÃ£o.".into(),
                        action_hint: "Verifique se hÃ¡ outra instÃ¢ncia ocupando a porta 8765.".into(),
                    };
                    return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
                }

                if resp.status().is_success() {
                    match resp.json::<HealthResponse>().await {
                        Ok(payload) => {
                            if let Err(issue) = validate_backend_version(&payload.version) {
                                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
                            }
                            if payload.protocol_version.trim() != EXPECTED_PROTOCOL_VERSION {
                                let issue = BackendDiagnosticIssue {
                                    code: "PROTOCOL_MISMATCH".into(),
                                    severity: "error".into(),
                                    title: "VersÃ£o de protocolo incompatÃ­vel".into(),
                                    detail: format!(
                                        "Protocolo esperado {}, recebido {}.",
                                        EXPECTED_PROTOCOL_VERSION, payload.protocol_version
                                    ),
                                    action_hint: "Sincronize backend e aplicativo desktop.".into(),
                                };
                                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
                            }
                            if let Some(expected_pid) = pid {
                                if payload.pid != expected_pid && !cfg!(windows) {
                                    let issue = BackendDiagnosticIssue {
                                        code: "PID_MISMATCH".into(),
                                        severity: "error".into(),
                                        title: "DivergÃªncia de PID do backend".into(),
                                        detail: format!(
                                            "Processo iniciado com PID {}, mas /health respondeu PID {}.",
                                            expected_pid, payload.pid
                                        ),
                                        action_hint: "Encerre instÃ¢ncias antigas e reinicie o backend.".into(),
                                    };
                                    return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
                                }
                            }
                            verified_health = Some((payload, latency));
                            break;
                        }
                        Err(parse_err) => {
                            let issue = BackendDiagnosticIssue {
                                code: "INVALID_CONTRACT".into(),
                                severity: "error".into(),
                                title: "Contrato HealthResponse invÃ¡lido".into(),
                                detail: format!("Resposta incompatÃ­vel de /api/v1/health: {parse_err}"),
                                action_hint: "Verifique a integridade do cÃ³digo do backend Python.".into(),
                            };
                            return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
                        }
                    }
                }
            }

            tokio::select! {
                _ = cancel_arc.cancelled() => return Ok(self.snapshot()),
                _ = sleep(Duration::from_millis(200)) => {}
            }
        }
        let (health_data, latency_ms) = match verified_health {
            Some(v) => v,
            None => {
                let issue = BackendDiagnosticIssue {
                    code: "STARTUP_TIMEOUT".into(),
                    severity: "error".into(),
                    title: "Tempo esgotado na inicializaÃ§Ã£o do backend".into(),
                    detail: format!(
                        "O backend Python nÃ£o ficou saudÃ¡vel em {}:{} dentro de 12 segundos.",
                        BACKEND_HOST, self.port
                    ),
                    action_hint: "Verifique logs Python ou execute 'bun run backend:check'.".into(),
                };
                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
            }
        };

        let ws_bridge = self.clone();
        let (ws_ready_tx, ws_ready_rx) = oneshot::channel::<Result<(), BackendDiagnosticIssue>>();
        let ws_app = app.cloned();
        let ws_token = token.clone();
        let ws_instance_id = health_data.instance_id.clone();
        let ws_cancel = cancel_arc.clone();

        let ws_handle = tokio::spawn(async move {
            ws_bridge
                .run_ws_supervisor(
                    ws_app,
                    session_id,
                    ws_token,
                    ws_instance_id,
                    Some(health_data.pid),
                    ws_cancel,
                    Some(ws_ready_tx),
                )
                .await;
        });

        {
            let mut guard = self.inner.lock().unwrap();
            if let Some(ref mut sess) = guard.active_session {
                if sess.session_id == session_id {
                    sess.instance_id = Some(health_data.instance_id.clone());
                    sess.pid = Some(health_data.pid);
                    sess.task_handles.push(ws_handle);
                    guard.backend_version = Some(health_data.version.clone());
                    guard.http_latency_ms = Some(latency_ms);
                    guard.last_updated_ms = now_epoch_ms();
                }
            }
        }

        match timeout(self.timing.connect_timeout, ws_ready_rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(issue))) => {
                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
            }
            Ok(Err(_)) | Err(_) => {
                let issue = BackendDiagnosticIssue {
                    code: "WS_HANDSHAKE_TIMEOUT".into(),
                    severity: "error".into(),
                    title: "Falha ao estabelecer stream WebSocket".into(),
                    detail: "O canal de telemetria em tempo real nao concluiu o handshake dentro do limite.".into(),
                    action_hint: "Verifique bloqueios locais ou reinicie o backend Python.".into(),
                };
                return Err(self.fail_and_cleanup_session(app, session_id, &token, issue).await);
            }
        }

        let final_snap = self.snapshot();
        self.push_session_log(
            app,
            Some(&token),
            "rust.orchestrator",
            "INFO",
            &format!(
                "Sessao #{session_id} conectada: PID {}, v{}, instancia {} ({}ms).",
                health_data.pid, health_data.version, health_data.instance_id, latency_ms
            ),
        );

        Ok(final_snap)
    }
    async fn diagnose_port_conflict(&self) -> BackendDiagnosticIssue {
        let root_url = format!("http://{}:{}/", BACKEND_HOST, self.port);
        if let Ok(resp) = self.http.get(&root_url).send().await {
            if let Ok(ident) = resp.json::<BackendIdentity>().await {
                return BackendDiagnosticIssue {
                    code: "PORT_OCCUPIED".into(),
                    severity: "error".into(),
                    title: "InstÃ¢ncia externa detectada na porta 8765".into(),
                    detail: format!(
                        "Outro processo ('{}' v{}) jÃ¡ estÃ¡ escutando em {}:{}.",
                        ident.name, ident.version, BACKEND_HOST, self.port
                    ),
                    action_hint: "Feche o processo externo na porta 8765 antes de iniciar o backend gerenciado.".into(),
                };
            }
        }

        BackendDiagnosticIssue {
            code: "PORT_OCCUPIED".into(),
            severity: "error".into(),
            title: "Porta local 8765 ocupada".into(),
            detail: format!(
                "A porta {}:{} jÃ¡ estÃ¡ em uso por outro processo no sistema.",
                BACKEND_HOST, self.port
            ),
            action_hint: "Libere a porta TCP 8765 e clique em Reiniciar.".into(),
        }
    }
    async fn run_ws_supervisor(
        &self,
        app: Option<AppHandle>,
        session_id: u64,
        token: String,
        expected_instance_id: String,
        expected_pid: Option<u32>,
        cancel: Arc<SessionCancel>,
        mut initial_ready: Option<oneshot::Sender<Result<(), BackendDiagnosticIssue>>>,
    ) {
        let ws_url = format!("ws://{}:{}/api/v1/ws/telemetry", BACKEND_HOST, self.port);
        let mut ping_seq: u64 = 1;

        loop {
            if cancel.is_cancelled() {
                break;
            }

            {
                let guard = self.inner.lock().unwrap();
                let is_current = guard
                    .active_session
                    .as_ref()
                    .map(|s| s.session_id == session_id)
                    .unwrap_or(false);
                if !is_current || guard.state == ConnectionState::Stopping {
                    break;
                }
            }

            let mut request = match ws_url.as_str().into_client_request() {
                Ok(req) => req,
                Err(_) => break,
            };
            if let Ok(val) = HeaderValue::from_str(&token) {
                request.headers_mut().insert("X-Nexa-Token", val);
            }
            if let Ok(origin_val) = HeaderValue::from_str("http://127.0.0.1:1420") {
                request.headers_mut().insert("Origin", origin_val);
            }

            let connect_res = timeout(self.timing.connect_timeout, connect_async(request)).await;

            match connect_res {
                Ok(Ok((ws_stream, _))) => {
                    let connected_at = Instant::now();
                    let mut last_activity = Instant::now();
                    let mut awaiting_pong_since: Option<Instant> = None;

                    let snap_opt = {
                        let mut guard = self.inner.lock().unwrap();
                        let is_current = guard
                            .active_session
                            .as_ref()
                            .map(|s| s.session_id == session_id)
                            .unwrap_or(false);
                        if !is_current {
                            None
                        } else {
                            guard.ws_connected = true;
                            guard.state = ConnectionState::Connected;
                            guard.last_error = None;
                            guard.last_updated_ms = now_epoch_ms();
                            Some(Self::build_snapshot_locked(
                                &guard,
                                self.port,
                                self.timing.telemetry_stale_after,
                            ))
                        }
                    };
                    if let Some(snap) = snap_opt {
                        self.emit_snapshot(app.as_ref(), &snap);
                        if let Some(tx) = initial_ready.take() { let _ = tx.send(Ok(())); }
                    } else {
                        break;
                    }

                    self.push_session_log(
                        app.as_ref(),
                        Some(&token),
                        "rust.ws",
                        "INFO",
                        &format!("Stream WebSocket da sessÃ£o #{session_id} estabelecido."),
                    );

                    let (mut write, mut read) = ws_stream.split();
                    let mut hb_interval = tokio::time::interval(self.timing.heartbeat_interval);
                    hb_interval.tick().await;

                    let mut disconnect_issue: Option<BackendDiagnosticIssue> = None;
                    loop {
                        if connected_at.elapsed() >= self.timing.stable_connection_window {
                            let mut guard = self.inner.lock().unwrap();
                            if guard.active_session.as_ref().map(|s| s.session_id) == Some(session_id)
                                && guard.reconnect_attempts > 0
                            {
                                guard.reconnect_attempts = 0;
                            }
                        }

                        tokio::select! {
                            _ = cancel.cancelled() => {
                                let _ = write.close().await;
                                return;
                            }
                            _ = hb_interval.tick() => {
                                let timed_out = if let Some(sent_at) = awaiting_pong_since {
                                    sent_at.elapsed() >= self.timing.heartbeat_timeout
                                } else {
                                    last_activity.elapsed() >= self.timing.heartbeat_timeout
                                };

                                if timed_out {
                                    disconnect_issue = Some(BackendDiagnosticIssue {
                                        code: "HEARTBEAT_TIMEOUT".into(),
                                        severity: "warning".into(),
                                        title: "Backend nÃ£o respondeu ao heartbeat".into(),
                                        detail: format!(
                                            "Nenhuma resposta PONG ou telemetria recebida em {}s.",
                                            self.timing.heartbeat_timeout.as_secs()
                                        ),
                                        action_hint: "Reconectando automaticamente ao stream de telemetria.".into(),
                                    });
                                    let _ = write.close().await;
                                    break;
                                }

                                let ping_payload = serde_json::json!({
                                    "type": "ping",
                                    "id": format!("hb-{}-{}", session_id, ping_seq),
                                })
                                .to_string();
                                ping_seq += 1;

                                if write.send(Message::Text(ping_payload.into())).await.is_err() {
                                    break;
                                }
                                if awaiting_pong_since.is_none() {
                                    awaiting_pong_since = Some(Instant::now());
                                }
                            }
                            msg_opt = read.next() => {
                                match msg_opt {
                                    Some(Ok(Message::Text(text))) => {
                                        let raw_str = text.as_str();
                                        let parsed_val: Option<Value> = serde_json::from_str(raw_str).ok();
                                        let kind = parsed_val
                                            .as_ref()
                                            .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_string));

                                        match kind.as_deref() {
                                            Some("pong") => {
                                                match parse_and_validate_heartbeat(raw_str, &expected_instance_id) {
                                                    Ok(_) => {
                                                        last_activity = Instant::now();
                                                        awaiting_pong_since = None;
                                                    }
                                                    Err(reason) => {
                                                        disconnect_issue = Some(BackendDiagnosticIssue {
                                                            code: "INSTANCE_MISMATCH".into(),
                                                            severity: "error".into(),
                                                            title: "Resposta de heartbeat invÃ¡lida".into(),
                                                            detail: reason,
                                                            action_hint: "Reinicie o backend para restaurar a identidade da sessÃ£o.".into(),
                                                        });
                                                        let _ = write.close().await;
                                                        break;
                                                    }
                                                }
                                            }
                                            Some("telemetry") => {
                                                match parse_and_validate_telemetry_packet(raw_str, &expected_instance_id, expected_pid) {
                                                    Ok(_) => {
                                                        last_activity = Instant::now();
                                                        awaiting_pong_since = None;
                                                        if let Some(val) = parsed_val {
                                                            {
                                                                let mut guard = self.inner.lock().unwrap();
                                                                if guard.active_session.as_ref().map(|s| s.session_id) != Some(session_id) {
                                                                    return;
                                                                }
                                                                guard.last_telemetry = Some(val.clone());
                                                                guard.last_telemetry_at = Some(Instant::now());
                                                                guard.last_updated_ms = now_epoch_ms();
                                                            }
                                                            if let Some(ref handle) = app {
                                                                let _ = handle.emit("nexa://telemetry", &val);
                                                            }
                                                        }
                                                    }
                                                    Err(reason) => {
                                                        let code = if reason.contains("instance_id") || reason.contains("PID") {
                                                            "INSTANCE_MISMATCH"
                                                        } else {
                                                            "INVALID_CONTRACT"
                                                        };
                                                        disconnect_issue = Some(BackendDiagnosticIssue {
                                                            code: code.into(),
                                                            severity: "error".into(),
                                                            title: "Pacote de telemetria rejeitado".into(),
                                                            detail: reason,
                                                            action_hint: "Verifique a compatibilidade do backend Python.".into(),
                                                        });
                                                        let _ = write.close().await;
                                                        break;
                                                    }
                                                }
                                            }
                                            _ => {
                                                disconnect_issue = Some(BackendDiagnosticIssue {
                                                    code: "INVALID_CONTRACT".into(),
                                                    severity: "error".into(),
                                                    title: "Mensagem WebSocket desconhecida".into(),
                                                    detail: "Quadro recebido sem campo 'type' vÃ¡lido ('telemetry' ou 'pong').".into(),
                                                    action_hint: "Verifique a versÃ£o do servidor backend.".into(),
                                                });
                                                let _ = write.close().await;
                                                break;
                                            }
                                        }
                                    }
                                    Some(Ok(Message::Ping(data))) => {
                                        last_activity = Instant::now();
                                        let _ = write.send(Message::Pong(data)).await;
                                    }
                                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    if let Some(ref issue) = disconnect_issue {
                        if issue.is_permanent() {
                            if let Some(tx) = initial_ready.take() { let _ = tx.send(Err(issue.clone())); } else { self.fail_and_cleanup_session(app.as_ref(), session_id, &token, issue.clone()).await; }
                            return;
                        }
                    }
                }
                Ok(Err(err)) => {
                    let msg = err.to_string();
                    if msg.contains("401") || msg.contains("403") || msg.contains("1008") {
                        let issue = BackendDiagnosticIssue {
                            code: "AUTH_REJECTED".into(),
                            severity: "error".into(),
                            title: "AutenticaÃ§Ã£o WebSocket rejeitada".into(),
                            detail: format!("Handshake recusado pelo servidor: {msg}"),
                            action_hint: "Reinicie o backend para renovar o token efÃªmero da sessÃ£o.".into(),
                        };
                        if let Some(tx) = initial_ready.take() { let _ = tx.send(Err(issue.clone())); } else { self.fail_and_cleanup_session(app.as_ref(), session_id, &token, issue).await; }
                        return;
                    }
                }
                Err(_) => {}
            }

            if cancel.is_cancelled() {
                break;
            }

            let (attempt_num, should_abort, snap_opt) = {
                let mut guard = self.inner.lock().unwrap();
                let is_current = guard
                    .active_session
                    .as_ref()
                    .map(|s| s.session_id == session_id)
                    .unwrap_or(false);
                if !is_current || guard.state == ConnectionState::Stopping {
                    break;
                }
                guard.ws_connected = false;
                guard.reconnect_attempts += 1;
                let attempts = guard.reconnect_attempts;
                if attempts > self.timing.max_reconnect_attempts {
                    let issue = BackendDiagnosticIssue {
                        code: "WS_RECONNECT_EXHAUSTED".into(),
                        severity: "error".into(),
                        title: "Falha persistente na telemetria WebSocket".into(),
                        detail: format!(
                            "NÃ£o foi possÃ­vel manter conexÃ£o estÃ¡vel apÃ³s {} tentativas.",
                            self.timing.max_reconnect_attempts
                        ),
                        action_hint: "Clique em Reiniciar para reabrir a sessÃ£o do backend.".into(),
                    };
                    guard.state = ConnectionState::Error;
                    guard.last_error = Some(issue);
                    guard.last_updated_ms = now_epoch_ms();
                    (
                        attempts,
                        true,
                        Some(Self::build_snapshot_locked(
                            &guard,
                            self.port,
                            self.timing.telemetry_stale_after,
                        )),
                    )
                } else {
                    guard.state = ConnectionState::Reconnecting;
                    guard.last_updated_ms = now_epoch_ms();
                    (
                        attempts,
                        false,
                        Some(Self::build_snapshot_locked(
                            &guard,
                            self.port,
                            self.timing.telemetry_stale_after,
                        )),
                    )
                }
            };

            if let Some(snap) = snap_opt {
                self.emit_snapshot(app.as_ref(), &snap);
            }

            if should_abort {
                self.push_session_log(
                    app.as_ref(),
                    Some(&token),
                    "rust.ws",
                    "ERROR",
                    "Limite de tentativas de reconexÃ£o WebSocket atingido.",
                );
                break;
            }

            let backoff_ms = (400u64.saturating_mul(1u64 << attempt_num.min(4))).min(8_000);
            self.push_session_log(
                app.as_ref(),
                Some(&token),
                "rust.ws",
                "WARN",
                &format!(
                    "Reconectando telemetria da sessÃ£o #{session_id} (tentativa {}/{}) em {}ms...",
                    attempt_num, self.timing.max_reconnect_attempts, backoff_ms
                ),
            );

            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = sleep(Duration::from_millis(backoff_ms)) => {}
            }
        }
    }
    pub async fn stop_managed(&self, app: Option<AppHandle>) -> BackendBridgeSnapshot {
        let _guard = self.lifecycle_lock.lock().await;
        self.stop_managed_inner(app.as_ref()).await
    }

    async fn stop_managed_inner(&self, app: Option<&AppHandle>) -> BackendBridgeSnapshot {
        let session_opt = {
            let mut guard = self.inner.lock().unwrap();
            guard.state = ConnectionState::Stopping;
            guard.ws_connected = false;
            guard.last_updated_ms = now_epoch_ms();
            let snap =
                Self::build_snapshot_locked(&guard, self.port, self.timing.telemetry_stale_after);
            let sess = guard.active_session.take();
            drop(guard);
            self.emit_snapshot(app, &snap);
            sess
        };

        if let Some(session) = session_opt {
            self.teardown_session(app, session).await;
        }

        let final_snap = {
            let mut guard = self.inner.lock().unwrap();
            guard.state = ConnectionState::Disconnected;
            guard.backend_version = None;
            guard.http_latency_ms = None;
            guard.ws_connected = false;
            guard.last_telemetry_at = None;
            guard.last_telemetry = None;
            guard.reconnect_attempts = 0;
            guard.last_error = None;
            guard.last_updated_ms = now_epoch_ms();
            Self::build_snapshot_locked(&guard, self.port, self.timing.telemetry_stale_after)
        };

        self.emit_snapshot(app, &final_snap);
        final_snap
    }

    pub async fn restart_managed(
        &self,
        app: Option<AppHandle>,
    ) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        let _guard = self.lifecycle_lock.lock().await;
        let _ = self.stop_managed_inner(app.as_ref()).await;
        sleep(Duration::from_millis(120)).await;
        self.start_managed_inner(app.as_ref()).await
    }

    pub fn validate_post_endpoint(path: &str) -> Result<(), BackendDiagnosticIssue> {
        if path.contains("..") || path.contains('?') || path.contains('#') || path.contains('\\') {
            return Err(BackendDiagnosticIssue {
                code: "ENDPOINT_NOT_ALLOWED".into(),
                severity: "error".into(),
                title: "Caminho POST invalido".into(),
                detail: format!("O caminho {} contem caracteres ou segmentos nao permitidos.", path),
                action_hint: "Use apenas rotas exatas homologadas.".into(),
            });
        }
        match path {
            "/api/v1/resources/profile" | "/api/v1/resources/profile/select" | "/api/v1/resources/policies" | "/api/v1/resources/pause" | "/api/v1/resources/resume" | "/api/v1/resources/consumers/visual_capture/state" | "/api/v1/resources/consumers/floating_overlay/state" => Ok(()),
            _ => Err(BackendDiagnosticIssue {
                code: "ENDPOINT_NOT_ALLOWED".into(),
                severity: "error".into(),
                title: "Endpoint POST nao homologado".into(),
                detail: format!("O endpoint {} nao esta na whitelist POST do bridge.", path),
                action_hint: "Use apenas endpoints POST homologados.".into(),
            }),
        }
    }

    pub fn validate_get_endpoint(path: &str) -> Result<String, BackendDiagnosticIssue> {
        if path.contains("..") || path.contains('#') || path.contains('\\') {
            return Err(BackendDiagnosticIssue {
                code: "ENDPOINT_NOT_ALLOWED".into(),
                severity: "error".into(),
                title: "Caminho GET invalido".into(),
                detail: format!("O caminho {} contem segmentos nao permitidos.", path),
                action_hint: "Use apenas rotas GET homologadas.".into(),
            });
        }
        let (base_path, query_opt) = match path.split_once('?') {
            Some((b, q)) => (b, Some(q)),
            None => (path, None),
        };
        if let Some(query) = query_opt {
            if base_path != "/api/v1/resources/decisions" {
                return Err(BackendDiagnosticIssue {
                    code: "ENDPOINT_NOT_ALLOWED".into(),
                    severity: "error".into(),
                    title: "Query string nao permitida nesta rota".into(),
                    detail: format!("A rota {} nao aceita parametros de query.", base_path),
                    action_hint: "Remova os parametros de query desta requisicao.".into(),
                });
            }
            let mut parsed_limit: Option<usize> = None;
            for pair in query.split('&') {
                if pair.is_empty() { continue; }
                let (k, v) = pair.split_once('=').ok_or_else(|| BackendDiagnosticIssue {
                    code: "INVALID_QUERY_PARAM".into(),
                    severity: "error".into(),
                    title: "Parametro de query invalido".into(),
                    detail: format!("Parametro malformado em {}", path),
                    action_hint: "Use ?limit=<1..500>.".into(),
                })?;
                if k != "limit" {
                    return Err(BackendDiagnosticIssue {
                        code: "INVALID_QUERY_PARAM".into(),
                        severity: "error".into(),
                        title: "Parametro de query nao homologado".into(),
                        detail: format!("Parametro '{}' nao e permitido.", k),
                        action_hint: "Apenas o parametro 'limit' (1..500) e aceito.".into(),
                    });
                }
                let val: usize = v.parse().map_err(|_| BackendDiagnosticIssue {
                    code: "INVALID_QUERY_PARAM".into(),
                    severity: "error".into(),
                    title: "Valor de limit invalido".into(),
                    detail: format!("limit='{}' deve ser um numero inteiro entre 1 e 500.", v),
                    action_hint: "Informe um valor entre 1 e 500.".into(),
                })?;
                if !(1..=500).contains(&val) {
                    return Err(BackendDiagnosticIssue {
                        code: "INVALID_QUERY_PARAM".into(),
                        severity: "error".into(),
                        title: "Valor de limit fora do intervalo".into(),
                        detail: format!("limit={} deve estar entre 1 e 500.", val),
                        action_hint: "Informe um valor entre 1 e 500.".into(),
                    });
                }
                parsed_limit = Some(val);
            }
            if let Some(lim) = parsed_limit {
                return Ok(format!("/api/v1/resources/decisions?limit={}", lim));
            }
        }
        match base_path {
            "/api/v1/health" | "/api/v1/system/info" | "/api/v1/system/metrics"

            | "/api/v1/services" | "/api/v1/hardware/info" | "/api/v1/hardware/metrics"
            | "/api/v1/hardware/capabilities" | "/api/v1/hardware/gpus" | "/api/v1/hardware/diagnostics"
            | "/api/v1/resources/status" | "/api/v1/resources/budget" | "/api/v1/resources/profiles" | "/api/v1/resources/decisions" | "/api/v1/resources/workloads" | "/api/v1/resources/policies" | "/api/v1/resources/diagnostics" => Ok(base_path.to_string()),
            _ => Err(BackendDiagnosticIssue {
                code: "ENDPOINT_NOT_ALLOWED".into(),
                severity: "error".into(),
                title: "Endpoint nao homologado".into(),
                detail: format!("A rota '{}' nao possui contrato validado.", path),
                action_hint: "Use apenas endpoints documentados da API v1.".into(),
            }),
        }
    }

    pub fn validate_post_body(path: &str, body: &Option<Value>) -> Result<(), BackendDiagnosticIssue> {
        let invalid = |detail: String| BackendDiagnosticIssue {
            code: "INVALID_POST_BODY".into(),
            severity: "error".into(),
            title: "Corpo POST invalido".into(),
            detail,
            action_hint: "Confira os campos da requisicao antes de enviar.".into(),
        };
        match path {
            "/api/v1/resources/profile/select" | "/api/v1/resources/profile" => {
                let Some(payload) = body else {
                    return Err(invalid("POST de perfil exige corpo JSON com 'mode'.".into()));
                };
                let req: ProfileSelectRequest = serde_json::from_value(payload.clone())
                    .map_err(|e| invalid(format!("Corpo de seleção de perfil inválido: {e}")))?;
                if req.mode != "Automatic" && req.mode != "Manual" {
                    return Err(invalid(format!("'mode' deve ser 'Automatic' ou 'Manual', recebido '{}'.", req.mode)));
                }
                if req.mode == "Manual" {
                    match req.profile.as_deref() {
                        None => {
                            return Err(invalid(
                                "Quando mode='Manual', o campo 'profile' é obrigatório.".into(),
                            ))
                        }
                        Some(p)
                            if !["Minimal", "Low", "Balanced", "High", "Extreme", "Custom"]
                                .contains(&p) =>
                        {
                            return Err(invalid(format!("Perfil desconhecido: '{p}'.")));
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            "/api/v1/resources/policies" => {
                let Some(payload) = body else {
                    return Err(invalid("POST de políticas exige corpo JSON.".into()));
                };
                let req: ResourcePolicyUpdateRequest = serde_json::from_value(payload.clone())
                    .map_err(|e| invalid(format!("Corpo de atualização de políticas inválido: {e}")))?;
                if let Some(v) = req.windows_ram_reserve_mb {
                    if !(512..=32768).contains(&v) {
                        return Err(invalid(format!(
                            "windows_ram_reserve_mb={v} fora do intervalo permitido (512..32768)."
                        )));
                    }
                }
                if let Some(v) = req.vram_reserve_mb {
                    if !(128..=16384).contains(&v) {
                        return Err(invalid(format!(
                            "vram_reserve_mb={v} fora do intervalo permitido (128..16384)."
                        )));
                    }
                }
                Ok(())
            }
            "/api/v1/resources/pause" | "/api/v1/resources/resume" => {
                if let Some(payload) = body {
                    if !payload.is_null() {
                        return Err(invalid(format!(
                            "{path} não aceita corpo de requisição."
                        )));
                    }
                }
                Ok(())
            }
            // Fase 09.2 (§7/§8): o contrato da negociação de estado de
            // consumidor é validado AQUI, antes do envio — estado do
            // ciclo de vida, valores não negativos e geração presente
            // quando informada. Sem esta validação, um corpo inválido
            // chegaria ao Python (422) ou, pior, uma transição
            // malformada seria aceita.
            "/api/v1/resources/consumers/visual_capture/state"
            | "/api/v1/resources/consumers/floating_overlay/state" => {
                let Some(payload) = body else {
                    return Err(invalid(
                        "POST de estado de consumidor exige corpo JSON com 'state'.".into(),
                    ));
                };
                let req: VisualCaptureStateRequest = serde_json::from_value(payload.clone())
                    .map_err(|e| invalid(format!("Corpo de estado de consumidor inválido: {e}")))?;
                if !["INACTIVE", "INITIALIZING", "ACTIVE", "SUSPENDED", "ENDED"]
                    .contains(&req.state.as_str())
                {
                    return Err(invalid(format!(
                        "'state' deve ser INACTIVE, INITIALIZING, ACTIVE, SUSPENDED ou ENDED, recebido '{}'.",
                        req.state
                    )));
                }
                if req.ram_mb < 0.0 || req.vram_mb < 0.0 {
                    return Err(invalid(
                        "'ram_mb' e 'vram_mb' devem ser maiores ou iguais a zero.".into(),
                    ));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub async fn fetch_authenticated_post(&self, path: &str, body: Option<Value>) -> Result<Value, BackendDiagnosticIssue> {
        Self::validate_post_endpoint(path)?;
        Self::validate_post_body(path, &body)?;

        let token = {
            let guard = self.inner.lock().unwrap();
            guard
                .active_session
                .as_ref()
                .map(|s| s.token.clone())
                .ok_or_else(|| BackendDiagnosticIssue {
                    code: "NOT_CONNECTED".into(),
                    severity: "warning".into(),
                    title: "Backend nao esta conectado".into(),
                    detail: "Inicie o backend local antes de enviar comandos.".into(),
                    action_hint: "Clique em Iniciar Backend na barra superior.".into(),
                })?
        };

        let url = format!("http://{}:{}{}", BACKEND_HOST, self.port, path);
        let mut req = self.http.post(&url).header("X-Nexa-Token", &token);
        if let Some(payload) = body {
            req = req.json(&payload);
        }

        let resp = req.send().await.map_err(|e| BackendDiagnosticIssue {
            code: "HTTP_UNREACHABLE".into(),
            severity: "error".into(),
            title: "Falha de comunicacao HTTP local".into(),
            detail: format!("Erro ao acessar {}: {}", path, e),
            action_hint: "Verifique o status do backend Python na Central de Diagnostico.".into(),
        })?;

        if !resp.status().is_success() {
            return Err(BackendDiagnosticIssue {
                code: format!("HTTP_{}", resp.status().as_u16()),
                severity: "error".into(),
                title: "Endpoint retornou erro".into(),
                detail: format!("POST {} respondeu com status HTTP {}.", path, resp.status()),
                action_hint: "Inspecione os logs do backend para mais detalhes.".into(),
            });
        }

        let contract_err = |e: reqwest::Error| BackendDiagnosticIssue {
            code: "INVALID_CONTRACT".into(),
            severity: "error".into(),
            title: "Contrato HTTP invalido retornado pelo backend".into(),
            detail: format!("Payload incompativel em {}: {}", path, e),
            action_hint: "Verifique a compatibilidade de versao do backend.".into(),
        };
        let validated: Result<Value, serde_json::Error> = match path {
            "/api/v1/resources/profile" | "/api/v1/resources/profile/select" | "/api/v1/resources/pause" | "/api/v1/resources/resume" => {
                serde_json::to_value(resp.json::<ResourceStatusResponse>().await.map_err(contract_err)?)
            }
            "/api/v1/resources/policies" => {
                serde_json::to_value(resp.json::<ResourcePolicyConfig>().await.map_err(contract_err)?)
            }
            // Fase 09.2 (§7/§8): a resposta da negociação de estado de
            // consumidor é a entrada do consumidor no registro —
            // desserializada como `ConsumerModuleEntry` (com
            // `budget_revision`, geração e VRAM estimada preservadas,
            // ver o struct). Antes, este braço não existia e o
            // `_ => unreachable!()` abaixo interrompia o processo se a
            // rota chegasse até aqui.
            "/api/v1/resources/consumers/visual_capture/state"
            | "/api/v1/resources/consumers/floating_overlay/state" => {
                serde_json::to_value(resp.json::<ConsumerModuleEntry>().await.map_err(contract_err)?)
            }
            _ => unreachable!(),
        };
        validated.map_err(|e| BackendDiagnosticIssue {
            code: "SERIALIZATION_ERROR".into(),
            severity: "error".into(),
            title: "Falha ao serializar contrato".into(),
            detail: e.to_string(),
            action_hint: "Reporte esta falha interna.".into(),
        })
    }
    pub async fn fetch_authenticated_get(&self, path: &str) -> Result<Value, BackendDiagnosticIssue> {
        let normalized_path = Self::validate_get_endpoint(path)?;
        let token = {
            let guard = self.inner.lock().unwrap();
            guard
                .active_session
                .as_ref()
                .map(|s| s.token.clone())
                .ok_or_else(|| BackendDiagnosticIssue {
                    code: "NOT_CONNECTED".into(),
                    severity: "warning".into(),
                    title: "Backend nao esta conectado".into(),
                    detail: "Inicie o backend local antes de consultar endpoints.".into(),
                    action_hint: "Clique em Iniciar Backend na barra superior.".into(),
                })?
        };

        let url = format!("http://{}:{}{}", BACKEND_HOST, self.port, normalized_path);
        let resp = self
            .http
            .get(&url)
            .header("X-Nexa-Token", &token)
            .send()
            .await
            .map_err(|e| BackendDiagnosticIssue {
                code: "HTTP_UNREACHABLE".into(),
                severity: "error".into(),
                title: "Falha de comunicacao HTTP local".into(),
                detail: format!("Erro ao acessar {}: {}", path, e),
                action_hint: "Verifique o status do backend Python na Central de Diagnostico.".into(),
            })?;

        if !resp.status().is_success() {
            return Err(BackendDiagnosticIssue {
                code: format!("HTTP_{}", resp.status().as_u16()),
                severity: "error".into(),
                title: "Endpoint retornou erro".into(),
                detail: format!("GET {} respondeu com status HTTP {}.", path, resp.status()),
                action_hint: "Inspecione os logs do backend para mais detalhes.".into(),
            });
        }

        let contract_err = |e: reqwest::Error| BackendDiagnosticIssue {
            code: "INVALID_CONTRACT".into(),
            severity: "error".into(),
            title: "Contrato HTTP invalido retornado pelo backend".into(),
            detail: format!("Payload incompativel em {}: {}", path, e),
            action_hint: "Verifique a compatibilidade de versao do backend.".into(),
        };

        let base_route = normalized_path.split('?').next().unwrap_or(normalized_path.as_str()); let validated = match base_route {
            "/api/v1/health" => serde_json::to_value(resp.json::<HealthResponse>().await.map_err(contract_err)?),
            "/api/v1/system/info" => serde_json::to_value(resp.json::<SystemInformation>().await.map_err(contract_err)?),
            "/api/v1/system/metrics" => serde_json::to_value(resp.json::<HardwareMetrics>().await.map_err(contract_err)?),
            "/api/v1/services" => serde_json::to_value(resp.json::<ServicesListResponse>().await.map_err(contract_err)?),
            "/api/v1/hardware/info" => serde_json::to_value(resp.json::<HardwareInfoResponse>().await.map_err(contract_err)?),
            "/api/v1/hardware/metrics" => serde_json::to_value(resp.json::<HardwareMetricsResponse>().await.map_err(contract_err)?),
            "/api/v1/hardware/capabilities" => serde_json::to_value(resp.json::<HardwareCapabilitiesResponse>().await.map_err(contract_err)?),
            "/api/v1/hardware/gpus" => serde_json::to_value(resp.json::<HardwareGPUsResponse>().await.map_err(contract_err)?),
            "/api/v1/hardware/diagnostics" => serde_json::to_value(resp.json::<HardwareDiagnosticsResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/status" => serde_json::to_value(resp.json::<ResourceStatusResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/budget" => serde_json::to_value(resp.json::<ResourceBudgetResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/decisions" => serde_json::to_value(resp.json::<ResourceDecisionsResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/profiles" => serde_json::to_value(resp.json::<ResourceProfilesResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/workloads" => serde_json::to_value(resp.json::<ResourceWorkloadsResponse>().await.map_err(contract_err)?),
            "/api/v1/resources/policies" => serde_json::to_value(resp.json::<ResourcePolicyConfig>().await.map_err(contract_err)?),
            "/api/v1/resources/diagnostics" => serde_json::to_value(resp.json::<ResourceDiagnosticsResponse>().await.map_err(contract_err)?),
            _ => {
                return Err(BackendDiagnosticIssue {
                    code: "ENDPOINT_NOT_ALLOWED".into(),
                    severity: "error".into(),
                    title: "Endpoint nao homologado".into(),
                    detail: format!("A rota '{}' nao possui contrato validado.", path),
                    action_hint: "Use apenas endpoints documentados da API v1.".into(),
                });
            }
        };

        validated.map_err(|e| BackendDiagnosticIssue {
            code: "SERIALIZATION_ERROR".into(),
            severity: "error".into(),
            title: "Falha ao serializar contrato".into(),
            detail: e.to_string(),
            action_hint: "Reporte esta falha interna.".into(),
        })
    }

    pub async fn refresh_hardware_inventory(&self) -> Result<HardwareInfoResponse, BackendDiagnosticIssue> {
        let token = {
            let guard = self.inner.lock().unwrap();
            guard
                .active_session
                .as_ref()
                .map(|s| s.token.clone())
                .ok_or_else(|| BackendDiagnosticIssue {
                    code: "NOT_CONNECTED".into(),
                    severity: "warning".into(),
                    title: "Backend nao esta conectado".into(),
                    detail: "Inicie o backend local antes de atualizar o inventario de hardware.".into(),
                    action_hint: "Clique em Iniciar Backend na barra superior.".into(),
                })?
        };

        let url = format!("http://{}:{}/api/v1/hardware/refresh", BACKEND_HOST, self.port);
        let resp = timeout(
            Duration::from_secs(10),
            self.http
                .post(&url)
                .header("X-Nexa-Token", &token)
                .send(),
        )
        .await
        .map_err(|_| BackendDiagnosticIssue {
            code: "HTTP_TIMEOUT".into(),
            severity: "error".into(),
            title: "Tempo esgotado na atualizacao de hardware".into(),
            detail: "POST /api/v1/hardware/refresh excedeu o limite de 10 segundos.".into(),
            action_hint: "Verifique a responsividade do backend Python na Central de Diagnostico.".into(),
        })?
        .map_err(|e| BackendDiagnosticIssue {
            code: "HTTP_UNREACHABLE".into(),
            severity: "error".into(),
            title: "Falha de comunicacao HTTP local".into(),
            detail: format!("Erro ao acionar /api/v1/hardware/refresh: {}", e),
            action_hint: "Verifique o status do backend Python na Central de Diagnostico.".into(),
        })?;

        if !resp.status().is_success() {
            return Err(BackendDiagnosticIssue {
                code: format!("HTTP_{}", resp.status().as_u16()),
                severity: "error".into(),
                title: "Atualizacao de hardware rejeitada".into(),
                detail: format!("POST /api/v1/hardware/refresh respondeu HTTP {}.", resp.status()),
                action_hint: "Inspecione os logs do backend para mais detalhes.".into(),
            });
        }

        resp.json::<HardwareInfoResponse>().await.map_err(|e| BackendDiagnosticIssue {
            code: "INVALID_CONTRACT".into(),
            severity: "error".into(),
            title: "Contrato HardwareInfoResponse invalido".into(),
            detail: format!("Payload incompativel em /api/v1/hardware/refresh: {}", e),
            action_hint: "Verifique a compatibilidade de versao do backend.".into(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener as TokioTcpListener;

    #[test]
    fn test_session_token_generation_and_log_sanitization() {
        let token = generate_session_token();
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));

        let raw = format!("DEBUG auth header X-Nexa-Token={token} connected");
        let sanitized = sanitize_log_line(&raw, Some(&token));
        assert!(!sanitized.contains(&token));
        assert!(sanitized.contains("[REDACTED]"));
    }

    #[test]
    fn test_backend_version_validation() {
        assert!(validate_backend_version("0.8.1").is_ok());
        let err = validate_backend_version("0.1.0").unwrap_err();
        assert_eq!(err.code, "VERSION_MISMATCH");
        assert!(err.is_permanent());
    }

    #[test]
    fn test_telemetry_and_heartbeat_contract_validation() {
        let valid_telemetry = serde_json::json!({
            "type": "telemetry",
            "timestamp": "2026-01-01T00:00:00Z",
            "sequence": 7,
            "instance_id": "inst-abc",
            "pid": 1234,
            "protocol_version": "0.8.1",
            "metrics": {
                "timestamp": "2026-01-01T00:00:00Z",
                "cache": {},
                "cpu": {},
                "ram": {},
                "process": {},
                "backend": {},
                "gpu": {}
            },
            "services": {}
        })
        .to_string();

        assert!(parse_and_validate_telemetry_packet(&valid_telemetry, "inst-abc", Some(1234)).is_ok());
        assert!(parse_and_validate_telemetry_packet(&valid_telemetry, "inst-wrong", Some(1234)).is_err());
        assert!(parse_and_validate_telemetry_packet(&valid_telemetry, "inst-abc", Some(9999)).is_err());

        let valid_pong = serde_json::json!({
            "type": "pong",
            "status": "ok",
            "id": "hb-1-1",
            "instance_id": "inst-abc",
            "protocol_version": "0.8.1",
            "pid": 1234,
            "timestamp": "2026-01-01T00:00:00Z"
        })
        .to_string();

        assert!(parse_and_validate_heartbeat(&valid_pong, "inst-abc").is_ok());
        assert!(parse_and_validate_heartbeat(&valid_pong, "inst-other").is_err());
    }

    #[tokio::test]
    async fn test_port_conflict_diagnosis() {
        let listener = TokioTcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server_task = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"name":"nexa-backend","version":"0.8.1","environment":"dev"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let bridge = BackendBridge::with_port_and_timing(port, BridgeTimingConfig::default());
        let err = bridge.start_managed(None).await.unwrap_err();
        assert_eq!(err.code, "PORT_OCCUPIED");
        assert!(err.detail.contains("nexa-backend"));

        let _ = server_task.await;
    }

    #[tokio::test]
    async fn test_ws_heartbeat_timeout_triggers_reconnect() {
        use tokio_tungstenite::accept_async;

        let listener = TokioTcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server_task = tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                let mut ws = accept_async(stream).await.unwrap();
                let _ = ws.next().await;
                sleep(Duration::from_millis(600)).await;
            }
        });

        let timing = BridgeTimingConfig {
            heartbeat_interval: Duration::from_millis(80),
            heartbeat_timeout: Duration::from_millis(180),
            connect_timeout: Duration::from_secs(2),
            telemetry_stale_after: Duration::from_secs(2),
            stable_connection_window: Duration::from_secs(10),
            max_reconnect_attempts: 1,
        };

        let bridge = BackendBridge::with_port_and_timing(port, timing);
        let cancel = Arc::new(CancellationToken::new());
        {
            let mut guard = bridge.inner.lock().unwrap();
            let mut sess = SessionContext::new(1, "tok-test".into());
            sess.instance_id = Some("inst-1".into());
            guard.active_session = Some(sess);
        }

        bridge
            .run_ws_supervisor(
                None,
                1,
                "tok-test".into(),
                "inst-1".into(),
                None,
                cancel.clone(),
                None,
            )
            .await;

        let snap = bridge.snapshot();
        assert_eq!(snap.state, ConnectionState::Error);
        assert_eq!(
            snap.last_error.as_ref().map(|e| e.code.as_str()),
            Some("WS_RECONNECT_EXHAUSTED")
        );

        let _ = server_task.await;
    }

    #[test]
    fn test_ws_telemetry_packet_with_hardware_payload_and_invalid_rejection() {
        let base_hardware = serde_json::json!({
            "contract_version": "0.5.2",
            "timestamp": "2026-01-01T00:00:00Z",
            "sample_sequence": 12,
            "sample_age_seconds": 0.05,
            "is_stale": false,
            "cpu": {
                "usage_percent": 22.5,
                "per_core_percent": [20.0, 25.0],
                "current_freq_mhz": 3600.0,
                "max_freq_mhz": 4800.0,
                "temperature_celsius": 54.0,
                "temperature_state": "AVAILABLE"
            },
            "gpus": [{
                "adapter_id": "gpu-0",
                "name": "NVIDIA RTX 4070",
                "vendor": "NVIDIA",
                "adapter_type": "dedicated",
                "provider": "pynvml",
                "state": "AVAILABLE",
                "vram_total_mb": 12288.0,
                "vram_used_mb": 2048.0,
                "vram_usage_percent": 16.6,
                "gpu_utilization_percent": 14.0,
                "temperature_celsius": 45.0,
                "power_watts": 38.5,
                "throttling": false,
                "throttle_reasons": []
            }],
            "primary_gpu_id": "gpu-0",
            "ram": {
                "total_bytes": 34359738368_u64,
                "available_bytes": 20199768064_u64,
                "used_bytes": 14159970304_u64,
                "usage_percent": 41.2,
                "total_mb": 32768.0,
                "available_mb": 19264.0,
                "used_mb": 13504.0,
                "memory_pressure": "low",
                "nexa_processes": {
                    "python_backend_rss_mb": 98.4,
                    "rust_host_rss_mb": 28.1,
                    "webview_rss_mb": 112.0,
                    "nexa_aggregate_rss_mb": 238.5
                }
            },
            "storage": {
                "volumes": [{
                    "volume_id": "vol-c",
                    "mountpoint": "C:\\",
                    "device": "C:",
                    "total_bytes": 1000204886016_u64,
                    "used_bytes": 420000000000_u64,
                    "free_bytes": 580204886016_u64,
                    "usage_percent": 42.0,
                    "is_project_volume": true
                }],
                "read_bytes_per_sec": 1024.0,
                "write_bytes_per_sec": 2048.0,
                "io_state": "AVAILABLE"
            },
            "thermal": {
                "sampled_at": "2026-01-01T00:00:00Z",
                "sampling_interval_seconds": 1.0,
                "is_stale": false,
                "sensors": [{
                    "sensor_id": "cpu-pkg",
                    "label": "CPU Package",
                    "component": "cpu",
                    "state": "AVAILABLE",
                    "temperature_celsius": 54.0,
                    "provider": "psutil"
                }],
                "throttling_detected": false
            },
            "power": {
                "state": "AVAILABLE",
                "on_ac_power": true,
                "battery_present": false,
                "power_plan": "High performance",
                "provider": "windows_power"
            },
            "profile": {
                "tier": "High",
                "ram_total_gb": 32.0,
                "dedicated_vram_gb": 12.0,
                "primary_gpu_name": "NVIDIA RTX 4070",
                "bottlenecks": [],
                "guidance": "Configuracao adequada.",
                "advisory_only": true
            }
        });

        let valid_with_hw = serde_json::json!({
            "type": "telemetry",
            "timestamp": "2026-01-01T00:00:00Z",
            "sequence": 12,
            "instance_id": "inst-hw-1",
            "pid": 4321,
            "protocol_version": "0.8.1",
            "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
            "services": {},
            "hardware": base_hardware
        }).to_string();

        let parsed = parse_and_validate_telemetry_packet(&valid_with_hw, "inst-hw-1", Some(4321))
            .expect("Pacote com hardware valido deve ser aceito");
        let hw_val = parsed.hardware.expect("Campo hardware deve ser preservado");
        assert_eq!(hw_val.primary_gpu_id.as_deref(), Some("gpu-0"));
        assert_eq!(hw_val.sample_sequence, 12);

        let mut bad_cpu = base_hardware.clone();
        bad_cpu["cpu"]["usage_percent"] = serde_json::json!("alto");
        let mut bad_gpu = base_hardware.clone();
        bad_gpu["gpus"] = serde_json::json!("invalido");
        let mut bad_ram = base_hardware.clone();
        bad_ram["ram"]["total_mb"] = serde_json::json!("32GB");
        let mut bad_storage = base_hardware.clone();
        bad_storage["storage"]["volumes"] = serde_json::json!(999);
        let mut bad_thermal = base_hardware.clone();
        bad_thermal["thermal"]["is_stale"] = serde_json::json!("nao");
        let mut bad_power = base_hardware.clone();
        bad_power["power"]["on_ac_power"] = serde_json::json!(123);
        let mut bad_seq_type = base_hardware.clone();
        bad_seq_type["sample_sequence"] = serde_json::json!("12");
        let mut bad_seq_zero = base_hardware.clone();
        bad_seq_zero["sample_sequence"] = serde_json::json!(0);
        let mut bad_ver = base_hardware.clone();
        bad_ver["contract_version"] = serde_json::json!("");

        for invalid_hw in [
            serde_json::json!("invalid-string"),
            serde_json::json!({ "contract_version": "0.5.2" }),
            bad_cpu, bad_gpu, bad_ram, bad_storage, bad_thermal, bad_power, bad_seq_type, bad_seq_zero, bad_ver,
        ] {
            let pkt = serde_json::json!({
                "type": "telemetry",
                "timestamp": "2026-01-01T00:00:00Z",
                "sequence": 13,
                "instance_id": "inst-hw-1",
                "pid": 4321,
                "protocol_version": "0.8.1",
                "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
                "services": {},
                "hardware": invalid_hw
            }).to_string();
            assert!(parse_and_validate_telemetry_packet(&pkt, "inst-hw-1", Some(4321)).is_err());
        }
    }
    #[tokio::test]
    async fn test_authenticated_hardware_refresh_ipc_operation() {
        let listener = TokioTcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let bridge_disconnected = BackendBridge::with_port_and_timing(port, BridgeTimingConfig::default());
        let err_unauth = bridge_disconnected.refresh_hardware_inventory().await.unwrap_err();
        assert_eq!(err_unauth.code, "NOT_CONNECTED");

        let server_task = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
                let is_post_refresh = req_str.starts_with("POST /api/v1/hardware/refresh ");
                let has_token = req_str.to_ascii_lowercase().contains("x-nexa-token: tok-refresh-123");

                let (status_line, body) = if is_post_refresh && has_token {
                    (
                        "HTTP/1.1 200 OK",
                        serde_json::json!({
                            "contract_version": "hardware.v1",
                            "discovered_at": "2026-01-01T00:00:00Z",
                            "discovery_duration_ms": 14.2,
                            "cpu": { "physical_cores": 8, "logical_threads": 16 },
                            "gpus": [],
                            "primary_gpu_id": null,
                            "ram_total_bytes": 17179869184_u64,
                            "ram_total_mb": 16384.0,
                            "storage_volumes": [],
                            "cuda": { "available": false },
                            "profile": {
                                "tier": "cpu_only",
                                "ram_total_gb": 16.0,
                                "dedicated_vram_gb": null,
                                "primary_gpu_name": null,
                                "bottlenecks": [],
                                "guidance": "Execucao local em CPU.",
                                "advisory_only": true
                            }
                        })
                        .to_string(),
                    )
                } else {
                    ("HTTP/1.1 401 Unauthorized", r#"{"detail":"Unauthorized"}"#.to_string())
                };

                let resp = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let bridge = BackendBridge::with_port_and_timing(port, BridgeTimingConfig::default());
        {
            let mut guard = bridge.inner.lock().unwrap();
            guard.active_session = Some(SessionContext::new(1, "tok-refresh-123".into()));
        }

        let refreshed = bridge
            .refresh_hardware_inventory()
            .await
            .expect("Refresh autenticado deve retornar HardwareInfoResponse valido");
        assert_eq!(refreshed.contract_version, "hardware.v1");
        assert_eq!(refreshed.profile.tier, "cpu_only");
        assert_eq!(refreshed.ram_total_mb, 16384.0);

        let _ = server_task.await;
    }

    #[test]
    fn test_resources_get_allowlist_includes_diagnostics() {
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/diagnostics").is_ok());
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/status").is_ok());
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/decisions?limit=100").is_ok());
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/decisions?limit=501").is_err());
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/unknown").is_err());
        assert!(BackendBridge::validate_get_endpoint("/api/v1/resources/status?limit=10").is_err());
    }

    #[test]
    fn test_resources_post_body_validation() {
        let valid_select = serde_json::json!({"mode": "Manual", "profile": "Low"});
        assert!(BackendBridge::validate_post_body(
            "/api/v1/resources/profile/select",
            &Some(valid_select)
        )
        .is_ok());

        let manual_no_profile = serde_json::json!({"mode": "Manual"});
        assert!(BackendBridge::validate_post_body(
            "/api/v1/resources/profile/select",
            &Some(manual_no_profile)
        )
        .is_err());

        let bad_mode = serde_json::json!({"mode": "Forcibly", "profile": "Low"});
        assert!(BackendBridge::validate_post_body(
            "/api/v1/resources/profile/select",
            &Some(bad_mode)
        )
        .is_err());

        let bad_profile = serde_json::json!({"mode": "Manual", "profile": "Turbo"});
        assert!(BackendBridge::validate_post_body(
            "/api/v1/resources/profile/select",
            &Some(bad_profile)
        )
        .is_err());

        let valid_policies = serde_json::json!({"windows_ram_reserve_mb": 2048});
        assert!(BackendBridge::validate_post_body("/api/v1/resources/policies", &Some(valid_policies))
            .is_ok());

        let out_of_range = serde_json::json!({"windows_ram_reserve_mb": 100});
        assert!(BackendBridge::validate_post_body("/api/v1/resources/policies", &Some(out_of_range))
            .is_err());

        let with_body = serde_json::json!({"unexpected": true});
        assert!(BackendBridge::validate_post_body("/api/v1/resources/pause", &Some(with_body)).is_err());
        assert!(BackendBridge::validate_post_body("/api/v1/resources/resume", &None).is_ok());
        assert!(BackendBridge::validate_post_body("/api/v1/resources/pause", &Some(serde_json::Value::Null))
            .is_ok());
    }

    #[test]
    fn test_consumer_state_negotiation_endpoints() {
        // Fase 09.2 (§7/§16): as rotas de negociação de estado de
        // consumidor estão na allowlist POST — antes, o POST da captura
        // era rejeitado com ENDPOINT_NOT_ALLOWED.
        assert!(BackendBridge::validate_post_endpoint(
            "/api/v1/resources/consumers/visual_capture/state"
        )
        .is_ok());
        assert!(BackendBridge::validate_post_endpoint(
            "/api/v1/resources/consumers/floating_overlay/state"
        )
        .is_ok());
        // Rota genérica de consumidor NÃO é homologada: sem POST
        // genérico para qualquer endereço (§7.1).
        assert!(BackendBridge::validate_post_endpoint(
            "/api/v1/resources/consumers/other_consumer/state"
        )
        .is_err());
        assert!(BackendBridge::validate_post_endpoint(
            "/api/v1/resources/consumers/visual_capture/state?x=1"
        )
        .is_err());
    }

    #[test]
    fn test_consumer_state_post_body_validation() {
        // Fase 09.2 (§7/§16): contrato POST validado pelo Rust — estado
        // do ciclo de vida, valores não negativos, corpo obrigatório.
        for route in [
            "/api/v1/resources/consumers/visual_capture/state",
            "/api/v1/resources/consumers/floating_overlay/state",
        ] {
            let valid = serde_json::json!({
                "state": "INITIALIZING",
                "ram_mb": 50.0,
                "vram_mb": 0.0,
                "session_id": null,
                "vram_estimated": false,
                "session_generation": null,
            });
            assert!(BackendBridge::validate_post_body(route, &Some(valid)).is_ok(), "{route} válido");
            assert!(BackendBridge::validate_post_body(route, &None).is_err(), "{route} sem corpo");
            let bad_state = serde_json::json!({"state": "RUNNING", "ram_mb": 50.0});
            assert!(
                BackendBridge::validate_post_body(route, &Some(bad_state)).is_err(),
                "{route} com estado inválido"
            );
            let negative = serde_json::json!({"state": "ACTIVE", "ram_mb": -1.0});
            assert!(
                BackendBridge::validate_post_body(route, &Some(negative)).is_err(),
                "{route} com RAM negativa"
            );
        }
    }

    #[test]
    fn test_consumer_entry_preserves_grant_identity() {
        // Fase 09.2 (§7/§8): a entrada do consumidor desserializada do
        // Python preserva `budget_revision`, `session_generation` e
        // `vram_estimated` — antes, o struct Rust os descartava e o
        // frontend nunca os recebia (revisão 0 = sem concessão cunhada).
        let entry: ConsumerModuleEntry = serde_json::from_value(serde_json::json!({
            "module_id": "visual_capture",
            "display_name": "Captura visual",
            "planned_phase": "08",
            "implemented": true,
            "operational": true,
            "priority": "P2",
            "state": "ACTIVE",
            "requested_ram_mb": 120.0,
            "granted_ram_mb": 100.0,
            "requested_vram_mb": 50.0,
            "granted_vram_mb": 40.0,
            "vram_estimated": true,
            "session_generation": 3,
            "budget_revision": 7,
            "supports_load_reduction": true,
            "supports_cancellation": true
        }))
        .expect("entrada do consumidor válida");
        assert_eq!(entry.budget_revision, 7);
        assert_eq!(entry.session_generation, Some(3));
        assert!(entry.vram_estimated);
        // Compatibilidade: respostas antigas sem os campos usam os
        // padrões (revisão 0, sem geração, VRAM não estimada).
        let legacy: ConsumerModuleEntry = serde_json::from_value(serde_json::json!({
            "module_id": "overlay",
            "display_name": "Overlay",
            "planned_phase": "09",
            "implemented": false,
            "operational": false,
            "priority": "P2",
            "state": "PLANNED_NOT_IMPLEMENTED",
            "requested_ram_mb": 0.0,
            "granted_ram_mb": 0.0,
            "requested_vram_mb": 0.0,
            "granted_vram_mb": 0.0
        }))
        .expect("entrada legada válida");
        assert_eq!(legacy.budget_revision, 0);
        assert_eq!(legacy.session_generation, None);
        assert!(!legacy.vram_estimated);
    }

    #[test]
    fn test_telemetry_resources_contract_validation() {
        let summary = serde_json::json!({
            "contract_version": "0.8.1",
            "operational_state": "NORMAL",
            "selection_mode": "Automatic",
            "hardware_tier": "Balanced",
            "requested_profile": "Balanced",
            "effective_profile": "Balanced",
            "target_fps": 30,
            "processing_resolution": "720p",
            "allowed_workers": 2,
            "optional_workloads_paused": false,
            "cpu_moving_average_percent": 10.0,
            "cpu_pressure": "Normal",
            "ram_available_mb": 8000.0,
            "nexa_ram_budget_mb": 4000.0,
            "ram_pressure": "low",
            "vram_available": true,
            "vram_free_mb": 6000.0,
            "nexa_vram_budget_mb": 4000.0,
            "vram_pressure": "Normal",
            "thermal_state": "Normal",
            "highest_temp_celsius": 55.0,
            "power_mode": "ac_full",
            "session_id": "inst-res-1",
            "evaluation_sequence": 3,
            "is_stale": false,
            "restriction_reasons": [],
            "recent_decisions": [],
            "budget": null,
            "scheduler": null
        });
        let valid = serde_json::json!({
            "type": "telemetry",
            "timestamp": "2026-01-01T00:00:00Z",
            "sequence": 9,
            "instance_id": "inst-res-1",
            "pid": 777,
            "protocol_version": "0.8.1",
            "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
            "services": {},
            "resources": summary
        })
        .to_string();
        let parsed = parse_and_validate_telemetry_packet(&valid, "inst-res-1", Some(777))
            .expect("Resumo de recursos tipado valido deve ser aceito");
        let res = parsed.resources.expect("Campo resources deve ser preservado");
        assert_eq!(res.evaluation_sequence, 3);
        assert_eq!(res.effective_profile, "Balanced");

        let mut bad_type = summary.clone();
        bad_type["target_fps"] = serde_json::json!("trinta");
        let pkt_bad_type = serde_json::json!({
            "type": "telemetry", "timestamp": "2026-01-01T00:00:00Z", "sequence": 10,
            "instance_id": "inst-res-1", "pid": 777, "protocol_version": "0.8.1",
            "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
            "services": {}, "resources": bad_type
        })
        .to_string();
        assert!(parse_and_validate_telemetry_packet(&pkt_bad_type, "inst-res-1", Some(777)).is_err());

        let mut bad_version = summary.clone();
        bad_version["contract_version"] = serde_json::json!("0.6.1");
        let pkt_bad_version = serde_json::json!({
            "type": "telemetry", "timestamp": "2026-01-01T00:00:00Z", "sequence": 11,
            "instance_id": "inst-res-1", "pid": 777, "protocol_version": "0.8.1",
            "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
            "services": {}, "resources": bad_version
        })
        .to_string();
        assert!(parse_and_validate_telemetry_packet(&pkt_bad_version, "inst-res-1", Some(777)).is_err());

        let mut bad_seq = summary.clone();
        bad_seq["evaluation_sequence"] = serde_json::json!(0);
        let pkt_bad_seq = serde_json::json!({
            "type": "telemetry", "timestamp": "2026-01-01T00:00:00Z", "sequence": 12,
            "instance_id": "inst-res-1", "pid": 777, "protocol_version": "0.8.1",
            "metrics": { "timestamp": "2026-01-01T00:00:00Z", "cache": {}, "cpu": {}, "ram": {}, "process": {}, "backend": {}, "gpu": {} },
            "services": {}, "resources": bad_seq
        })
        .to_string();
        assert!(parse_and_validate_telemetry_packet(&pkt_bad_seq, "inst-res-1", Some(777)).is_err());
    }
}
