//! Posicionamento do overlay — Fase 09 (§11, §12).
//!
//! Grade de âncoras 3×3 + posição personalizada. Armazena-se âncora +
//! deslocamento relativo à origem da área útil do monitor, nunca só
//! coordenadas absolutas (§11.2), para que o overlay acompanhe a janela
//! entre monitores com escalas diferentes (§12).
//!
//! Regras de coordenadas:
//! - o Rust é o responsável pela geometria nativa (§12); o frontend cuida
//!   só da disposição visual interna — nenhuma conversão duplicada de DPI;
//! - conversões usam os helpers de `windows::window_geometry`
//!   (`dpi_scale_factor`, `logical_to_physical`, `physical_to_logical`);
//! - coordenadas negativas são válidas (monitor à esquerda/acima do
//!   principal) e nunca são normalizadas para zero;
//! - o overlay é sempre contido na ÁREA ÚTIL (work area) do monitor.

use super::overlay_types::{OverlayAnchor, OverlayGeometry, OverlayPosition};
use crate::windows::window_geometry::{dpi_scale_factor, logical_to_physical, physical_to_logical};
use crate::windows::window_types::MonitorInfo;

/// Área útil de um monitor em pixels lógicos (coordenadas globais).
#[derive(Debug, Clone, PartialEq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub monitor_id: Option<String>,
    pub dpi: u32,
    pub scale_factor: f64,
}

impl WorkArea {
    /// Área útil de um `MonitorInfo` em pixels lógicos. As coordenadas
    /// físicas do monitor são convertidas UMA vez pelo fator de escala.
    pub fn from_monitor(monitor: &MonitorInfo) -> Self {
        let scale = dpi_scale_factor(monitor.dpi);
        Self {
            x: physical_to_logical(monitor.work_x, monitor.dpi),
            y: physical_to_logical(monitor.work_y, monitor.dpi),
            width: physical_to_logical(monitor.work_x + monitor.work_width as i32, monitor.dpi)
                - physical_to_logical(monitor.work_x, monitor.dpi),
            height: physical_to_logical(monitor.work_y + monitor.work_height as i32, monitor.dpi)
                - physical_to_logical(monitor.work_y, monitor.dpi),
            monitor_id: Some(monitor.monitor_id.clone()),
            dpi: monitor.dpi,
            scale_factor: scale,
        }
    }

    /// Área útil de emergência quando não há monitor conhecido: o
    /// principal 1920×1080 a 100% (§12: monitor indisponível → revalidar
    /// ou ocultar; a geometria nunca inventa um monitor).
    pub fn fallback_primary() -> Self {
        Self { x: 0, y: 0, width: 1920, height: 1080, monitor_id: None, dpi: 96, scale_factor: 1.0 }
    }
}

/// Encontra o monitor que contém o ponto lógico (x, y), ou o monitor da
/// origem quando o ponto está fora de todos (janela parcialmente visível,
/// §12). Coordenadas negativas participam normalmente da busca.
pub fn monitor_for_point<'a>(monitors: &'a [MonitorInfo], x: i32, y: i32) -> Option<&'a MonitorInfo> {
    monitors.iter().find(|m| {
        let area = WorkArea::from_monitor(m);
        // Usa a área TOTAL do monitor (não só a útil) para a pertinência.
        let total_x = physical_to_logical(m.x, m.dpi);
        let total_y = physical_to_logical(m.y, m.dpi);
        let total_w = physical_to_logical(m.x + m.width as i32, m.dpi) - total_x;
        let total_h = physical_to_logical(m.y + m.height as i32, m.dpi) - total_y;
        let _ = area;
        x >= total_x && x < total_x + total_w && y >= total_y && y < total_y + total_h
    })
}

/// Monitor da origem, pelo id guardado na sessão; `None` quando o
/// monitor foi desconectado (§12: revalidar ou ocultar).
pub fn monitor_for_id<'a>(monitors: &'a [MonitorInfo], monitor_id: &str) -> Option<&'a MonitorInfo> {
    monitors.iter().find(|m| m.monitor_id == monitor_id)
}

