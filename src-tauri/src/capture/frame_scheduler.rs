//! Frame Scheduler — Fase 08 (item 15).
//!
//! Diferencia a frequência de produção nativa da frequência de
//! processamento/apresentação: o controle de FPS limita processamento e
//! entrega, SEM presumir alterar a frequência de produção do WGC. As
//! resoluções dos perfis são limites da saída processada, nunca garantia
//! de captura nativa nessas dimensões — e a proporção original é sempre
//! preservada (`scale_to_limit`).

use super::capture_types::{
    check_budget, estimate_session_cost, profile_limits, scale_to_limit, CaptureConfig, CaptureProfile,
    ResourceBudget, ResourcePressure, TelemetryAvailability,
};
use std::time::{Duration, Instant};

/// Limites CONSERVADORES do modo degradado (Fase 08.3, item 5 — PDF,
/// para o hardware de referência i7-11800H / GTX 1650 / 8 GB RAM):
/// sem telemetria confiável, a captura continua (o espelhamento NÃO é
/// bloqueado), mas com FPS, resolução processada e buffers reduzidos —
/// o custo das texturas nativas (frame pool + staging) também conta, e
/// é validado pelo manager na admissão. Perfis High e Extreme ficam
/// temporariamente limitados a estes tetos.
pub const DEGRADED_MAX_FPS: u32 = 10;
/// Resolução processada máxima sem telemetria (416×416).
pub const DEGRADED_MAX_DIMENSION: u32 = 416;
/// Buffers máximos sem telemetria.
pub const DEGRADED_MAX_BUFFERS: usize = 2;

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
    ///
    /// Fase 08.1 (item 7): a fase avança pelo INTERVALO, não pelo
    /// instante atual — com o ciclo de recepção de 5 ms, fixar a fase em
    /// `now` quantizaria 60 FPS (16,67 ms) para 20 ms (50 FPS) e 30 FPS
    /// (33,33 ms) para 35 ms. Avançar a fase pelo intervalo mantém a
    /// taxa média (60 FPS e 30 FPS sustentados). Um atraso grande
    /// (thread pausada) reinicia a fase, sem rajada de recuperação.
    pub fn should_process(&mut self, now: Instant) -> bool {
        match self.last_processed {
            None => {
                self.last_processed = Some(now);
                true
            }
            Some(last) => {
                let interval = self.interval();
                let due = last + interval;
                if now >= due {
                    self.last_processed = if now.duration_since(last) > interval * 4 {
                        Some(now)
                    } else {
                        Some(due)
                    };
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
        // Fase 08.1 (item 11): INITIALIZING e PAUSED não suspendem a
        // captura, mas operam no mínimo conservador até o motor
        // estabilizar; ERROR é tratado como DEGRADED aqui — a suspensão
        // é decidida pelo manager (`ResourcePressure::suspends_capture`).
        ResourcePressure::Initializing | ResourcePressure::Paused | ResourcePressure::Error => {
            effective.target_fps = 10;
        }
    }
    // Teto de dimensões do perfil efetivo (DEGRADED/CRITICAL: 320×320);
    // a saída nunca excede o solicitado nem o teto, sempre com a
    // proporção original preservada.
    let (cap_w, cap_h) = match pressure {
        ResourcePressure::Degraded | ResourcePressure::Critical | ResourcePressure::Error => (320, 320),
        _ => (limit_w, limit_h),
    };
    let (w, h) = scale_to_limit(requested.max_width, requested.max_height, cap_w, cap_h);
    effective.max_width = w.max(64);
    effective.max_height = h.max(64);
    effective
}

/// Configuração efetiva com a disponibilidade da telemetria
/// (Fase 08.3, item 5).
///
/// - Telemetria DISPONÍVEL: aplica o orçamento efetivo
///   (`effective_config` com a pressão real).
/// - Telemetria INDISPONÍVEL: aplica os limites conservadores — FPS
///   até 10, resolução processada até 416×416, buffers até 2 — qualquer
///   que seja a pressão registrada (que pode estar defasada) e qualquer
///   que seja o perfil solicitado (High/Extreme temporariamente
///   limitados). A captura NÃO é bloqueada: continua em CAPTURING com
///   estes limites. A pressão crítica previamente confirmada continua
///   bloqueada — mas isso é decisão do manager (suspensão), não desta
///   função.
/// - Recuperação GRADUAL (`recovering`, telemetria recém-restabelecida):
///   o FPS sobe no máximo a 15 até o fim da janela de recuperação, em
///   vez de saltar direto ao perfil cheio.
pub fn effective_config_with_telemetry(
    requested: &CaptureConfig,
    pressure: ResourcePressure,
    telemetry_available: bool,
    recovering: bool,
) -> CaptureConfig {
    let mut effective = effective_config(requested, pressure);
    if !telemetry_available {
        effective.target_fps = effective.target_fps.min(DEGRADED_MAX_FPS);
        let (w, h) = scale_to_limit(
            effective.max_width,
            effective.max_height,
            DEGRADED_MAX_DIMENSION,
            DEGRADED_MAX_DIMENSION,
        );
        effective.max_width = w.max(64);
        effective.max_height = h.max(64);
        effective.max_buffers = effective.max_buffers.min(DEGRADED_MAX_BUFFERS);
    } else if recovering {
        effective.target_fps = effective.target_fps.min(15);
    }
    effective
}

/// Decisão da política central de configuração efetiva (Fase 08.4,
/// item 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectiveConfigDecision {
    /// Configuração autorizada: cabe no orçamento concedido (ou não há
    /// concessão conhecida).
    Authorized(CaptureConfig),
    /// Nem a configuração reduzida cabe no orçamento concedido: o
    /// chamador suspende a sessão ativa (motivo `BudgetExceeded`) ou
    /// rejeita a admissão. A configuração reduzida acompanha a decisão
    /// para que a sessão suspensa opere dentro do orçamento enquanto
    /// aguarda a recuperação.
    OverBudget(CaptureConfig),
}

/// Política CENTRAL de resolução da configuração efetiva (Fase 08.4,
/// item 6) — o ÚNICO ponto que decide a configuração efetiva.
///
/// Considera SIMULTANEAMENTE: configuração solicitada, pressão
/// operacional, disponibilidade da telemetria (desconhecida = limites
/// conservadores, nunca perfil cheio sem confirmação), orçamento RAM
/// concedido, orçamento VRAM concedido e dimensões nativas da captura
/// (o custo é calculado sobre elas). TODOS os caminhos que alteram a
/// configuração (`tick`, `set_granted_budget`, `apply_effective_config`,
/// `start`, `resume`) passam por esta política — nenhum deles recalcula
/// a configuração por conta própria, para que uma redução por orçamento
/// nunca seja desfeita pelo tick seguinte.
///
/// Ordem: configuração base (perfil + pressão + telemetria) → cabe no
/// orçamento? → sim: autorizada; não: tenta a reduzida (limites
/// conservadores, telemetria indisponível) → cabe: autorizada reduzida;
/// não: `OverBudget` (suspender/rejeitar).
pub fn resolve_effective_config(
    requested: &CaptureConfig,
    pressure: ResourcePressure,
    telemetry: TelemetryAvailability,
    recovering: bool,
    budget: &ResourceBudget,
    native_width: u32,
    native_height: u32,
) -> EffectiveConfigDecision {
    let telemetry_available = telemetry == TelemetryAvailability::Available;
    let base = effective_config_with_telemetry(requested, pressure, telemetry_available, recovering);
    if session_cost_fits(native_width, native_height, &base, budget) {
        return EffectiveConfigDecision::Authorized(base);
    }
    let reduced = effective_config_with_telemetry(requested, pressure, false, false);
    if reduced != base && session_cost_fits(native_width, native_height, &reduced, budget) {
        return EffectiveConfigDecision::Authorized(reduced);
    }
    EffectiveConfigDecision::OverBudget(reduced)
}

/// `true` quando o custo estimado da configuração cabe no orçamento
/// concedido. Custo com overflow (`None`) NUNCA cabe — a admissão é
/// recusada em vez de admitir um custo desconhecido.
fn session_cost_fits(
    native_width: u32,
    native_height: u32,
    effective: &CaptureConfig,
    budget: &ResourceBudget,
) -> bool {
    match estimate_session_cost(native_width, native_height, effective) {
        Some(cost) => check_budget(&cost, budget).is_ok(),
        None => false,
    }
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

    #[test]
    fn scheduler_supports_30_fps_balanced_with_simulated_clock() {
        // Fase 08.1 (item 7/17): com o ciclo de recepção separado da
        // manutenção (5 ms), o scheduler sustenta 30 FPS (Balanced) —
        // o teto antigo de 20 FPS do tick de 50 ms não existe mais.
        let mut scheduler = FrameScheduler::new(30);
        let start = Instant::now();
        let mut accepted = 0u32;
        // 1 s de ciclos de 5 ms (200 ciclos), como a thread de fundo.
        for i in 0..200 {
            let now = start + Duration::from_millis(i * 5);
            if scheduler.should_process(now) {
                accepted += 1;
            }
        }
        assert!((29..=31).contains(&accepted), "aceitos: {accepted} (esperado ~30)");
    }

    #[test]
    fn scheduler_supports_60_fps_extreme_with_simulated_clock() {
        // Fase 08.1 (item 7/17): perfil Extreme sustenta 60 FPS com o
        // ciclo de recepção de 5 ms.
        let mut scheduler = FrameScheduler::new(60);
        let start = Instant::now();
        let mut accepted = 0u32;
        for i in 0..200 {
            let now = start + Duration::from_millis(i * 5);
            if scheduler.should_process(now) {
                accepted += 1;
            }
        }
        assert!((58..=61).contains(&accepted), "aceitos: {accepted} (esperado ~60)");
    }

    #[test]
    fn new_engine_states_use_conservative_effective_config() {
        // Fase 08.1 (item 11): INITIALIZING/PAUSED/ERROR aceitos, com
        // configuração efetiva mínima e conservadora.
        let requested = CaptureConfig {
            profile: CaptureProfile::Balanced,
            target_fps: 30,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        assert_eq!(effective_config(&requested, ResourcePressure::Initializing).target_fps, 10);
        assert_eq!(effective_config(&requested, ResourcePressure::Paused).target_fps, 10);
        let error = effective_config(&requested, ResourcePressure::Error);
        assert_eq!(error.target_fps, 10);
        assert_eq!((error.max_width, error.max_height), (320, 320));
    }

    #[test]
    fn degraded_mode_applies_pdf_simulation() {
        // Fase 08.3 (item 5/15): simulação do PDF — telemetria
        // indisponível, sem pausa manual, último estado confiável
        // NORMAL, perfil solicitado Balanced → CAPTURING — DEGRADED,
        // FPS solicitado 30 → FPS permitido 10.
        let requested = CaptureConfig {
            profile: CaptureProfile::Balanced,
            target_fps: 30,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let degraded =
            effective_config_with_telemetry(&requested, ResourcePressure::Normal, false, false);
        assert_eq!(degraded.target_fps, 10);
        assert_eq!((degraded.max_width, degraded.max_height), (416, 416));
        assert_eq!(degraded.max_buffers, 2);
        // Com telemetria, o orçamento efetivo vale integralmente.
        let live = effective_config_with_telemetry(&requested, ResourcePressure::Normal, true, false);
        assert_eq!(live.target_fps, 30);
        assert_eq!((live.max_width, live.max_height), (640, 640));
        assert_eq!(live.max_buffers, 3);
    }

    #[test]
    fn degraded_mode_limits_high_and_extreme_profiles() {
        // Fase 08.3 (item 5/15): telemetria perdida em Extreme → redução
        // EFETIVA do perfil (não só aviso visual).
        let requested = CaptureConfig {
            profile: CaptureProfile::Extreme,
            target_fps: 60,
            max_width: 960,
            max_height: 960,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let degraded =
            effective_config_with_telemetry(&requested, ResourcePressure::Normal, false, false);
        assert_eq!(degraded.target_fps, 10);
        assert_eq!((degraded.max_width, degraded.max_height), (416, 416));
        assert_eq!(degraded.max_buffers, 2);
        let high = CaptureConfig {
            profile: CaptureProfile::High,
            target_fps: 45,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let degraded_high =
            effective_config_with_telemetry(&high, ResourcePressure::Normal, false, false);
        assert_eq!(degraded_high.target_fps, 10);
        assert_eq!(degraded_high.max_buffers, 2);
    }

    #[test]
    fn recovering_mode_recovers_gradually_not_instantly() {
        // Fase 08.3 (item 5/15): telemetria recuperada → recuperação
        // GRADUAL (FPS limitado a 15 na janela de recuperação).
        let requested = CaptureConfig {
            profile: CaptureProfile::Balanced,
            target_fps: 30,
            max_width: 640,
            max_height: 640,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        };
        let recovering =
            effective_config_with_telemetry(&requested, ResourcePressure::Normal, true, true);
        assert_eq!(recovering.target_fps, 15);
        assert_eq!((recovering.max_width, recovering.max_height), (640, 640));
    }

    // -- Fase 08.4 (item 6): política central de configuração efetiva --

    fn extreme_requested() -> CaptureConfig {
        CaptureConfig {
            profile: CaptureProfile::Extreme,
            target_fps: 60,
            max_width: 960,
            max_height: 960,
            max_buffers: 3,
            preserve_aspect_ratio: true,
        }
    }

    #[test]
    fn central_policy_unknown_telemetry_is_conservative() {
        // Item 6/8: telemetria DESCONHECIDA (inicialização antes da
        // sincronização) → limites conservadores, mesmo com pressão
        // Normal registrada e perfil Extreme solicitado.
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Unknown,
            false,
            &ResourceBudget::unknown(),
            800,
            600,
        );
        match decision {
            EffectiveConfigDecision::Authorized(config) => {
                assert_eq!(config.target_fps, 10);
                assert_eq!((config.max_width, config.max_height), (416, 416));
                assert_eq!(config.max_buffers, 2);
            }
            EffectiveConfigDecision::OverBudget(_) => panic!("sem concessão, o orçamento não limita"),
        }
    }

    #[test]
    fn central_policy_confirmed_telemetry_keeps_profile_when_budget_fits() {
        // Item 6: telemetria confirmada + orçamento suficiente → perfil
        // cheio autorizado.
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Available,
            false,
            &ResourceBudget::unknown(),
            800,
            600,
        );
        match decision {
            EffectiveConfigDecision::Authorized(config) => {
                assert_eq!(config.target_fps, 60);
                assert_eq!((config.max_width, config.max_height), (960, 960));
                assert_eq!(config.max_buffers, 3);
            }
            EffectiveConfigDecision::OverBudget(_) => panic!("sem concessão, o orçamento não limita"),
        }
    }

    #[test]
    fn central_policy_reduced_budget_reduces_config() {
        // Item 6: orçamento reduzido durante a captura → configuração
        // reduzida (não rejeição, quando a reduzida cabe).
        // Extreme 800×600 (Fase 08.5, item 8 — RAM agora inclui o vetor
        // de pixels nativos e a admissão compara o PICO):
        // cheia: RAM 8.601.600, pico 10.521.600;
        // reduzida (416×312, 2 buffers): RAM 3.879.936, pico 5.799.936.
        // RAM concedida de 6 MiB só admite a reduzida.
        let budget = ResourceBudget { ram_bytes: Some(6 * 1024 * 1024), vram_bytes: None, ..Default::default() };
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Available,
            false,
            &budget,
            800,
            600,
        );
        match decision {
            EffectiveConfigDecision::Authorized(config) => {
                assert_eq!(config.target_fps, 10);
                assert_eq!(config.max_buffers, 2);
            }
            EffectiveConfigDecision::OverBudget(_) => panic!("a reduzida cabe em 6 MiB"),
        }
    }

    #[test]
    fn central_policy_peak_ram_above_budget_is_not_admitted() {
        // Fase 08.5 (item 8): RAM temporária acima do orçamento →
        // alocação IMPEDIDA. Orçamento de 5 MiB cobre a RAM em regime
        // da reduzida (3.879.936) mas NÃO o pico (5.799.936) — nem a
        // reduzida é admitida.
        let budget = ResourceBudget { ram_bytes: Some(5 * 1024 * 1024), vram_bytes: None, ..Default::default() };
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Available,
            false,
            &budget,
            800,
            600,
        );
        assert!(matches!(decision, EffectiveConfigDecision::OverBudget(_)));
    }

    #[test]
    fn central_policy_insufficient_budget_is_over_budget() {
        // Item 6: orçamento insuficiente nem para a reduzida →
        // `OverBudget` (o chamador suspende/rejeita).
        let budget = ResourceBudget { ram_bytes: Some(1024 * 1024), vram_bytes: None, ..Default::default() };
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Available,
            false,
            &budget,
            800,
            600,
        );
        assert!(matches!(decision, EffectiveConfigDecision::OverBudget(_)));
    }

    #[test]
    fn central_policy_overflow_cost_never_fits() {
        // Item 6/7.1: custo com overflow nunca é admitido como se
        // coubesse — nem com orçamento desconhecido.
        let decision = resolve_effective_config(
            &extreme_requested(),
            ResourcePressure::Normal,
            TelemetryAvailability::Available,
            false,
            &ResourceBudget::unknown(),
            u32::MAX,
            u32::MAX,
        );
        assert!(matches!(decision, EffectiveConfigDecision::OverBudget(_)));
    }
}
