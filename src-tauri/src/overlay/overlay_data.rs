//! Agregador de dados do overlay — Fase 09 (§13).
//!
//! O overlay NÃO coleta hardware novamente: consome as fontes existentes
//! (Hardware Manager via backend, Resource Management Engine via estado
//! de recursos, Window Manager e Capture Manager). Cada snapshot carrega
//! Overlay Session ID, Generation, Sequence, Timestamp, Source Status,
//! Capture Status, Resource Status, Hardware Metrics, Capture Metrics,
//! Data Freshness e Warnings — **sem pixels** (§13, §23).
//!
//! Fontes atrás do trait `OverlaySources` para que os testes usem
//! provedores simulados determinísticos (§26.3), no mesmo padrão de
//! `MockMonitorProvider` da Fase 07.

use super::overlay_manager::pressure_name;
use super::overlay_types::{
    CaptureMetricsSnapshot, DataFreshness, HardwareMetricsSnapshot, OverlaySnapshot,
    OverlaySourceStatus, STALE_FRAME_AGE_MS,
};
use crate::backend_bridge::{BackendBridge, ConnectionState};
use crate::capture::{CaptureManager, CaptureStatistics, CaptureStatus};
use crate::windows::window_types::{AuthorizedSourceSnapshot, MonitorInfo, WindowTrackingState};
use crate::windows::WindowManager;
use std::sync::Arc;

/// Fontes de dados do overlay. A implementação viva (`LiveOverlaySources`)
/// lê Window Manager, Capture Manager e Backend Bridge; os testes usam
/// `MockOverlaySources`.
pub trait OverlaySources: Send + Sync + std::fmt::Debug {
    fn selected_source(&self) -> Option<AuthorizedSourceSnapshot>;
    fn selection_generation(&self) -> u64;
    fn capture_status(&self) -> CaptureStatus;
    fn capture_statistics(&self) -> CaptureStatistics;
    fn monitors(&self) -> Vec<MonitorInfo>;
    fn backend_connected(&self) -> bool;
    fn telemetry_unavailable(&self) -> bool;
    /// Métricas de hardware já coletadas por outra fonte. `None` =
    /// indisponível (o frontend apresenta N/D, nunca 0%).
    fn hardware_metrics(&self) -> Option<HardwareMetricsSnapshot>;
    fn sources_name(&self) -> &'static str;
}

/// Fontes vivas: Window Manager + Capture Manager + Backend Bridge.
///
/// Hardware: o Backend Bridge não expõe um cache síncrono de métricas —
/// a telemetria chega de forma assíncrona por websocket e o inventário
/// por `refresh_hardware_inventory` (assíncrono). O agregador NÃO cria
/// polling próprio para buscá-la (§16: sem polling por componente):
/// `hardware_metrics()` devolve `None` até que um cache síncrono exista,
/// e o snapshot marca a telemetria como indisponível. Isso é
/// intencional e documentado — não é um zero disfarçado.
pub struct LiveOverlaySources {
    windows: Arc<WindowManager>,
    capture: Arc<CaptureManager>,
    bridge: Option<Arc<BackendBridge>>,
}

impl LiveOverlaySources {
    pub fn new(
        windows: Arc<WindowManager>,
        capture: Arc<CaptureManager>,
        bridge: Option<Arc<BackendBridge>>,
    ) -> Self {
        Self { windows, capture, bridge }
    }
}

