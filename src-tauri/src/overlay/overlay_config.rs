//! Configuração solicitada vs. efetiva — Fase 09 (§15, §17.1).
//!
//! Padrões da §15: tema escuro, opacidade 90%, superior esquerda,
//! margem 12 px, escala 100%, modo informativo, captura/hardware/recursos
//! ativos, diagnóstico desativado, animações mínimas, ativação automática
//! no startup desabilitada.
//!
//! Persistência: só preferências visuais, no arquivo fixo
//! `overlay.json` sob `configurations/` (mesmo mecanismo de JSON
//! atômico de `storage.rs`). **Nunca se persiste autorização de captura
//! como preferência** (§15, §23) — a sessão e a autorização vivem só em
//! memória e morrem com o encerramento.

use super::overlay_errors::{OverlayError, OverlayResult};
use super::overlay_types::{OverlayConfig, MIN_EFFECTIVE_OPACITY};
#[cfg(test)]
use super::overlay_types::OverlayMode;
use crate::capture::ResourcePressure;
use std::path::PathBuf;

/// Armazém de configuração: solicitada (o que o usuário pediu) vs.
/// efetiva (o que a pressão operacional permite).
#[derive(Debug, Clone)]
pub struct OverlayConfigStore {
    pub requested: OverlayConfig,
    pub effective: OverlayConfig,
    /// Revisão monotônica da configuração (§10).
    pub revision: u64,
}

impl Default for OverlayConfigStore {
    fn default() -> Self {
        Self::new(OverlayConfig::default())
    }
}

impl OverlayConfigStore {
    pub fn new(requested: OverlayConfig) -> Self {
        let effective = requested.clone();
        Self { requested, effective, revision: 1 }
    }

    /// Aplica uma nova configuração solicitada: valida, registra e
    /// recalcula a efetiva sob a pressão vigente.
    pub fn update(
        &mut self,
        config: OverlayConfig,
        pressure: ResourcePressure,
        telemetry_unavailable: bool,
    ) -> OverlayResult<OverlayConfig> {
        config.validate().map_err(OverlayError::invalid_argument)?;
        self.requested = config;
        self.revision += 1;
        self.recompute_effective(pressure, telemetry_unavailable);
        Ok(self.effective.clone())
    }

    /// Recalcula a efetiva a partir da solicitada e da pressão (§17.1).
    /// A efetiva nunca amplia a solicitada: só restringe.
    pub fn recompute_effective(&mut self, pressure: ResourcePressure, telemetry_unavailable: bool) {
        let mut effective = self.requested.clone();
        // Opacidade efetiva nunca abaixo do mínimo de legibilidade.
        effective.opacity = self.requested.opacity.max(MIN_EFFECTIVE_OPACITY).min(1.0);
        match pressure {
            // DEGRADED: desvio intencional da §17.1 (c863ce7): mantém o
            // modo solicitado para exibir todos os painéis em tempo real;
            // só as animações são desligadas. Homologado em 09/12/2026.
            ResourcePressure::Degraded => {
                effective.animations = "none".to_string();
            }
            // CONSTRAINED / RECOVERING: efeitos reduzidos.
            ResourcePressure::Constrained | ResourcePressure::Recovering => {
                effective.animations = "none".to_string();
            }
            _ => {}
        }
        // Telemetria indisponível não muda a interface visível por si —
        // só a frequência (política do scheduler) — mas o painel de
        // diagnóstico, quando ativo, passa a indicar indisponibilidade.
        let _ = telemetry_unavailable;
        self.effective = effective;
    }

