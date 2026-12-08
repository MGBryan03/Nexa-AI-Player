//! Monitor Manager — Fase 07 (item 16), revisão Fase 07.2 (item 7).
//!
//! Identificação dos monitores conectados: id, principal, resolução,
//! coordenadas globais, área de trabalho útil, DPI, orientação e refresh
//! quando disponíveis. Coordenadas negativas são válidas (monitor à
//! esquerda ou acima do principal) e nunca são normalizadas para zero.
//!
//! Fase 07.2 (item 7): a leitura (`read`) foi separada da aplicação
//! (`apply`) para que o manager leia os monitores fora da seção crítica
//! e os aplique junto com o inventário, sob o mesmo bloqueio — um
//! resultado de descoberta obsoleto é descartado integralmente, inclusive
//! os monitores.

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
    /// Roteiro por chamada de `enumerate_monitors` (Fase 07.2, item 7):
    /// cada chamada consome a próxima entrada; esgotado o roteiro, volta
    /// ao cache configurado. Permite simular monitores que mudam entre
    /// duas descobertas concorrentes.
    script: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<Vec<MonitorInfo>>>>,
    enumerate_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl MockMonitorProvider {
    pub fn new(monitors: Vec<MonitorInfo>) -> Self {
        Self { monitors, script: Default::default(), enumerate_calls: Default::default() }
    }

    /// Define o roteiro de listas devolvidas por `enumerate_monitors`.
    pub fn set_script(&self, script: Vec<Vec<MonitorInfo>>) {
        *self.script.lock().expect("mock travado") = script.into_iter().collect();
    }

    /// Quantas vezes `enumerate_monitors` foi chamado.
    pub fn enumerate_calls(&self) -> usize {
        self.enumerate_calls.load(std::sync::atomic::Ordering::SeqCst)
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
        self.enumerate_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(list) = self.script.lock().expect("mock travado").pop_front() {
            return Ok(list);
        }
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

    /// Lê os monitores do provedor sem tocar no cache (Fase 07.2, item 7):
    /// a leitura ocorre fora da seção crítica de `discover_and_update`; a
    /// aplicação é feita por `apply`, sob o mesmo bloqueio que o inventário.
    pub fn read(&self) -> WindowResult<Vec<MonitorInfo>> {
        self.provider.enumerate_monitors()
    }

    /// Aplica uma lista de monitores já lida; retorna `true` quando houve
    /// alteração. Usado dentro da seção crítica de `discover_and_update`,
    /// junto com o `replace_all` do inventário.
    pub fn apply(&mut self, fresh: Vec<MonitorInfo>) -> bool {
        let changed = fresh != self.monitors;
        if changed {
            self.monitors = fresh;
            self.revision += 1;
        }
        changed
    }

    /// Atualiza o cache; retorna `true` quando houve alteração.
    pub fn refresh(&mut self) -> WindowResult<bool> {
        let fresh = self.read()?;
        Ok(self.apply(fresh))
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

    #[test]
    fn script_returns_entries_in_order() {
        // Fase 07.2 (item 7): roteiro por chamada, com volta ao cache.
        let provider = MockMonitorProvider::dual_different_dpi();
        let dual = provider.monitors.clone();
        let single = vec![dual[0].clone()];
        provider.set_script(vec![single.clone(), dual.clone()]);
        assert_eq!(provider.enumerate_monitors().expect("1"), single);
        assert_eq!(provider.enumerate_monitors().expect("2"), dual);
        assert_eq!(provider.enumerate_calls(), 2);
        // Esgotado o roteiro, volta ao cache configurado.
        assert_eq!(provider.enumerate_monitors().expect("3"), dual);
    }

    #[test]
    fn read_does_not_touch_cache_but_apply_does() {
        // Fase 07.2 (item 7): leitura e aplicação separadas.
        let mut mgr = MonitorManager::new(Box::new(MockMonitorProvider::dual_different_dpi()));
        let fresh = mgr.read().expect("read");
        assert_eq!(fresh.len(), 2);
        assert!(mgr.monitors().is_empty());
        assert!(mgr.apply(fresh));
        assert_eq!(mgr.monitors().len(), 2);
        assert!(!mgr.apply(mgr.monitors().to_vec()));
    }
}