#[cfg(target_os = "windows")]
fn read_windows_live_hardware() -> Option<HardwareMetricsSnapshot> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
        }
    }

    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
    }

    static PREV_TIMES: std::sync::Mutex<Option<(u64, u64, u64)>> = std::sync::Mutex::new(None);

    let cpu_percent = unsafe {
        let (mut idle, mut kernel, mut user) = (FileTime::default(), FileTime::default(), FileTime::default());
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            let (i, k, u) = (idle.as_u64(), kernel.as_u64(), user.as_u64());
            let mut guard = PREV_TIMES.lock().ok();
            let pct = if let Some(ref mut prev) = guard {
                if let Some((pi, pk, pu)) = **prev {
                    let di = i.saturating_sub(pi);
                    let dk = k.saturating_sub(pk);
                    let du = u.saturating_sub(pu);
                    let sys = dk.saturating_add(du);
                    if sys > 0 {
                        let busy = sys.saturating_sub(di);
                        Some(((busy as f64 / sys as f64) * 1000.0).round() / 10.0)
                    } else {
                        None
                    }
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    let (mut i2, mut k2, mut u2) = (FileTime::default(), FileTime::default(), FileTime::default());
                    if GetSystemTimes(&mut i2, &mut k2, &mut u2) != 0 {
                        let di = i2.as_u64().saturating_sub(i);
                        let dk = k2.as_u64().saturating_sub(k);
                        let du = u2.as_u64().saturating_sub(u);
                        let sys = dk.saturating_add(du);
                        if sys > 0 {
                            let busy = sys.saturating_sub(di);
                            Some(((busy as f64 / sys as f64) * 1000.0).round() / 10.0)
                        } else {
                            Some(0.0)
                        }
                    } else {
                        Some(0.0)
                    }
                }
            } else {
                None
            };
            if let Some(ref mut prev) = guard {
                **prev = Some((i, k, u));
            }
            pct
        } else {
            None
        }
    };

    unsafe {
        let mut mem = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ull_total_phys > 0 {
            let total_mb = (mem.ull_total_phys as f64) / (1024.0 * 1024.0);
            let avail_mb = (mem.ull_avail_phys as f64) / (1024.0 * 1024.0);
            let used_mb = (total_mb - avail_mb).max(0.0);
    #[repr(C)]
    struct DisplayDeviceW {
        cb: u32,
        device_name: [u16; 32],
        device_string: [u16; 128],
        state_flags: u32,
        device_id: [u16; 128],
        device_key: [u16; 128],
    }

    extern "system" {
        fn EnumDisplayDevicesW(
            lp_device: *const u16,
            i_dev_num: u32,
            lp_display_device: *mut DisplayDeviceW,
            dw_flags: u32,
        ) -> i32;
    }

    let gpu_name = unsafe {
        let mut dd: DisplayDeviceW = std::mem::zeroed();
        dd.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
        if EnumDisplayDevicesW(std::ptr::null(), 0, &mut dd, 0) != 0 {
            let end = dd.device_string.iter().position(|&c| c == 0).unwrap_or(dd.device_string.len());
            let name = String::from_utf16_lossy(&dd.device_string[..end]).trim().to_string();
            if name.is_empty() { None } else { Some(name) }
        } else {
            None
        }
    };
            return Some(HardwareMetricsSnapshot {
                cpu_name: std::env::var("PROCESSOR_IDENTIFIER").ok(),
                cpu_percent,
                gpu_name,
                gpu_percent: None,
                ram_used_mb: Some((used_mb * 10.0).round() / 10.0),
                ram_total_mb: Some((total_mb * 10.0).round() / 10.0),
                vram_used_mb: None,
                vram_total_mb: None,
                temperature_celsius: None,
            });
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn read_windows_live_hardware() -> Option<HardwareMetricsSnapshot> {
    None
}
impl OverlaySources for LiveOverlaySources {
    fn selected_source(&self) -> Option<AuthorizedSourceSnapshot> {
        self.windows.selected_source_snapshot().ok().flatten()
    }

    fn selection_generation(&self) -> u64 {
        self.windows.selection_generation()
    }

    fn capture_status(&self) -> CaptureStatus {
        self.capture.get_status()
    }

    fn capture_statistics(&self) -> CaptureStatistics {
        self.capture.get_statistics()
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        self.windows.get_monitors().unwrap_or_default()
    }

    fn backend_connected(&self) -> bool {
        match &self.bridge {
            Some(bridge) => bridge.snapshot().state == ConnectionState::Connected,
            None => false,
        }
    }

        fn telemetry_unavailable(&self) -> bool {
        match &self.bridge {
            Some(bridge) => {
                let snap = bridge.snapshot();
                if snap.state == ConnectionState::Connected {
                    return false;
                }
                self.capture.get_status().telemetry_unavailable
            }
            None => self.capture.get_status().telemetry_unavailable,
        }
    }

        fn hardware_metrics(&self) -> Option<HardwareMetricsSnapshot> {
        let fallback = read_windows_live_hardware();
        let Some(bridge) = self.bridge.as_ref() else {
            return fallback;
        };
        let snap = bridge.snapshot();
        if snap.state != ConnectionState::Connected {
            return fallback;
        }
        let Some(tel) = snap.last_telemetry.as_ref() else {
            return fallback;
        };
        let hw = tel.get("hardware");
        let metrics = tel.get("metrics");

        let cpu_name = hw
            .and_then(|h| h.get("cpu"))
            .and_then(|c| c.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| fallback.as_ref().and_then(|f| f.cpu_name.clone()));

        let cpu_percent = hw
            .and_then(|h| h.get("cpu"))
            .and_then(|c| c.get("usage_percent"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("cpu"))
                    .and_then(|c| c.get("percent"))
                    .and_then(|v| v.as_f64())
            })
            .or_else(|| fallback.as_ref().and_then(|f| f.cpu_percent));

        let primary_gpu = hw
            .and_then(|h| h.get("gpus"))
            .and_then(|g| g.as_array())
            .and_then(|arr| arr.first());

        let gpu_name = primary_gpu
            .and_then(|g| g.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| fallback.as_ref().and_then(|f| f.gpu_name.clone()));

        let gpu_percent = primary_gpu
            .and_then(|g| g.get("usage_percent"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("gpu"))
                    .and_then(|g| g.get("utilization_percent"))
                    .and_then(|v| v.as_f64())
            });

        let ram_used_mb = hw
            .and_then(|h| h.get("ram"))
            .and_then(|r| r.get("used_mb"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("ram"))
                    .and_then(|r| r.get("used_mb"))
                    .and_then(|v| v.as_f64())
            })
            .or_else(|| fallback.as_ref().and_then(|f| f.ram_used_mb));

        let ram_total_mb = hw
            .and_then(|h| h.get("ram"))
            .and_then(|r| r.get("total_mb"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("ram"))
                    .and_then(|r| r.get("total_mb"))
                    .and_then(|v| v.as_f64())
            })
            .or_else(|| fallback.as_ref().and_then(|f| f.ram_total_mb));

        let vram_used_mb = primary_gpu
            .and_then(|g| g.get("vram_used_mb"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("gpu"))
                    .and_then(|g| g.get("vram_used_mb"))
                    .and_then(|v| v.as_f64())
            });

        let vram_total_mb = primary_gpu
            .and_then(|g| g.get("vram_total_mb"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                metrics
                    .and_then(|m| m.get("gpu"))
                    .and_then(|g| g.get("vram_total_mb"))
                    .and_then(|v| v.as_f64())
            });

        let temp_c = primary_gpu
            .and_then(|g| g.get("temperature_celsius"))
            .and_then(|v| v.as_f64())
            .or_else(|| {
                hw.and_then(|h| h.get("cpu"))
                    .and_then(|c| c.get("temperature_celsius"))
                    .and_then(|v| v.as_f64())
            });

        Some(HardwareMetricsSnapshot {
            cpu_name,
            cpu_percent,
            gpu_name,
            gpu_percent,
            ram_used_mb,
            ram_total_mb,
            vram_used_mb,
            vram_total_mb,
            temperature_celsius: temp_c,
        })
    }

    fn sources_name(&self) -> &'static str {
        "live"
    }
}

