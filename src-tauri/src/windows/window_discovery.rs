//! Window Discovery — Fase 07 (item 10).
//!
//! Enumeração de janelas de nível superior com as APIs Win32, através de
//! um `WindowProvider` (trait) para que a lógica seja testável sem Windows
//! (provedor simulado) e o código nativo fique isolado atrás de
//! `#[cfg(target_os = "windows")]`.
//!
//! Não há injeção de DLL, leitura de memória de processos externos nem
//! evasão de proteções. Apenas leitura de metadados públicos da janela.

use super::window_errors::{WindowError, WindowResult};
use super::window_geometry::{bounds_from_rect, dpi_scale_factor};
use super::window_types::{
    format_rfc3339, Bounds, CoordinateSystem, CoordinateUnit, MonitorInfo, WindowAvailability,
    WindowFilter, WindowIdentity, WindowInfo,
};

/// Dados brutos de uma janela, coletados pelo provedor nativo.
#[derive(Debug, Clone)]
pub struct RawWindow {
    pub hwnd: u64,
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub process_name: Option<String>,
    pub process_start_time: u64,
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub focused: bool,
    pub cloaked: bool,
    pub outer_left: i32,
    pub outer_top: i32,
    pub outer_right: i32,
    pub outer_bottom: i32,
    pub client_left: i32,
    pub client_top: i32,
    pub client_right: i32,
    pub client_bottom: i32,
    pub dpi: u32,
}

/// Provedor de dados nativos de janelas (item 10).
pub trait WindowProvider: Send + Sync {
    /// Enumera as janelas de nível superior.
    fn enumerate_windows(&self) -> WindowResult<Vec<RawWindow>>;
    /// Relê uma janela pelo HWND (validação de identidade).
    fn read_window(&self, hwnd: u64) -> WindowResult<Option<RawWindow>>;
    /// Nome do provedor (diagnóstico).
    fn provider_name(&self) -> &'static str;
}

/// Provedor indisponível fora do Windows.
pub struct UnsupportedWindowProvider;

impl WindowProvider for UnsupportedWindowProvider {
    fn enumerate_windows(&self) -> WindowResult<Vec<RawWindow>> {
        Err(WindowError::unsupported_platform())
    }

    fn read_window(&self, _hwnd: u64) -> WindowResult<Option<RawWindow>> {
        Err(WindowError::unsupported_platform())
    }

    fn provider_name(&self) -> &'static str {
        "unsupported"
    }
}

/// Provedor simulado (testes e homologação sem Windows).
///
/// Os cenários de teste podem substituir o inventário em tempo de execução
/// (`set_windows`), simulando encerramento, reinício de processo e
/// reutilização de HWND.
#[derive(Debug, Default)]
pub struct MockWindowProvider {
    windows: std::sync::Mutex<Vec<RawWindow>>,
}

impl MockWindowProvider {
    pub fn new(windows: Vec<RawWindow>) -> Self {
        Self { windows: std::sync::Mutex::new(windows) }
    }

    pub fn set_windows(&self, windows: Vec<RawWindow>) {
        *self.windows.lock().expect("mock travado") = windows;
    }
}

impl WindowProvider for MockWindowProvider {
    fn enumerate_windows(&self) -> WindowResult<Vec<RawWindow>> {
        Ok(self.windows.lock().expect("mock travado").clone())
    }

    fn read_window(&self, hwnd: u64) -> WindowResult<Option<RawWindow>> {
        Ok(self.windows.lock().expect("mock travado").iter().find(|w| w.hwnd == hwnd).cloned())
    }

    fn provider_name(&self) -> &'static str {
        "mock"
    }
}

impl RawWindow {
    /// Janela de teste sintética (usada pelos testes do manager/tracker).
    pub fn test_window(hwnd: u64, pid: u32, title: &str) -> Self {
        Self {
            hwnd,
            pid,
            title: title.to_string(),
            class_name: "TestWindowClass".to_string(),
            process_name: Some("test-app.exe".to_string()),
            process_start_time: 1_000_000,
            visible: true,
            minimized: false,
            maximized: false,
            focused: false,
            cloaked: false,
            outer_left: 100,
            outer_top: 100,
            outer_right: 900,
            outer_bottom: 700,
            client_left: 100,
            client_top: 130,
            client_right: 900,
            client_bottom: 700,
            dpi: 96,
        }
    }
}

