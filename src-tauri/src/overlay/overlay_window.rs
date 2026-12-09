//! Criação e gerenciamento da janela nativa — Fase 09 (§7, §7.1, §24).
//!
//! Uma ÚNICA janela overlay, criada sob demanda via Tauri 2 multiwindow
//! (`WebviewWindowBuilder`, label `overlay`): transparência habilitada,
//! decorações desabilitadas, redimensionamento controlado (mín/máx),
//! skip taskbar quando suportado, always-on-top condicionado ao modo,
//! foco desabilitado no modo informativo, visibilidade inicial oculta,
//! fundo transparente. A criação ocorre SOMENTE quando necessária (§7.1:
//! uma segunda WebView custa memória — referência da Fase 08: ~70,5% da
//! RAM do cenário Low era WebView2).
//!
//! A criação/destruição real vive atrás do trait `OverlayWindowBackend`
//! para que os testes usem um provedor simulado (§26.3) — o que depende
//! de Tauri/compositor fica reservado para homologação no Windows.

use super::overlay_errors::{OverlayError, OverlayResult};
use super::overlay_layout::{clamp_size, MAX_OVERLAY_HEIGHT, MAX_OVERLAY_WIDTH, MIN_OVERLAY_HEIGHT, MIN_OVERLAY_WIDTH};
use super::overlay_types::OVERLAY_WINDOW_LABEL;
use std::sync::Mutex;
use tauri::{AppHandle, LogicalPosition, LogicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Especificação de criação da janela overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayWindowSpec {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    /// Always-on-top condicionado ao modo (§7.1): ativo no informativo
    /// e no compacto; no interativo a janela continua no topo enquanto o
    /// usuário edita, mas sem capturar foco de outros apps.
    pub always_on_top: bool,
    /// Foco habilitado só no modo interativo (§7.1, §8).
    pub focusable: bool,
}

/// Backend de janela do overlay (real ou simulado).
pub trait OverlayWindowBackend: Send + Sync + std::fmt::Debug {
    fn create(&self, spec: &OverlayWindowSpec) -> OverlayResult<()>;
    fn destroy(&self) -> OverlayResult<()>;
    fn show(&self) -> OverlayResult<()>;
    fn hide(&self) -> OverlayResult<()>;
    fn set_position(&self, x: i32, y: i32) -> OverlayResult<()>;
    fn set_size(&self, width: u32, height: u32) -> OverlayResult<()>;
    fn set_always_on_top(&self, always_on_top: bool) -> OverlayResult<()>;
    fn set_focusable(&self, focusable: bool) -> OverlayResult<()>;
    fn exists(&self) -> bool;
    fn is_visible(&self) -> bool;
    fn backend_name(&self) -> &'static str;
}

/// Backend vivo: Tauri 2 multiwindow.
#[derive(Debug)]
pub struct TauriOverlayWindowBackend {
    app: AppHandle,
    window: Mutex<Option<WebviewWindow>>,
}

impl TauriOverlayWindowBackend {
    pub fn new(app: AppHandle) -> Self {
        Self { app, window: Mutex::new(None) }
    }

    fn with_window<F>(&self, f: F) -> OverlayResult<()>
    where
        F: FnOnce(&WebviewWindow) -> Result<(), tauri::Error>,
    {
        let guard = self.window.lock().map_err(|_| OverlayError::internal("Janela overlay indisponível."))?;
        let window = guard
            .as_ref()
            .ok_or_else(|| OverlayError::window_failed("Janela overlay não existe."))?;
        f(window).map_err(|e| OverlayError::window_failed(format!("Falha na janela overlay: {e}")))
    }
}

impl OverlayWindowBackend for TauriOverlayWindowBackend {
    fn create(&self, spec: &OverlayWindowSpec) -> OverlayResult<()> {
        let mut guard = self.window.lock().map_err(|_| OverlayError::internal("Janela overlay indisponível."))?;
        if guard.is_some() {
            return Ok(()); // Uma única janela: criar de novo é no-op.
        }
        let size = clamp_size(spec.width, spec.height);
        // Rota do frontend: a página flutuante (`FloatingOverlayPage`,
        // outro agente da Fase 09). A janela nasce OCULTA e sem foco.
        let window = WebviewWindowBuilder::new(
            &self.app,
            OVERLAY_WINDOW_LABEL,
            WebviewUrl::App("/floating-overlay".into()),
        )
        .title(spec.title.clone())
        .inner_size(LogicalSize::new(size.width as f64, size.height as f64))
        .min_inner_size(LogicalSize::new(MIN_OVERLAY_WIDTH as f64, MIN_OVERLAY_HEIGHT as f64))
        .max_inner_size(LogicalSize::new(MAX_OVERLAY_WIDTH as f64, MAX_OVERLAY_HEIGHT as f64))
        .position(LogicalPosition::new(spec.x as f64, spec.y as f64))
        .resizable(true)
        .decorations(false)
        .transparent(true)
        .skip_taskbar(true)
        .always_on_top(spec.always_on_top)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| OverlayError::window_creation_failed(format!("Falha ao criar a janela overlay: {e}")))?;
        *guard = Some(window);
        Ok(())
    }

    fn destroy(&self) -> OverlayResult<()> {
        let mut guard = self.window.lock().map_err(|_| OverlayError::internal("Janela overlay indisponível."))?;
        if let Some(window) = guard.take() {
            window
                .destroy()
                .map_err(|e| OverlayError::window_failed(format!("Falha ao destruir a janela overlay: {e}")))?;
        }
        Ok(())
    }

    fn show(&self) -> OverlayResult<()> {
        self.with_window(|w| w.show())
    }

    fn hide(&self) -> OverlayResult<()> {
        self.with_window(|w| w.hide())
    }

    fn set_position(&self, x: i32, y: i32) -> OverlayResult<()> {
        self.with_window(|w| w.set_position(LogicalPosition::new(x as f64, y as f64)))
    }

    fn set_size(&self, width: u32, height: u32) -> OverlayResult<()> {
        let size = clamp_size(width, height);
        self.with_window(|w| w.set_size(LogicalSize::new(size.width as f64, size.height as f64)))
    }

    fn set_always_on_top(&self, always_on_top: bool) -> OverlayResult<()> {
        self.with_window(|w| w.set_always_on_top(always_on_top))
    }

    fn set_focusable(&self, focusable: bool) -> OverlayResult<()> {
        // O foco é controlado na criação (`focused(false)`) e no modo:
        // o modo informativo nunca captura foco; o interativo permite.
        // Tauri 2 não expõe `set_focusable` estável em todas as
        // plataformas — a garantia aqui é comportamental (a janela nasce
        // sem foco e `show()` não a foca no modo informativo; o modo
        // interativo foca explicitamente via `focus()`).
        if focusable {
            self.with_window(|w| w.focus())
        } else {
            Ok(())
        }
    }

    fn exists(&self) -> bool {
        self.window.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    fn is_visible(&self) -> bool {
        self.window
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|w| w.is_visible().ok()))
            .unwrap_or(false)
    }

    fn backend_name(&self) -> &'static str {
        "tauri"
    }
}