/// Calcula a posição lógica do overlay a partir da âncora, do
/// deslocamento e da margem, dentro da área útil do monitor (§11.2).
///
/// A posição é contida na área útil: se o overlay for maior que a área,
/// ancora-se na origem da área (nunca fora da tela).
pub fn compute_position(
    position: &OverlayPosition,
    overlay_width: u32,
    overlay_height: u32,
    work_area: &WorkArea,
) -> (i32, i32) {
    let w = overlay_width as i32;
    let h = overlay_height as i32;
    let m = position.margin_px;
    let (mut x, mut y) = match position.anchor {
        OverlayAnchor::TopLeft => (work_area.x + m + position.offset_x, work_area.y + m + position.offset_y),
        OverlayAnchor::TopCenter => (
            work_area.x + (work_area.width - w) / 2 + position.offset_x,
            work_area.y + m + position.offset_y,
        ),
        OverlayAnchor::TopRight => (
            work_area.x + work_area.width - w - m + position.offset_x,
            work_area.y + m + position.offset_y,
        ),
        OverlayAnchor::MiddleLeft => (
            work_area.x + m + position.offset_x,
            work_area.y + (work_area.height - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::Center => (
            work_area.x + (work_area.width - w) / 2 + position.offset_x,
            work_area.y + (work_area.height - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::MiddleRight => (
            work_area.x + work_area.width - w - m + position.offset_x,
            work_area.y + (work_area.height - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::BottomLeft => (
            work_area.x + m + position.offset_x,
            work_area.y + work_area.height - h - m + position.offset_y,
        ),
        OverlayAnchor::BottomCenter => (
            work_area.x + (work_area.width - w) / 2 + position.offset_x,
            work_area.y + work_area.height - h - m + position.offset_y,
        ),
        OverlayAnchor::BottomRight => (
            work_area.x + work_area.width - w - m + position.offset_x,
            work_area.y + work_area.height - h - m + position.offset_y,
        ),
        // Personalizada: o deslocamento é relativo à origem da área útil.
        OverlayAnchor::Custom => (work_area.x + position.offset_x, work_area.y + position.offset_y),
    };
    x = clamp_to_work_area(x, w, work_area.x, work_area.width);
    y = clamp_to_work_area(y, h, work_area.y, work_area.height);
    (x, y)
}

/// Contém uma coordenada na área útil (§12: janela fora da área útil
/// respeita os limites). Se a dimensão excede a área, fixa na origem.
fn clamp_to_work_area(value: i32, size: i32, area_origin: i32, area_size: i32) -> i32 {
    if size >= area_size {
        return area_origin;
    }
    value.max(area_origin).min(area_origin + area_size - size)
}

/// Converte a geometria lógica do overlay para física (uma única
/// conversão, §12).
pub fn geometry_to_physical(geometry: &OverlayGeometry) -> (i32, i32, i32, i32) {
    (
        logical_to_physical(geometry.x, geometry.dpi),
        logical_to_physical(geometry.y, geometry.dpi),
        logical_to_physical(geometry.width as i32, geometry.dpi),
        logical_to_physical(geometry.height as i32, geometry.dpi),
    )
}

/// Verifica se uma geometria recebida está defasada (§26): revisões
/// menores que a vigente são descartadas.
pub fn is_stale_geometry(incoming_revision: u64, current_revision: u64) -> bool {
    incoming_revision < current_revision
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::monitor_manager::MockMonitorProvider;

    fn monitors() -> Vec<MonitorInfo> {
        // Principal 1920×1080 em (0,0) a 100% + secundário 1280×720 à
        // esquerda (x negativo) a 150% — mesmo padrão de
        // `MockMonitorProvider::dual_different_dpi`.
        MockMonitorProvider::dual_different_dpi().monitors
    }

    fn work_area_primary() -> WorkArea {
        WorkArea::from_monitor(&monitors()[0])
    }

    fn work_area_secondary() -> WorkArea {
        WorkArea::from_monitor(&monitors()[1])
    }

    #[test]
    fn top_left_uses_default_12px_margin() {
        let pos = OverlayPosition::default();
        let (x, y) = compute_position(&pos, 360, 260, &work_area_primary());
        assert_eq!((x, y), (12, 12));
    }

    #[test]
    fn all_nine_anchors_stay_inside_work_area() {
        let area = work_area_primary();
        for anchor in [
            OverlayAnchor::TopLeft,
            OverlayAnchor::TopCenter,
            OverlayAnchor::TopRight,
            OverlayAnchor::MiddleLeft,
            OverlayAnchor::Center,
            OverlayAnchor::MiddleRight,
            OverlayAnchor::BottomLeft,
            OverlayAnchor::BottomCenter,
            OverlayAnchor::BottomRight,
        ] {
            let pos = OverlayPosition { anchor, offset_x: 0, offset_y: 0, margin_px: 12 };
            let (x, y) = compute_position(&pos, 360, 260, &area);
            assert!(x >= area.x && x + 360 <= area.x + area.width, "{anchor:?} x={x}");
            assert!(y >= area.y && y + 260 <= area.y + area.height, "{anchor:?} y={y}");
        }
    }

    #[test]
    fn negative_coordinates_are_supported_on_secondary_monitor() {
        // Monitor secundário à esquerda: a área útil começa em x negativo.
        let area = work_area_secondary();
        assert!(area.x < 0, "área útil secundária deve começar em x negativo, obteve {}", area.x);
        let pos = OverlayPosition::default();
        let (x, y) = compute_position(&pos, 360, 260, &area);
        assert_eq!(x, area.x + 12);
        assert_eq!(y, area.y + 12);
        // O ponto pertence ao monitor secundário, não ao principal.
        let list = monitors(); let found = monitor_for_point(&list, x, y).expect("ponto no secundário");
        assert_eq!(found.monitor_id, "DISPLAY2");
    }

    #[test]
    fn dpi_change_keeps_logical_position_but_changes_physical() {
        // Mudança dinâmica de DPI (§12): a posição LÓGICA é estável; a
        // física é recalculada por uma única conversão.
        let geometry = OverlayGeometry {
            x: 100,
            y: 50,
            width: 360,
            height: 260,
            monitor_id: Some("DISPLAY1".to_string()),
            dpi: 96,
            scale_factor: 1.0,
            geometry_revision: 1,
        };
        let (px, py, _, _) = geometry_to_physical(&geometry);
        assert_eq!((px, py), (100, 50));
        let at_150 = OverlayGeometry { dpi: 144, scale_factor: 1.5, ..geometry };
        let (px150, py150, _, _) = geometry_to_physical(&at_150);
        assert_eq!((px150, py150), (150, 75));
    }

    #[test]
    fn overlay_larger_than_work_area_anchors_at_origin() {
        let area = work_area_primary();
        let (x, y) = compute_position(
            &OverlayPosition::default(),
            4000,
            3000,
            &area,
        );
        assert_eq!((x, y), (area.x, area.y));
    }

    #[test]
    fn stale_geometry_revision_is_discarded() {
        assert!(is_stale_geometry(3, 5));
        assert!(!is_stale_geometry(5, 5));
        assert!(!is_stale_geometry(6, 5));
    }

    #[test]
    fn disconnected_monitor_is_not_found() {
        assert!(monitor_for_id(&monitors(), "DISPLAY9").is_none());
        assert!(monitor_for_id(&monitors(), "DISPLAY2").is_some());
    }

    #[test]
    fn custom_position_is_relative_to_work_area_origin() {
        let area = work_area_secondary();
        let pos = OverlayPosition { anchor: OverlayAnchor::Custom, offset_x: 100, offset_y: 50, margin_px: 12 };
        let (x, y) = compute_position(&pos, 360, 260, &area);
        assert_eq!((x, y), (area.x + 100, area.y + 50));
    }
}
