//! Monitor Manager — Fase 07 (item 16).
//!
//! Identificação dos monitores conectados: id, principal, resolução,
//! coordenadas globais, área de trabalho útil, DPI, orientação e refresh
//! quando disponíveis. Coordenadas negativas são válidas (monitor à
//! esquerda ou acima do principal) e nunca são normalizadas para zero.

use super::window_errors::{WindowError, WindowResult};
use super::window_geometry::dpi_scale_factor;
use super::window_types::MonitorInfo;

/// Provedor de dados de monitores.
pub trait MonitorProvider: Send + Sync + std::fmt::Debug {
    fn enumerate_monitors(&self) -> WindowResult<Vec<MonitorInfo>>;
    fn provider_name(&self) -> &'static str;
}

/// Provedor indisponível fora do Windows.
#[derive(Debug)]
pub struct UnsupportedMonitorProvider;

impl MonitorProvider for UnsupportedMonitorProvider {
    fn enumerate_monitors(&self) -> WindowResult<Vec<MonitorInfo>> {
        Err(WindowError::unsupported_platform())
    }

    fn provider_name(&self) -> &'static str {
        "unsupported"
    }
}

/// Provedor simulado (testes).
#[derive(Debug, Clone, Default)]
pub struct MockMonitorProvider {
    pub monitors: Vec<MonitorInfo>,
}

impl MockMonitorProvider {
    pub fn new(monitors: Vec<MonitorInfo>) -> Self {
        Self { monitors }
    }

    /// Dois monitores: principal 1920x1080 em (0,0) e secundário 1280x720
    /// à esquerda (x negativo), com DPI diferente — cenário dos testes.
    pub fn dual_different_dpi() -> Self {
        Self::new(vec![
            MonitorInfo {
                monitor_id: "DISPLAY1".to_string(),
                is_primary: true,
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                work_x: 0,
                work_y: 0,
                work_width: 1920,
                work_height: 1040,
                dpi: 96,
                scale_factor: 1.0,
                orientation: Some("landscape".to_string()),
                refresh_rate_hz: None,
            },
            MonitorInfo {
                monitor_id: "DISPLAY2".to_string(),
                is_primary: false,
                x: -1280,
                y: 0,
                width: 1280,
                height: 720,
                work_x: -1280,
                work_y: 0,
                work_width: 1280,
                work_height: 680,
                dpi: 144,
                scale_factor: 1.5,
                orientation: Some("landscape".to_string()),
                refresh_rate_hz: None,
            },
        ])
    }
}

impl MonitorProvider for MockMonitorProvider {
    fn enumerate_monitors(&self) -> WindowResult<Vec<MonitorInfo>> {
        Ok(self.monitors.clone())
    }

    fn provider_name(&self) -> &'static str {
        "mock"
    }
}

/// Cache de monitores com revisão (detecta conexão/desconexão).
#[derive(Debug)]
pub struct MonitorManager {
    provider: Box<dyn MonitorProvider>,
    monitors: Vec<MonitorInfo>,
    revision: u64,
}

impl MonitorManager {
    pub fn new(provider: Box<dyn MonitorProvider>) -> Self {
        Self { provider, monitors: Vec::new(), revision: 0 }
    }

    pub fn provider_name(&self) -> &'static str {
        self.provider.provider_name()
    }

    pub fn monitors(&self) -> &[MonitorInfo] {
        &self.monitors
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn primary(&self) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.is_primary).or(self.monitors.first())
    }

    pub fn find(&self, monitor_id: &str) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.monitor_id == monitor_id)
    }

    /// Atualiza o cache; retorna `true` quando houve alteração.
    pub fn refresh(&mut self) -> WindowResult<bool> {
        let fresh = self.provider.enumerate_monitors()?;
        let changed = fresh != self.monitors;
        if changed {
            self.monitors = fresh;
            self.revision += 1;
        }
        Ok(changed)
    }
}