/// Enumera e transforma janelas brutas em contratos `WindowInfo`.
///
/// Aplica as exclusões padrão (item 13): janelas do próprio processo Nexa,
/// janelas sem título (salvo `include_untitled`), superfícies ocultas pelo
/// compositor (salvo `include_cloaked`) e janelas auxiliares sem área visual.
/// O `monitor_id` é associado pelo centro da janela, quando há monitores.
/// A geração da identidade é 0 aqui; o registro atribui a geração real.
pub fn discover_windows(
    provider: &dyn WindowProvider,
    filter: &WindowFilter,
    monitors: &[MonitorInfo],
    own_pid: u32,
    own_exe_name: &str,
) -> WindowResult<Vec<WindowInfo>> {
    let raws = provider.enumerate_windows()?;
    let query = filter.query.as_deref().map(str::to_lowercase);
    let mut out: Vec<WindowInfo> = Vec::new();
    for raw in raws {
        // Exclusões padrão (item 13).
        if raw.pid == own_pid {
            continue;
        }
        if let Some(name) = raw.process_name.as_deref() {
            if !own_exe_name.is_empty() && name.eq_ignore_ascii_case(own_exe_name) {
                continue;
            }
        }
        if !filter.include_untitled && raw.title.trim().is_empty() {
            continue;
        }
        if !filter.include_cloaked && raw.cloaked {
            continue;
        }
        let has_area = (raw.outer_right > raw.outer_left && raw.outer_bottom > raw.outer_top)
            || (raw.client_right > raw.client_left && raw.client_bottom > raw.client_top);
        if !has_area && !raw.visible {
            continue;
        }
        // Filtro por visibilidade.
        match filter.visibility.as_deref() {
            Some("visible") if !(raw.visible && !raw.minimized) => continue,
            Some("minimized") if !raw.minimized => continue,
            _ => {}
        }
        // Filtro por texto (título ou processo).
        if let Some(q) = query.as_deref() {
            let hay_title = raw.title.to_lowercase();
            let hay_proc = raw.process_name.as_deref().unwrap_or("").to_lowercase();
            if !hay_title.contains(q) && !hay_proc.contains(q) {
                continue;
            }
        }
        let window_bounds = bounds_from_rect(
            raw.outer_left,
            raw.outer_top,
            raw.outer_right,
            raw.outer_bottom,
            CoordinateUnit::PhysicalPx,
            CoordinateSystem::Screen,
        )
        .unwrap_or_else(|| Bounds::physical_screen(raw.outer_left, raw.outer_top, 0, 0));
        let client_bounds = bounds_from_rect(
            raw.client_left,
            raw.client_top,
            raw.client_right,
            raw.client_bottom,
            CoordinateUnit::PhysicalPx,
            CoordinateSystem::Screen,
        )
        .unwrap_or_else(|| Bounds::physical_client(raw.client_left, raw.client_top, 0, 0));
        let monitor_id = monitor_for_point(
            monitors,
            window_bounds.x + (window_bounds.width / 2) as i32,
            window_bounds.y + (window_bounds.height / 2) as i32,
        );
        if let Some(want) = filter.monitor_id.as_deref() {
            if monitor_id.as_deref() != Some(want) {
                continue;
            }
        }
        let availability = if raw.minimized {
            WindowAvailability::Minimized
        } else if raw.cloaked {
            WindowAvailability::Cloaked
        } else if !raw.visible {
            WindowAvailability::Hidden
        } else {
            WindowAvailability::Available
        };
        let identity = WindowIdentity {
            hwnd: raw.hwnd,
            pid: raw.pid,
            process_start_time: raw.process_start_time,
            generation: 0,
        };
        out.push(WindowInfo {
            window_id: identity.window_id(),
            hwnd: raw.hwnd,
            pid: raw.pid,
            title: raw.title.clone(),
            class_name: raw.class_name.clone(),
            process_name: raw.process_name.clone(),
            visible: raw.visible,
            minimized: raw.minimized,
            maximized: raw.maximized,
            focused: raw.focused,
            cloaked: raw.cloaked,
            window_bounds,
            client_bounds,
            monitor_id,
            dpi: if raw.dpi == 0 { 96 } else { raw.dpi },
            scale_factor: dpi_scale_factor(if raw.dpi == 0 { 96 } else { raw.dpi }),
            last_updated: format_rfc3339(std::time::SystemTime::now()),
            availability,
            identity,
        });
    }
    out.sort_by(|a, b| {
        a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.pid.cmp(&b.pid))
    });
    Ok(out)
}