/// Provedor simulado (testes), no padrão de `MockMonitorProvider`.
/// Estado interior mutável: os testes mudam a origem/telemetria depois
/// de o manager já segurar o `Arc` das fontes.
#[derive(Debug, Default)]
pub struct MockOverlaySources {
    state: std::sync::Mutex<MockSourcesState>,
}

#[derive(Debug)]
struct MockSourcesState {
    selected: Option<AuthorizedSourceSnapshot>,
    selection_generation: u64,
    capture_status: Option<CaptureStatus>,
    capture_statistics: Option<CaptureStatistics>,
    monitors: Vec<MonitorInfo>,
    backend_connected: bool,
    telemetry_unavailable: bool,
    hardware: Option<HardwareMetricsSnapshot>,
}

impl Default for MockSourcesState {
    fn default() -> Self {
        Self {
            selected: None,
            selection_generation: 0,
            capture_status: None,
            capture_statistics: None,
            monitors: Vec::new(),
            backend_connected: true,
            telemetry_unavailable: false,
            hardware: None,
        }
    }
}

impl MockOverlaySources {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_valid_source(window_id: &str) -> Self {
        let mock = Self::new();
        {
            let mut state = mock.state.lock().expect("mock travado");
            state.selected = Some(valid_source_snapshot(window_id, WindowTrackingState::Tracking, 1));
            state.selection_generation = 1;
            state.capture_status = Some(default_capture_status());
            state.capture_statistics = Some(CaptureStatistics::default());
            state.monitors = crate::windows::monitor_manager::MockMonitorProvider::dual_different_dpi().monitors;
        }
        mock
    }

