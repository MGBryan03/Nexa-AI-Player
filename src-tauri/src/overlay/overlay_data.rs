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
#[derive(Debug)]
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
        self.capture.get_status().telemetry_unavailable
    }

    fn hardware_metrics(&self) -> Option<HardwareMetricsSnapshot> {
        // Sem cache síncrono no Backend Bridge (ver comentário do tipo):
        // indisponível, apresentado como N/D.
        None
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

    pub fn set_capture_state(&self, state: crate::capture::CaptureState) {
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
                state: crate::capture::CaptureState::Capturing,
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
        state: crate::capture::CaptureState::Idle,
        session: None,
        config_requested: crate::capture::CaptureConfig::default(),
        config_effective: crate::capture::CaptureConfig::default(),
        resource_state: crate::capture::ResourcePressure::Normal,
        manual_paused: false,
        telemetry_unavailable: false,
        revision: 0,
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
        let telemetry_available = !sources.telemetry_unavailable() && sources.backend_connected();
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
        if capture_status.manual_paused {
            warnings.push("Captura pausada.".to_string());
        }
        OverlaySnapshot {
            session_id: session_id.to_string(),
            generation,
            sequence,
            timestamp,
            source_status,
            capture_state: format!("{:?}", capture_status.state),
            resource_pressure: format!("{:?}", capture_status.resource_state),
            hardware: sources.hardware_metrics().unwrap_or_default(),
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
                        crate::capture::CaptureState::Paused
                    ),
            },
            freshness: DataFreshness {
                telemetry_available,
                capture_frame_age_ms: stats.frame_age_ms,
                stale,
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