// ---------------------------------------------------------------------------
// Implementação Win32 (somente Windows)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
#[derive(Debug)]
pub struct Win32MonitorProvider;

#[cfg(target_os = "windows")]
impl MonitorProvider for Win32MonitorProvider {
    fn enumerate_monitors(&self) -> WindowResult<Vec<MonitorInfo>> {
        use windows::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
        use windows::Win32::Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
        };
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

        struct Ctx {
            out: Vec<MonitorInfo>,
        }
        unsafe extern "system" fn enum_proc(
            monitor: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            let ok = unsafe {
                GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut windows::Win32::Graphics::Gdi::MONITORINFO)
            };
            if !ok.as_bool() {
                return TRUE;
            }
            let device = String::from_utf16_lossy(&info.szDevice)
                .trim_end_matches('\0')
                .trim()
                .to_string();
            let monitor_id = if device.is_empty() {
                format!("DISPLAY{}", ctx.out.len() + 1)
            } else {
                device.trim_start_matches("\\\\.\\").to_string()
            };
            let is_primary = info.monitorInfo.dwFlags & 0x0000_0001 != 0;
            let dpi = {
                let mut dpi_x: u32 = 96;
                let mut dpi_y: u32 = 96;
                let r = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
                if r.is_ok() && dpi_x > 0 {
                    dpi_x
                } else {
                    96
                }
            };
            let (width, height) = (
                (info.monitorInfo.rcMonitor.right - info.monitorInfo.rcMonitor.left).max(0) as u32,
                (info.monitorInfo.rcMonitor.bottom - info.monitorInfo.rcMonitor.top).max(0) as u32,
            );
            ctx.out.push(MonitorInfo {
                monitor_id,
                is_primary,
                x: info.monitorInfo.rcMonitor.left,
                y: info.monitorInfo.rcMonitor.top,
                width,
                height,
                work_x: info.monitorInfo.rcWork.left,
                work_y: info.monitorInfo.rcWork.top,
                work_width: (info.monitorInfo.rcWork.right - info.monitorInfo.rcWork.left).max(0) as u32,
                work_height: (info.monitorInfo.rcWork.bottom - info.monitorInfo.rcWork.top).max(0) as u32,
                dpi,
                scale_factor: dpi_scale_factor(dpi),
                orientation: if width >= height {
                    Some("landscape".to_string())
                } else {
                    Some("portrait".to_string())
                },
                // A taxa de atualização não é exposta por EnumDisplayMonitors;
                // obter via EnumDisplaySettings exigiria DEVMODE (fora do
                // escopo desta fase; registrado como indisponível).
                refresh_rate_hz: None,
            });
            TRUE
        }
        let mut ctx = Ctx { out: Vec::new() };
        let ok = unsafe {
            EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(enum_proc),
                LPARAM(&mut ctx as *mut Ctx as isize),
            )
        };
        if !ok.as_bool() {
            return Err(WindowError::api_failed(
                "EnumDisplayMonitors",
                "a enumeração de monitores falhou",
            ));
        }
        Ok(ctx.out)
    }

    fn provider_name(&self) -> &'static str {
        "win32"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_coordinates_are_preserved() {
        let mut mgr = MonitorManager::new(Box::new(MockMonitorProvider::dual_different_dpi()));
        assert!(mgr.refresh().expect("refresh"));
        let secondary = mgr.find("DISPLAY2").expect("secundário");
        assert_eq!(secondary.x, -1280);
        assert!((secondary.scale_factor - 1.5).abs() < 1e-9);
        assert!(mgr.primary().unwrap().is_primary);
    }

    #[test]
    fn refresh_without_change_does_not_bump_revision() {
        let mut mgr = MonitorManager::new(Box::new(MockMonitorProvider::dual_different_dpi()));
        assert!(mgr.refresh().expect("refresh"));
        let rev = mgr.revision();
        assert!(!mgr.refresh().expect("refresh"));
        assert_eq!(mgr.revision(), rev);
    }
}