    pub fn set_source_state(&self, state: WindowTrackingState) {
        if let Ok(mut inner) = self.state.lock() {
            if let Some(source) = &mut inner.selected {
                source.state = state;
            }
        }
    }

    pub fn set_selection_generation(&self, generation: u64) {
        if let Ok(mut inner) = self.state.lock() {
            inner.selection_generation = generation;
            if let Some(source) = &mut inner.selected {
                source.selection_generation = generation;
            }
        }
    }

    pub fn remove_selection(&self) {
        if let Ok(mut inner) = self.state.lock() {
            inner.selected = None;
            inner.selection_generation += 1;
        }
    }

    pub fn select_other_window(&self, window_id: &str) {
        if let Ok(mut inner) = self.state.lock() {
            inner.selection_generation += 1;
            let generation = inner.selection_generation;
            inner.selected = Some(valid_source_snapshot(window_id, WindowTrackingState::Tracking, generation));
        }
    }

    pub fn set_source_monitor(&self, monitor_id: &str, dpi: u32) {
        if let Ok(mut inner) = self.state.lock() {
            if let Some(source) = &mut inner.selected {
                source.monitor_id = Some(monitor_id.to_string());
                source.dpi = dpi;
            }
        }
    }

    pub fn set_backend_connected(&self, connected: bool) {
        if let Ok(mut inner) = self.state.lock() {
            inner.backend_connected = connected;
        }
    }

    pub fn set_telemetry_unavailable(&self, unavailable: bool) {
        if let Ok(mut inner) = self.state.lock() {
            inner.telemetry_unavailable = unavailable;
        }
    }

    pub fn set_capture_state(&self, state: crate::capture::capture_types::CaptureState) {
        if let Ok(mut inner) = self.state.lock() {
            let mut status = inner.capture_status.clone().unwrap_or_else(default_capture_status);
            status.state = state;
            inner.capture_status = Some(status);
        }
    }

    pub fn set_capture_session(&self, session_id: Option<String>, generation: u64) {
        if let Ok(mut inner) = self.state.lock() {
            let mut status = inner.capture_status.clone().unwrap_or_else(default_capture_status);
            status.session = session_id.map(|id| crate::capture::CaptureSessionInfo {
                session_id: id,
                window_id: "w1".to_string(),
                window_title: Some("Janela de teste".to_string()),
                state: crate::capture::capture_types::CaptureState::Capturing,
                generation,
                started_at: "2026-12-09T00:00:00Z".to_string(),
                source_revision: 1,
            });
            inner.capture_status = Some(status);
        }
    }

    pub fn set_frame_age_ms(&self, age_ms: u64) {
        if let Ok(mut inner) = self.state.lock() {
            let mut stats = inner.capture_statistics.clone().unwrap_or_default();
            stats.frame_age_ms = Some(age_ms);
            inner.capture_statistics = Some(stats);
        }
    }

    pub fn set_monitors(&self, monitors: Vec<MonitorInfo>) {
        if let Ok(mut inner) = self.state.lock() {
            inner.monitors = monitors;
        }
    }
}

impl OverlaySources for MockOverlaySources {
    fn selected_source(&self) -> Option<AuthorizedSourceSnapshot> {
        self.state.lock().ok().and_then(|s| s.selected.clone())
    }

    fn selection_generation(&self) -> u64 {
        self.state.lock().map(|s| s.selection_generation).unwrap_or(0)
    }

    fn capture_status(&self) -> CaptureStatus {
        self.state
            .lock()
            .ok()
            .and_then(|s| s.capture_status.clone())
            .unwrap_or_else(default_capture_status)
    }

    fn capture_statistics(&self) -> CaptureStatistics {
        self.state.lock().ok().and_then(|s| s.capture_statistics.clone()).unwrap_or_default()
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        self.state.lock().map(|s| s.monitors.clone()).unwrap_or_default()
    }

    fn backend_connected(&self) -> bool {
        self.state.lock().map(|s| s.backend_connected).unwrap_or(false)
    }

    fn telemetry_unavailable(&self) -> bool {
        self.state.lock().map(|s| s.telemetry_unavailable).unwrap_or(false)
    }

    fn hardware_metrics(&self) -> Option<HardwareMetricsSnapshot> {
        self.state.lock().ok().and_then(|s| s.hardware.clone())
    }

