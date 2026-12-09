//! Dimensões e disposição dos painéis — Fase 09 (§8, §14).
//!
//! O Rust define as dimensões nativas da janela e a disposição dos
//! painéis; o frontend cuida da disposição visual interna de cada painel
//! (§12). Painéis: captura, hardware, recursos e (opcional) diagnóstico.

use super::overlay_types::{OverlayConfig, OverlayMode};
use serde::{Deserialize, Serialize};

/// Dimensões lógicas da janela por modo (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlaySize {
    pub width: u32,
    pub height: u32,
}

pub fn size_for_mode(mode: OverlayMode) -> OverlaySize {
    match mode {
        OverlayMode::Informative => OverlaySize { width: 360, height: 260 },
        OverlayMode::Interactive => OverlaySize { width: 420, height: 320 },
        OverlayMode::Compact => OverlaySize { width: 320, height: 120 },
    }
}

/// Painel do overlay (§14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayPanel {
    Capture,
    Hardware,
    Resource,
    Diagnostics,
}

/// Disposição de um painel dentro da janela (pixels lógicos, relativo à
/// janela).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayPanelLayout {
    pub panel: OverlayPanel,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub visible: bool,
}

/// Layout completo da janela: tamanho nativo + painéis empilhados.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayLayout {
    pub size: OverlaySize,
    pub mode: OverlayMode,
    pub panels: Vec<OverlayPanelLayout>,
}

/// Calcula o layout a partir do modo e da configuração (§14, §15, §17.1).
///
/// No modo Compacto só o essencial aparece (estado da sessão, perfil
/// efetivo, FPS e alertas — aqui, o painel de captura resumido). Sob
/// pressão DEGRADED o modo solicitado é mantido (desvio intencional da
/// §17.1, c863ce7): o layout usa o modo efetivo calculado pela config.
pub fn layout_for(config: &OverlayConfig) -> OverlayLayout {
    let size = size_for_mode(config.mode);
    let header_h: u32 = 28;
    let gap: u32 = 8;
    let mut panels: Vec<OverlayPanelLayout> = Vec::new();
    let mut y = header_h + gap;

    // Painéis ativos empilham verticalmente; cada um ocupa a largura
    // útil menos as margens laterais.
    let panel_width = size.width.saturating_sub(16);
    let mut add = |panel: OverlayPanel, height: u32, visible: bool, panels: &mut Vec<OverlayPanelLayout>, y: &mut u32| {
        panels.push(OverlayPanelLayout {
            panel,
            x: 8,
            y: *y,
            width: panel_width,
            height,
            visible,
        });
        if visible {
            *y += height + gap;
        }
    };

    match config.mode {
        OverlayMode::Compact => {
            // Compacto: só captura (resumida) — hardware/recursos ocultos.
            add(OverlayPanel::Capture, 64, config.capture_panel, &mut panels, &mut y);
        }
        _ => {
            add(OverlayPanel::Capture, 96, config.capture_panel, &mut panels, &mut y);
            add(OverlayPanel::Hardware, 72, config.hardware_panel, &mut panels, &mut y);
            add(OverlayPanel::Resource, 64, config.resource_panel, &mut panels, &mut y);
            add(OverlayPanel::Diagnostics, 56, config.diagnostics_panel, &mut panels, &mut y);
        }
    }

    OverlayLayout { size, mode: config.mode, panels }
}

/// Altura mínima/máxima da janela (controle de redimensionamento, §7.1).
pub const MIN_OVERLAY_WIDTH: u32 = 240;
pub const MIN_OVERLAY_HEIGHT: u32 = 100;
pub const MAX_OVERLAY_WIDTH: u32 = 800;
pub const MAX_OVERLAY_HEIGHT: u32 = 600;

/// Contém um tamanho solicitado aos limites controlados (§7.1).
pub fn clamp_size(width: u32, height: u32) -> OverlaySize {
    OverlaySize {
        width: width.max(MIN_OVERLAY_WIDTH).min(MAX_OVERLAY_WIDTH),
        height: height.max(MIN_OVERLAY_HEIGHT).min(MAX_OVERLAY_HEIGHT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_mode_shows_only_capture_panel() {
        let config = OverlayConfig { mode: OverlayMode::Compact, ..OverlayConfig::default() };
        let layout = layout_for(&config);
        assert_eq!(layout.size, OverlaySize { width: 320, height: 120 });
        let visible: Vec<_> = layout.panels.iter().filter(|p| p.visible).collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].panel, OverlayPanel::Capture);
    }

    #[test]
    fn informative_mode_stacks_enabled_panels() {
        let config = OverlayConfig::default();
        let layout = layout_for(&config);
        assert_eq!(layout.size, OverlaySize { width: 360, height: 260 });
        let visible: Vec<_> = layout.panels.iter().filter(|p| p.visible).map(|p| p.panel).collect();
        assert_eq!(visible, vec![OverlayPanel::Capture, OverlayPanel::Hardware, OverlayPanel::Resource]);
    }

    #[test]
    fn disabled_panels_do_not_take_space() {
        let config = OverlayConfig { hardware_panel: false, resource_panel: false, ..OverlayConfig::default() };
        let layout = layout_for(&config);
        let visible: Vec<_> = layout.panels.iter().filter(|p| p.visible).collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].panel, OverlayPanel::Capture);
    }

    #[test]
    fn size_is_clamped_to_controlled_bounds() {
        assert_eq!(clamp_size(10, 10), OverlaySize { width: 240, height: 100 });
        assert_eq!(clamp_size(5000, 5000), OverlaySize { width: 800, height: 600 });
    }
}