/// Monitor que contém o ponto (x, y); `None` quando não há monitores.
fn monitor_for_point(monitors: &[MonitorInfo], x: i32, y: i32) -> Option<String> {
    for m in monitors {
        if x >= m.x && x < m.x + m.width as i32 && y >= m.y && y < m.y + m.height as i32 {
            return Some(m.monitor_id.clone());
        }
    }
    monitors.iter().find(|m| m.is_primary).map(|m| m.monitor_id.clone())
}

// ---------------------------------------------------------------------------
// Implementação Win32 (somente Windows)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
pub struct Win32WindowProvider;

#[cfg(target_os = "windows")]
impl Win32WindowProvider {
    pub fn new() -> Self {
        Self
    }

    fn read_raw(&self, hwnd: windows::Win32::Foundation::HWND) -> Option<RawWindow> {
        use windows::Win32::Foundation::{BOOL, POINT, RECT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowRect,
            GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
            IsZoomed,
        };
        use windows::core::PWSTR;

        if !unsafe { IsWindow(hwnd) }.as_bool() {
            return None;
        }
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return None;
        }
        let title = {
            let mut buf = [0u16; 512];
            let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
            if len <= 0 {
                String::new()
            } else {
                String::from_utf16_lossy(&buf[..len as usize])
            }
        };
        let class_name = {
            let mut buf = [0u16; 256];
            let len = unsafe { GetClassNameW(hwnd, &mut buf) };
            if len <= 0 {
                String::new()
            } else {
                String::from_utf16_lossy(&buf[..len as usize])
            }
        };
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let minimized = unsafe { IsIconic(hwnd) }.as_bool();
        let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
        let focused = unsafe { GetForegroundWindow() } == hwnd;
        let (outer_left, outer_top, outer_right, outer_bottom) = {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                (rect.left, rect.top, rect.right, rect.bottom)
            } else {
                (0, 0, 0, 0)
            }
        };
        let (client_left, client_top, client_right, client_bottom) = {
            let mut rect = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                let mut top_left = POINT { x: rect.left, y: rect.top };
                let mut bottom_right = POINT { x: rect.right, y: rect.bottom };
                let ok_tl = unsafe { ClientToScreen(hwnd, &mut top_left) }.as_bool();
                let ok_br = unsafe { ClientToScreen(hwnd, &mut bottom_right) }.as_bool();
                if ok_tl && ok_br {
                    (top_left.x, top_left.y, bottom_right.x, bottom_right.y)
                } else {
                    (rect.left, rect.top, rect.right, rect.bottom)
                }
            } else {
                (0, 0, 0, 0)
            }
        };
        let cloaked = {
            let mut value: u32 = 0;
            let ok = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    &mut value as *mut u32 as *mut std::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                )
            };
            ok.is_ok() && value != 0
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let (process_name, process_start_time) = {
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid) };
            match handle {
                Ok(h) => {
                    let name = {
                        let mut buf = [0u16; 512];
                        let mut size = buf.len() as u32;
                        let ok = unsafe {
                            QueryFullProcessImageNameW(
                                h,
                                PROCESS_NAME_WIN32,
                                PWSTR(buf.as_mut_ptr()),
                                &mut size,
                            )
                        }
                        .is_ok();
                        if ok && size > 0 {
                            let full = String::from_utf16_lossy(&buf[..size as usize]);
                            full.rsplit(['\\', '/']).next().map(str::to_string)
                        } else {
                            None
                        }
                    };
                    let start = {
                        let mut creation = windows::Win32::Foundation::FILETIME::default();
                        let mut exit = windows::Win32::Foundation::FILETIME::default();
                        let mut kernel = windows::Win32::Foundation::FILETIME::default();
                        let mut user = windows::Win32::Foundation::FILETIME::default();
                        let ok = unsafe { GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user) }
                            .is_ok();
                        if ok {
                            ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64
                        } else {
                            0
                        }
                    };
                    unsafe {
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                    }
                    (name, start)
                }
                Err(_) => (None, 0),
            }
        };
        Some(RawWindow {
            hwnd: hwnd.0 as usize as u64,
            pid,
            title,
            class_name,
            process_name,
            process_start_time,
            visible,
            minimized,
            maximized,
            focused,
            cloaked,
            outer_left,
            outer_top,
            outer_right,
            outer_bottom,
            client_left,
            client_top,
            client_right,
            client_bottom,
            dpi,
        })
    }
}