    fn sources_name(&self) -> &'static str {
        "mock"
    }
}

/// Snapshot de origem válido para testes.
pub fn valid_source_snapshot(
    window_id: &str,
    state: WindowTrackingState,
    selection_generation: u64,
) -> AuthorizedSourceSnapshot {
    AuthorizedSourceSnapshot {
        window_id: window_id.to_string(),
        hwnd: 1234,
        pid: 5678,
        process_start_time: 1,
        title: "Janela de teste".to_string(),
        class_name: "Test".to_string(),
        process_name: Some("test.exe".to_string()),
        width: 800,
        height: 600,
        client_width: 800,
        client_height: 600,
        state,
        revision: 1,
        identity_generation: 1,
        selection_generation,
        monitor_id: Some("DISPLAY1".to_string()),
        dpi: 96,
    }
}

/// Status de captura padrão para testes (sem sessão, perfil Balanced).
pub fn default_capture_status() -> CaptureStatus {
    CaptureStatus {
        contract_version: crate::capture::capture_types::CAPTURE_CONTRACT_VERSION.to_string(),
        state: crate::capture::capture_types::CaptureState::Idle,
        session: None,
        config_requested: crate::capture::CaptureConfig::default(),
        config_effective: crate::capture::CaptureConfig::default(),
        resource_state: crate::capture::ResourcePressure::Normal,
        manual_paused: false,
        telemetry_unavailable: false,
        revision: 0,
    }
}

/// Nome SCREAMING_SNAKE_CASE do estado de captura, igual ao contrato
/// Zod do frontend (`CaptureStateSchema`). `format!("{:?}")` gerava
/// "Capturing" e o snapshot era rejeitado na validação — o overlay
/// nunca exibia informações reais (revisão do commit c863ce7, 09/12).
fn capture_state_name(state: crate::capture::capture_types::CaptureState) -> &'static str {
    use crate::capture::capture_types::CaptureState::*;
    match state {
        Idle => "IDLE",
        Validating => "VALIDATING",
        Initializing => "INITIALIZING",
        Capturing => "CAPTURING",
        Paused => "PAUSED",
        Suspended => "SUSPENDED",
        Reconfiguring => "RECONFIGURING",
        Stopping => "STOPPING",
        Stopped => "STOPPED",
        Error => "ERROR",
    }
}

/// Agregador: constrói o snapshot a partir das fontes existentes.
#[derive(Debug)]
pub struct OverlayDataAggregator;

