//! Geometria e DPI — Fase 07 (itens 14–15).
//!
//! Funções puras, sem dependência do Windows: conversões entre pixels
//! físicos e lógicos, validação de escalas e construção de retângulos a
//! partir de coordenadas Win32. A regra central é não aplicar o fator de
//! escala duas vezes: `GetWindowRect` devolve pixels físicos; a conversão
//! para lógico divide pelo fator uma única vez.

use super::window_types::{Bounds, CoordinateSystem, CoordinateUnit};

/// DPI de referência do Windows (100%).
pub const BASE_DPI: u32 = 96;

/// Escalas de exibição validadas (item 15): 100/125/150/175/200%.
pub const SUPPORTED_SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

/// Fator de escala (ex.: 120 DPI → 1.25).
pub fn dpi_scale_factor(dpi: u32) -> f64 {
    if dpi == 0 {
        1.0
    } else {
        dpi as f64 / BASE_DPI as f64
    }
}

/// Verifica se o fator corresponde a uma escala suportada (±0,01).
pub fn is_supported_scale(scale: f64) -> bool {
    SUPPORTED_SCALES.iter().any(|s| (scale - s).abs() < 0.01)
}

/// Converte uma coordenada lógica em física (multiplica pelo fator, uma vez).
pub fn logical_to_physical(logical: i32, dpi: u32) -> i32 {
    (logical as f64 * dpi_scale_factor(dpi)).round() as i32
}

/// Converte uma coordenada física em lógica (divide pelo fator, uma vez).
pub fn physical_to_logical(physical: i32, dpi: u32) -> i32 {
    (physical as f64 / dpi_scale_factor(dpi)).round() as i32
}

/// Converte uma dimensão lógica em física.
pub fn logical_size_to_physical(logical: u32, dpi: u32) -> u32 {
    ((logical as f64 * dpi_scale_factor(dpi)).round() as i64).max(0) as u32
}

/// Converte uma dimensão física em lógica.
pub fn physical_size_to_logical(physical: u32, dpi: u32) -> u32 {
    ((physical as f64 / dpi_scale_factor(dpi)).round() as i64).max(0) as u32
}

/// Constrói um `Bounds` a partir de coordenadas Win32 (left, top, right, bottom).
///
/// Retorna `None` quando o retângulo é invertido (right < left ou bottom < top).
/// Largura/altura zero são preservadas (janelas minimizadas podem ter área zero).
pub fn bounds_from_rect(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    unit: CoordinateUnit,
    system: CoordinateSystem,
) -> Option<Bounds> {
    if right < left || bottom < top {
        return None;
    }
    Some(Bounds {
        x: left,
        y: top,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
        unit,
        coordinate_system: system,
    })
}

/// Verifica se dois retângulos são iguais (posição e dimensões).
pub fn bounds_equal(a: &Bounds, b: &Bounds) -> bool {
    a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_scales_match_supported_values() {
        assert!((dpi_scale_factor(96) - 1.0).abs() < 1e-9);
        assert!((dpi_scale_factor(120) - 1.25).abs() < 1e-9);
        assert!((dpi_scale_factor(144) - 1.5).abs() < 1e-9);
        assert!((dpi_scale_factor(168) - 1.75).abs() < 1e-9);
        assert!((dpi_scale_factor(192) - 2.0).abs() < 1e-9);
        assert!(is_supported_scale(1.5));
        assert!(!is_supported_scale(1.33));
    }

    #[test]
    fn logical_800x600_at_150_percent_is_1200x900() {
        // Exemplo do item 15 do PDF.
        assert_eq!(logical_to_physical(800, 144), 1200);
        assert_eq!(logical_to_physical(600, 144), 900);
        assert_eq!(physical_to_logical(1200, 144), 800);
        assert_eq!(physical_size_to_logical(900, 144), 600);
    }

    #[test]
    fn scale_is_never_applied_twice() {
        let physical = logical_to_physical(800, 144);
        let back = physical_to_logical(physical, 144);
        assert_eq!(back, 800);
    }

    #[test]
    fn inverted_rect_is_rejected() {
        assert!(bounds_from_rect(100, 100, 50, 50, CoordinateUnit::PhysicalPx, CoordinateSystem::Screen).is_none());
        let ok = bounds_from_rect(-1920, 0, 0, 1080, CoordinateUnit::PhysicalPx, CoordinateSystem::Screen)
            .expect("retângulo válido");
        // Coordenadas negativas são válidas (monitor à esquerda do principal).
        assert_eq!(ok.x, -1920);
        assert_eq!(ok.width, 1920);
    }
}