#[cfg(target_os = "windows")]
impl WindowProvider for Win32WindowProvider {
    fn enumerate_windows(&self) -> WindowResult<Vec<RawWindow>> {
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
        use windows::Win32::UI::WindowsAndMessaging::EnumWindows;

        struct EnumCtx<'a> {
            provider: &'a Win32WindowProvider,
            out: Vec<RawWindow>,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            if let Some(raw) = ctx.provider.read_raw(hwnd) {
                ctx.out.push(raw);
            }
            TRUE
        }
        let mut ctx = EnumCtx { provider: self, out: Vec::new() };
        let ok = unsafe {
            EnumWindows(
                Some(enum_proc),
                LPARAM(&mut ctx as *mut EnumCtx as isize),
            )
        };
        if ok.is_err() {
            return Err(WindowError::api_failed("EnumWindows", "a enumeração de janelas falhou"));
        }
        Ok(ctx.out)
    }

    fn read_window(&self, hwnd: u64) -> WindowResult<Option<RawWindow>> {
        use windows::Win32::Foundation::HWND;
        Ok(self.read_raw(HWND(hwnd as usize as *mut std::ffi::c_void)))
    }

    fn provider_name(&self) -> &'static str {
        "win32"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider_with(windows: Vec<RawWindow>) -> MockWindowProvider {
        MockWindowProvider::new(windows)
    }

    #[test]
    fn duplicate_titles_get_distinct_identities() {
        let provider = provider_with(vec![
            RawWindow::test_window(100, 111, "BlueStacks App Player"),
            RawWindow::test_window(200, 222, "BlueStacks App Player"),
        ]);
        let found = discover_windows(&provider, &WindowFilter::default(), &[], 9999, "nexa-ai-player.exe")
            .expect("descoberta");
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].window_id, found[1].window_id);
        assert_eq!(found[0].title, found[1].title);
    }

    #[test]
    fn untitled_window_is_excluded_by_default_but_kept_when_requested() {
        let mut w = RawWindow::test_window(100, 111, "");
        w.title = String::new();
        let provider = provider_with(vec![w]);
        let def = discover_windows(&provider, &WindowFilter::default(), &[], 9999, "").expect("descoberta");
        assert!(def.is_empty());
        let kept = discover_windows(
            &provider,
            &WindowFilter { include_untitled: true, ..Default::default() },
            &[],
            9999,
            "",
        )
        .expect("descoberta");
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn own_process_windows_are_excluded() {
        let provider = provider_with(vec![RawWindow::test_window(100, 4242, "Nexa AI Player")]);
        let found = discover_windows(&provider, &WindowFilter::default(), &[], 4242, "nexa-ai-player.exe")
            .expect("descoberta");
        assert!(found.is_empty());
    }

    #[test]
    fn filter_by_query_matches_title_or_process() {
        let provider = provider_with(vec![
            RawWindow::test_window(100, 111, "Visual Studio Code"),
            RawWindow::test_window(200, 222, "Bloco de Notas"),
        ]);
        let found = discover_windows(
            &provider,
            &WindowFilter { query: Some("code".to_string()), ..Default::default() },
            &[],
            9999,
            "",
        )
        .expect("descoberta");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Visual Studio Code");
    }
}