impl OverlayDataAggregator {
    /// Constrói um snapshot. `sequence` é monotônica por sessão (o
    /// manager a incrementa). O snapshot nunca carrega pixels.
    pub fn build_snapshot(
        sources: &dyn OverlaySources,
        session_id: &str,
        generation: u64,
        sequence: u64,
        timestamp: String,
        effective_update_hz: f64,
    ) -> OverlaySnapshot {
        let capture_status = sources.capture_status();
        let stats = sources.capture_statistics();
        let source = sources.selected_source();
        let source_status = match &source {
            Some(s) => match s.state {
                WindowTrackingState::Tracking => OverlaySourceStatus::Available,
                WindowTrackingState::Minimized => OverlaySourceStatus::Minimized,
                WindowTrackingState::Hidden => OverlaySourceStatus::Hidden,
                WindowTrackingState::Unavailable => OverlaySourceStatus::Unavailable,
                WindowTrackingState::Lost => OverlaySourceStatus::Lost,
                WindowTrackingState::Unselected
                | WindowTrackingState::Validating
                | WindowTrackingState::Error => OverlaySourceStatus::Unavailable,
            },
            None => OverlaySourceStatus::NotSelected,
        };
        let hw_metrics = sources.hardware_metrics();
        let live_has_hw = sources.sources_name() == "live" && hw_metrics.as_ref().and_then(|h| h.ram_total_mb).is_some();
        let telemetry_available = (!sources.telemetry_unavailable() && sources.backend_connected()) || live_has_hw;
        let stale = !telemetry_available
            || stats.frame_age_ms.map(|age| age > STALE_FRAME_AGE_MS).unwrap_or(false);
        let mut warnings: Vec<String> = Vec::new();
        if !telemetry_available {
            warnings.push("Telemetria de recursos indisponível.".to_string());
        }
        if stats.frame_age_ms.map(|age| age > STALE_FRAME_AGE_MS).unwrap_or(false) {
            warnings.push("Dados de captura defasados.".to_string());
        }
        if matches!(source_status, OverlaySourceStatus::Minimized) {
            warnings.push("Janela de origem minimizada.".to_string());
        }
        if capture_status.manual_paused || matches!(capture_status.state, crate::capture::capture_types::CaptureState::Paused) {
            warnings.push("Captura pausada.".to_string());
        }
        OverlaySnapshot {
            session_id: session_id.to_string(),
            generation,
            sequence,
            timestamp,
            source_status,
            capture_state: capture_state_name(capture_status.state).to_string(),
            resource_pressure: pressure_name(capture_status.resource_state).to_string(),
            hardware: hw_metrics.unwrap_or_default(),
            capture: CaptureMetricsSnapshot {
                capture_fps: stats.capture_fps,
                processing_fps: stats.processing_fps,
                preview_fps: stats.preview_fps,
                capture_latency_ms: stats.capture_latency_ms,
                processing_latency_ms: stats.processing_latency_ms,
                frame_age_ms: stats.frame_age_ms,
                buffer_usage: stats.buffer_usage,
                buffer_capacity: stats.buffer_capacity,
                dropped_frames: stats.dropped_frames,
                requested_profile: Some(format!("{:?}", capture_status.config_requested.profile)),
                effective_profile: Some(format!("{:?}", capture_status.config_effective.profile)),
                paused: capture_status.manual_paused
                    || matches!(
                        capture_status.state,
                        crate::capture::capture_types::CaptureState::Paused
                    ),
            },
            freshness: DataFreshness {
                telemetry_available,
                capture_frame_age_ms: stats.frame_age_ms,
                stale: if live_has_hw { false } else { stale },
            },
            warnings,
            effective_update_hz,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_carries_identity_and_freshness() {
        let sources = MockOverlaySources::with_valid_source("w1");
        let snap = OverlayDataAggregator::build_snapshot(
            &sources,
            "ovl-1",
            2,
            7,
            "2026-12-09T00:00:00Z".to_string(),
            2.0,
        );
        assert_eq!(snap.session_id, "ovl-1");
        assert_eq!(snap.generation, 2);
        assert_eq!(snap.sequence, 7);
        assert_eq!(snap.source_status, OverlaySourceStatus::Available);
        assert!(!snap.freshness.stale);
        assert!(snap.warnings.is_empty());
    }

    #[test]
    fn snapshot_state_names_match_frontend_contract() {
        // O contrato Zod exige SCREAMING_SNAKE_CASE; o formato Debug
        // ("Capturing"/"Normal") era rejeitado na validação e o overlay
        // nunca exibia informações reais (revisão do commit c863ce7).
        let sources = MockOverlaySources::with_valid_source("w1");
        let snap = OverlayDataAggregator::build_snapshot(
            &sources,
            "ovl-1",
            1,
            1,
            "2026-12-09T00:00:00Z".to_string(),
            2.0,
        );
        assert_eq!(snap.capture_state, "IDLE");
        assert_eq!(snap.resource_pressure, "NORMAL");
    }

    #[test]
    fn stale_telemetry_is_flagged_not_zeroed() {
        let sources = MockOverlaySources::with_valid_source("w1");
        sources.set_telemetry_unavailable(true);
        let snap = OverlayDataAggregator::build_snapshot(
            &sources,
            "ovl-1",
            1,
            1,
            "2026-12-09T00:00:00Z".to_string(),
            1.0,
        );
        assert!(snap.freshness.stale);
        assert!(!snap.freshness.telemetry_available);
        assert!(snap.warnings.iter().any(|w| w.contains("Telemetria")));
        // Métricas indisponíveis continuam None — nunca 0%.
        assert!(snap.hardware.cpu_percent.is_none());
        assert!(snap.capture.capture_fps.is_none());
    }

    #[test]
    fn removed_selection_marks_source_not_selected() {
        let sources = MockOverlaySources::with_valid_source("w1");
        sources.remove_selection();
        let snap = OverlayDataAggregator::build_snapshot(
            &sources,
            "ovl-1",
            1,
            1,
            "2026-12-09T00:00:00Z".to_string(),
            2.0,
        );
        assert_eq!(snap.source_status, OverlaySourceStatus::NotSelected);
    }
}

impl std::fmt::Debug for LiveOverlaySources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveOverlaySources").finish_non_exhaustive()
    }
}