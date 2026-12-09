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

/// Retângulo em pixels FÍSICOS na tela global (§11, Fase 09.1).
///
/// O pipeline de posicionamento nativo trabalha num ÚNICO sistema de
/// coordenadas — o físico — e só converte para lógico na borda do Tauri
/// (que posiciona janelas em coordenadas lógicas). Margens e dimensões
/// lógicas são convertidas UMA vez pelo DPI do monitor da origem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PhysicalRect {
    /// Área útil física de um monitor (work area, sem conversão).
    pub fn work_area_of(monitor: &MonitorInfo) -> Self {
        Self {
            x: monitor.work_x,
            y: monitor.work_y,
            width: monitor.work_width as i32,
            height: monitor.work_height as i32,
        }
    }
}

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

/// Âncora 3×3 + personalizada dentro de um retângulo de referência
/// (sem contenção): o ponto da grade dentro de `reference`.
fn anchor_in_rect(
    position: &OverlayPosition,
    overlay_width: i32,
    overlay_height: i32,
    reference: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (rx, ry, rw, rh) = reference;
    let w = overlay_width;
    let h = overlay_height;
    let m = position.margin_px;
    match position.anchor {
        OverlayAnchor::TopLeft => (rx + m + position.offset_x, ry + m + position.offset_y),
        OverlayAnchor::TopCenter => (
            rx + (rw - w) / 2 + position.offset_x,
            ry + m + position.offset_y,
        ),
        OverlayAnchor::TopRight => (
            rx + rw - w - m + position.offset_x,
            ry + m + position.offset_y,
        ),
        OverlayAnchor::MiddleLeft => (
            rx + m + position.offset_x,
            ry + (rh - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::Center => (
            rx + (rw - w) / 2 + position.offset_x,
            ry + (rh - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::MiddleRight => (
            rx + rw - w - m + position.offset_x,
            ry + (rh - h) / 2 + position.offset_y,
        ),
        OverlayAnchor::BottomLeft => (
            rx + m + position.offset_x,
            ry + rh - h - m + position.offset_y,
        ),
        OverlayAnchor::BottomCenter => (
            rx + (rw - w) / 2 + position.offset_x,
            ry + rh - h - m + position.offset_y,
        ),
        OverlayAnchor::BottomRight => (
            rx + rw - w - m + position.offset_x,
            ry + rh - h - m + position.offset_y,
        ),
        // Personalizada: o deslocamento é relativo à origem da
        // referência.
        OverlayAnchor::Custom => (rx + position.offset_x, ry + position.offset_y),
    }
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
    let (mut x, mut y) = anchor_in_rect(
        position,
        w,
        h,
        (work_area.x, work_area.y, work_area.width, work_area.height),
    );
    x = clamp_to_work_area(x, w, work_area.x, work_area.width);
    y = clamp_to_work_area(y, h, work_area.y, work_area.height);
    (x, y)
}

/// Calcula a posição FÍSICA do overlay relativa à origem autorizada
/// (§10.2, §11, Fase 09.1).
///
/// A grade 3×3 + personalizada é calculada dentro da ÁREA CLIENTE da
/// origem (`origin`, em pixels físicos) e depois contida na ÁREA ÚTIL
/// do monitor (`limit`, em pixels físicos). Margem e deslocamentos são
/// lógicos na configuração e convertidos UMA vez aqui, pelo DPI do
/// monitor da origem; as dimensões já chegam em pixels físicos. O
/// chamador converte o resultado para lógico (uma única conversão) na
/// borda do Tauri.
pub fn compute_position_physical(
    position: &OverlayPosition,
    overlay_width_phys: u32,
    overlay_height_phys: u32,
    origin: &PhysicalRect,
    limit: &PhysicalRect,
    dpi: u32,
) -> (i32, i32) {
    let physical = OverlayPosition {
        anchor: position.anchor,
        offset_x: logical_to_physical(position.offset_x, dpi),
        offset_y: logical_to_physical(position.offset_y, dpi),
        margin_px: logical_to_physical(position.margin_px, dpi),
    };
    let w = overlay_width_phys as i32;
    let h = overlay_height_phys as i32;
    let (mut x, mut y) = anchor_in_rect(
        &physical,
        w,
        h,
        (origin.x, origin.y, origin.width, origin.height),
    );
    x = clamp_to_work_area(x, w, limit.x, limit.width);
    y = clamp_to_work_area(y, h, limit.y, limit.height);
    (x, y)
}

/// Valida a posição real da janela após a aplicação (§11, Fase 09.1):
/// a posição física lida de volta do sistema tem de coincidir com a
/// solicitada dentro da tolerância (arredondamento de DPI). `false` =
/// o sistema moveu a janela (ex.: contenção do SO) — o chamador corrige
/// a geometria armazenada para a posição real, em vez de presumir a
/// solicitada.
pub fn validate_applied_position(
    requested: (i32, i32),
    real: (i32, i32),
    tolerance_px: i32,
) -> bool {
    (requested.0 - real.0).abs() <= tolerance_px && (requested.1 - real.1).abs() <= tolerance_px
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

    #[test]
    fn physical_position_is_relative_to_origin_client_area() {
        // §10.2: a grade é calculada dentro da ÁREA CLIENTE da origem
        // (100, 80, 800×600, 96 DPI) e contida na área útil do monitor.
        let origin = PhysicalRect { x: 100, y: 80, width: 800, height: 600 };
        let limit = PhysicalRect { x: 0, y: 0, width: 1920, height: 1040 };
        let pos = OverlayPosition::default();
        let (x, y) = compute_position_physical(&pos, 360, 260, &origin, &limit, 96);
        assert_eq!((x, y), (112, 92), "TopLeft com margem 12 dentro da origem");
        let br = OverlayPosition { anchor: OverlayAnchor::BottomRight, offset_x: 0, offset_y: 0, margin_px: 12 };
        let (x, y) = compute_position_physical(&br, 360, 260, &origin, &limit, 96);
        assert_eq!((x, y), (528, 408), "BottomRight dentro da origem, não do monitor");
    }

    #[test]
    fn physical_position_is_clamped_to_monitor_work_area() {
        // Origem perto da borda direita: o overlay não sai da área útil.
        let origin = PhysicalRect { x: 1800, y: 900, width: 800, height: 600 };
        let limit = PhysicalRect { x: 0, y: 0, width: 1920, height: 1040 };
        let br = OverlayPosition { anchor: OverlayAnchor::BottomRight, offset_x: 0, offset_y: 0, margin_px: 12 };
        let (x, y) = compute_position_physical(&br, 360, 260, &origin, &limit, 96);
        assert_eq!(x, 1920 - 360, "contido na área útil");
        assert_eq!(y, 1040 - 260, "contido na área útil");
    }

    #[test]
    fn physical_position_converts_margin_once_per_monitor_dpi() {
        // §11: margem lógica 12 px a 150% DPI vira 18 px físicos; o
        // tamanho lógico 360×260 vira 540×390 físicos.
        let origin = PhysicalRect { x: 100, y: 80, width: 800, height: 600 };
        let limit = PhysicalRect { x: -1280, y: 0, width: 1280, height: 680 };
        let pos = OverlayPosition::default();
        let (x, y) = compute_position_physical(&pos, 540, 390, &origin, &limit, 144);
        assert_eq!((x, y), (118, 98), "margem 12 lógicos = 18 físicos a 150%");
    }

    #[test]
    fn applied_position_validation_uses_tolerance() {
        assert!(validate_applied_position((100, 50), (100, 50), 1));
        assert!(validate_applied_position((100, 50), (101, 51), 1));
        assert!(!validate_applied_position((100, 50), (102, 50), 1));
        assert!(!validate_applied_position((100, 50), (100, 60), 1));
    }
}