/// Estado do backend simulado (testes).
#[derive(Debug, Default)]
pub struct MockWindowState {
    pub created: bool,
    pub visible: bool,
    pub fail_create: bool,
    pub fail_show: bool,
    pub positions: Vec<(i32, i32)>,
    pub sizes: Vec<(u32, u32)>,
    pub always_on_top: bool,
    pub focusable: bool,
    pub destroy_calls: u32,
}

/// Backend simulado (testes), no padrão de `MockMonitorProvider`.
#[derive(Debug, Default)]
pub struct MockOverlayWindowBackend {
    pub state: Mutex<MockWindowState>,
}

impl MockOverlayWindowBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_create_failure() -> Self {
        let backend = Self::new();
        if let Ok(mut state) = backend.state.lock() {
            state.fail_create = true;
        }
        backend
    }

    pub fn created(&self) -> bool {
        self.state.lock().map(|s| s.created).unwrap_or(false)
    }

    pub fn visible(&self) -> bool {
        self.state.lock().map(|s| s.visible).unwrap_or(false)
    }

    pub fn destroy_calls(&self) -> u32 {
        self.state.lock().map(|s| s.destroy_calls).unwrap_or(0)
    }

    pub fn positions(&self) -> Vec<(i32, i32)> {
        self.state.lock().map(|s| s.positions.clone()).unwrap_or_default()
    }
}

impl OverlayWindowBackend for MockOverlayWindowBackend {
    fn create(&self, spec: &OverlayWindowSpec) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        if state.fail_create {
            return Err(OverlayError::window_creation_failed("Falha simulada de criação da janela."));
        }
        state.created = true;
        state.visible = false;
        state.always_on_top = spec.always_on_top;
        state.focusable = spec.focusable;
        state.positions.push((spec.x, spec.y));
        state.sizes.push((spec.width, spec.height));
        Ok(())
    }

    fn destroy(&self) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.created = false;
        state.visible = false;
        state.destroy_calls += 1;
        Ok(())
    }

    fn show(&self) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        if state.fail_show {
            return Err(OverlayError::window_failed("Falha simulada ao mostrar a janela."));
        }
        if !state.created {
            return Err(OverlayError::window_failed("Janela overlay não existe."));
        }
        state.visible = true;
        Ok(())
    }

    fn hide(&self) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.visible = false;
        Ok(())
    }

    fn set_position(&self, x: i32, y: i32) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.positions.push((x, y));
        Ok(())
    }

    fn set_size(&self, width: u32, height: u32) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.sizes.push((width, height));
        Ok(())
    }

    fn set_always_on_top(&self, always_on_top: bool) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.always_on_top = always_on_top;
        Ok(())
    }

    fn set_focusable(&self, focusable: bool) -> OverlayResult<()> {
        let mut state = self.state.lock().map_err(|_| OverlayError::internal("Mock de janela travado."))?;
        state.focusable = focusable;
        Ok(())
    }

    fn exists(&self) -> bool {
        self.created()
    }

    fn is_visible(&self) -> bool {
        self.visible()
    }

    fn backend_name(&self) -> &'static str {
        "mock"
    }
}