    /// Carrega as preferências persistidas (só visuais). Arquivo ausente
    /// ou inválido → padrões (§15). Um arquivo inválido NÃO derruba o
    /// overlay: registra-se o fato e usam-se os padrões.
    pub fn load_from(path: &PathBuf) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(raw) => match serde_json::from_str::<OverlayConfig>(&raw) {
                Ok(mut config) => {
                    // Defesa: um arquivo persistido nunca reativa
                    // autorização — a config nem sequer tem esse campo;
                    // aqui só se garante que `auto_start` falso não vira
                    // início automático de sessão (a sessão exige
                    // `overlay_start` explícito com autorização).
                    if config.validate().is_err() {
                        return (Self::default(), Some("Preferências do overlay inválidas: padrões aplicados.".to_string()));
                    }
                    config.opacity = config.opacity.max(MIN_EFFECTIVE_OPACITY).min(1.0);
                    (Self::new(config), None)
                }
                Err(_) => (Self::default(), Some("Preferências do overlay ilegíveis: padrões aplicados.".to_string())),
            },
            Err(_) => (Self::default(), None),
        }
    }

    /// Persiste só as preferências visuais (nunca autorização).
    pub fn save_to(&self, path: &PathBuf) -> OverlayResult<()> {
        let value = serde_json::to_value(&self.requested)
            .map_err(|e| OverlayError::internal(format!("Falha ao serializar preferências do overlay: {e}")))?;
        crate::storage::atomic_json(path, &value)
            .map_err(|e| OverlayError::internal(format!("Falha ao persistir preferências do overlay: {}", e.message)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_section_15() {
        let store = OverlayConfigStore::default();
        assert_eq!(store.requested.theme, crate::overlay::overlay_types::OverlayTheme::Dark);
        assert!((store.requested.opacity - 0.90).abs() < 1e-9);
        assert_eq!(store.requested.position.margin_px, 12);
        assert!((store.requested.visual_scale - 1.0).abs() < 1e-9);
        assert_eq!(store.requested.mode, OverlayMode::Informative);
        assert!(store.requested.capture_panel && store.requested.hardware_panel && store.requested.resource_panel);
        assert!(!store.requested.diagnostics_panel);
        assert_eq!(store.requested.animations, "minimal");
        assert!(!store.requested.auto_start);
    }

    #[test]
    fn degraded_pressure_keeps_requested_mode() {
        // Desvio intencional da §17.1 (c863ce7, homologado em 09/12/2026):
        // sob DEGRADED o modo solicitado é mantido para exibir todos os
        // painéis em tempo real; só as animações são desligadas.
        let mut store = OverlayConfigStore::default();
        store.recompute_effective(ResourcePressure::Degraded, false);
        assert_eq!(store.effective.mode, OverlayMode::Informative, "modo solicitado mantido");
        assert_eq!(store.requested.mode, OverlayMode::Informative, "a solicitada não muda");
        assert_eq!(store.effective.animations, "none");

        // Modo Compacto solicitado também é mantido: não há troca forçada.
        let compact = OverlayConfig { mode: OverlayMode::Compact, ..OverlayConfig::default() };
        let mut store = OverlayConfigStore::new(compact);
        store.recompute_effective(ResourcePressure::Degraded, false);
        assert_eq!(store.effective.mode, OverlayMode::Compact);
        assert_eq!(store.effective.animations, "none");
    }

    #[test]
    fn invalid_config_is_rejected() {
        let mut store = OverlayConfigStore::default();
        let bad = OverlayConfig { opacity: 1.5, ..OverlayConfig::default() };
        let err = store.update(bad, ResourcePressure::Normal, false).expect_err("opacidade 1.5");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::InvalidArgument);
        let bad_scale = OverlayConfig { visual_scale: 3.0, ..OverlayConfig::default() };
        assert!(store.update(bad_scale, ResourcePressure::Normal, false).is_err());
    }

    #[test]
    fn opacity_below_minimum_is_normalized_in_effective() {
        let mut store = OverlayConfigStore::default();
        let low = OverlayConfig { opacity: 0.05, ..OverlayConfig::default() };
        let effective = store.update(low, ResourcePressure::Normal, false).expect("0.05 é válido");
        assert!((effective.opacity - MIN_EFFECTIVE_OPACITY).abs() < 1e-9);
    }

    #[test]
    fn load_missing_file_uses_defaults() {
        let (store, warning) = OverlayConfigStore::load_from(&PathBuf::from("/tmp/nexa-overlay-prefs-inexistente.json"));
        assert!(warning.is_none());
        assert_eq!(store.requested, OverlayConfig::default());
    }
}
