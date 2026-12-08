//! Frame Scheduler — Fase 08 (item 15).
//!
//! Diferencia a frequência de produção nativa da frequência de
//! processamento/apresentação: o controle de FPS limita processamento e
//! entrega, SEM presumir alterar a frequência de produção do WGC. As
//! resoluções dos perfis são limites da saída processada, nunca garantia
//! de captura nativa nessas dimensões — e a proporção original é sempre
//! preservada (`scale_to_limit`).

use super::capture_types::{profile_limits, scale_to_limit, CaptureConfig, CaptureProfile, ResourcePressure};
use std::time::{Duration, Instant};

/// Controle de frequência de processamento/apresentação.
#[derive(Debug)]
pub struct FrameScheduler {
    target_fps: u32,
    last_processed: Option<Instant>,
}

impl FrameScheduler {
    pub fn new(target_fps: u32) -> Self {
        Self { target_fps: target_fps.max(1), last_processed: None }
    }

    pub fn set_target_fps(&mut self, target_fps: u32) {
        self.target_fps = target_fps.max(1);
        self.last_processed = None;
    }

    pub fn target_fps(&self) -> u32 {
        self.target_fps
    }

    /// Intervalo mínimo entre quadros processados.
    pub fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.target_fps as f64)
    }

    /// Decide se um quadro pode ser processado agora (controle de FPS).
    /// O primeiro quadro após a criação/reconfiguração sempre passa.
    pub fn should_process(&mut self, now: Instant) -> bool {
        match self.last_processed {
            None => {
                self.last_processed = Some(now);
                true
            }
            Some(last) => {
                if now.duration_since(last) >= self.interval() {
                    self.last_processed = Some(now);
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// Configuração efetiva a partir da solicitada e da pressão de recursos
/// (item 16).
///
/// - `NORMAL`: conforme o orçamento efetivo.
/// - `CONSTRAINED`: reduz o processamento (metade do FPS, mínimo 10).
/// - `DEGRADED`: reduz frequência e recursos opcionais (10 FPS, 320×320).
/// - `CRITICAL`: a suspensão é decidida pelo manager, não aqui — a
///   configuração efetiva devolvida é a mínima, para o caso de retomada.
/// - `RECOVERING`: retoma gradualmente (no máximo 15 FPS).
///
/// Uma pausa manual ou revogação de autorização nunca é anulada por esta
/// função — ela só ajusta números; a decisão de suspender/retomar é do
/// `CaptureManager`.
pub fn effective_config(requested: &CaptureConfig, pressure: ResourcePressure) -> CaptureConfig {
    // Limites do perfil: `Custom` usa o solicitado (limitado pelo
    // orçamento em `CaptureConfig::validate`); os demais usam a tabela.
    let (profile_fps, limit_w, limit_h) = if requested.profile == CaptureProfile::Custom {
        (requested.target_fps, requested.max_width, requested.max_height)
    } else {
        profile_limits(requested.profile)
    };
    let mut effective = requested.clone();
    match pressure {
        ResourcePressure::Normal => {
            effective.target_fps = profile_fps;
        }
        ResourcePressure::Constrained => {
            effective.target_fps = (profile_fps / 2).max(10);
        }
        ResourcePressure::Degraded | ResourcePressure::Critical => {
            effective.target_fps = 10;
        }
        ResourcePressure::Recovering => {
            effective.target_fps = profile_fps.min(15);
        }
    }
    // Teto de dimensões do perfil efetivo (DEGRADED/CRITICAL: 320×320);
    // a saída nunca excede o solicitado nem o teto, sempre com a
    // proporção original preservada.
    let (cap_w, cap_h) = match pressure {
        ResourcePressure::Degraded | ResourcePressure::Critical => (320, 320),
        _ => (limit_w, limit_h),
    };
    let (w, h) = scale_to_limit(requested.max_width, requested.max_height, cap_w, cap_h);
    effective.max_width = w.max(64);
    effective.max_height = h.max(64);
    effective
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_types::CaptureProfile;

    #[test]
    fn scheduler_limits_processing_rate() {
        let mut scheduler = FrameScheduler::new(10);
        let start = Instant::now();
        assert!(scheduler.should_process(start));
        assert!(!scheduler.should_process(start));
        assert!(scheduler.should_process(start + Duration::from_millis(100)));
        assert!(!scheduler.should_process(start + Duration::from_millis(150)));
    }

    #[test]
    fn effective_config_degrades_under_pressure() {
        let requested = CaptureConfig {
            profile: CaptureProfile::Balanced,
            target_fps: 30,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let normal = effective_config(&requested, ResourcePressure::Normal);
        assert_eq!(normal.target_fps, 30);
        let constrained = effective_config(&requested, ResourcePressure::Constrained);
        assert_eq!(constrained.target_fps, 15);
        let degraded = effective_config(&requested, ResourcePressure::Degraded);
        assert_eq!(degraded.target_fps, 10);
        assert_eq!((degraded.max_width, degraded.max_height), (320, 320));
        let recovering = effective_config(&requested, ResourcePressure::Recovering);
        assert_eq!(recovering.target_fps, 15);
    }

    #[test]
    fn effective_config_never_exceeds_profile_limits() {
        // Custom com FPS alto continua limitado pelo orçamento do perfil
        // efetivo sob pressão (nunca acima de 60).
        let requested = CaptureConfig {
            profile: CaptureProfile::Custom,
            target_fps: 60,
            max_width: 1920,
            max_height: 1080,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let degraded = effective_config(&requested, ResourcePressure::Degraded);
        assert_eq!(degraded.target_fps, 10);
    }
}
