//! Controle de consumo do overlay — Fase 09 (§17, §17.1, §18).
//!
//! O overlay é registrado como consumidor INDEPENDENTE do Resource
//! Management Engine: Consumer ID `floating_overlay`, prioridade P3,
//! estado inicial inativo.
//!
//! Sobre o registro: **não existe registro tipado de consumidores no lado
//! Rust**. O registro canônico de consumidores vive no backend Python e
//! chega ao Rust apenas como `ConsumerModuleEntry` desserializada da
//! resposta de status de recursos (`backend_bridge.rs` —
//! `ResourceStatusResponse`/`ConsumerModuleEntry`). O Capture Manager
//! também não mantém um registro próprio: ele recebe a concessão pelo
//! canal de estado de recursos (`capture_set_resource_budget` /
//! `capture_apply_resource_state`, acionados pelo frontend a partir do
//! backend). O overlay segue o mesmo canal: este controlador mantém o
//! registro local (id, prioridade, estado, RAM/VRAM solicitada e
//! concedida) e expõe a concessão como limite operacional; a concessão
//! efetiva é informada por `set_granted_budget`, chamado pelo manager
//! quando o frontend reporta o orçamento do backend. **Operações de
//! segurança, revogação e encerramento NÃO dependem do orçamento P3**
//! (§17): `release()` e as transições de segurança executam mesmo sem
//! concessão conhecida.
//!
//! Estimativa de RAM: uma segunda janela WebView custa, na referência da
//! Fase 08 (§18), ~50 MB adicionais (meta < 60 MB, teto inicial 100 MB).
//! A RAM solicitada antes da criação é essa estimativa, não uma medição.

use super::overlay_errors::{OverlayError, OverlayResult};
use super::overlay_types::OverlayConsumerRegistration;
use crate::capture::ResourcePressure;
use serde::{Deserialize, Serialize};

/// Consumer ID do overlay (§17).
pub const OVERLAY_CONSUMER_ID: &str = "floating_overlay";
/// Prioridade do overlay (§17): P3 (opcional — abaixo da captura, P2).
pub const OVERLAY_CONSUMER_PRIORITY: &str = "P3";

/// RAM estimada antes da criação (§17, §18, §25): 50 MB de referência
/// para a segunda janela WebView (meta < 60 MB, teto inicial 100 MB).
pub const ESTIMATED_OVERLAY_RAM_BYTES: u64 = 50 * 1024 * 1024;
/// Teto inicial de referência de RAM adicional (§25).
pub const MAX_OVERLAY_RAM_BYTES: u64 = 100 * 1024 * 1024;

/// Estado do consumidor no Resource Management Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayConsumerState {
    Inactive,
    Active,
    Suspended,
    Released,
}

/// Política derivada da pressão operacional (§17.1).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayResourcePolicy {
    /// Teto de atualização (Hz). `None` = usar o teto do perfil; `Some(0)`
    /// = suspender atualizações.
    pub max_update_hz: Option<f64>,
    /// Forçar interface compacta.
    pub compact: bool,
    /// Ocultar a janela (ainda sem destruir).
    pub hide_window: bool,
    /// Destruir a janela para liberar a reserva (§17.1, CRITICAL).
    pub release_window: bool,
    /// Suspender atualizações (manter janela, sem novos snapshots).
    pub suspend_updates: bool,
    /// Política conservadora (telemetria indisponível / backend
    /// desconectado): limites baixos sem presumir normalidade.
    pub conservative: bool,
    pub reason: String,
}

/// Política por pressão operacional (§17.1).
pub fn policy_for_pressure(
    pressure: ResourcePressure,
    telemetry_unavailable: bool,
    backend_connected: bool,
) -> OverlayResourcePolicy {
    // Telemetria indisponível ou backend desconectado → limites
    // conservadores, SEM presumir normalidade (§17.1): mesmo com pressão
    // NORMAL reportada, a frequência cai para 1 Hz.
    let conservative = telemetry_unavailable || !backend_connected;
    let mut policy = match pressure {
        ResourcePressure::Normal => OverlayResourcePolicy {
            max_update_hz: None,
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: false,
            conservative,
            reason: "NORMAL: configuração autorizada.".to_string(),
        },
        ResourcePressure::Constrained => OverlayResourcePolicy {
            max_update_hz: Some(2.0),
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: false,
            conservative,
            reason: "CONSTRAINED: frequência e efeitos reduzidos.".to_string(),
        },
        ResourcePressure::Degraded => OverlayResourcePolicy {
            max_update_hz: Some(1.0),
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: false,
            conservative,
            reason: "DEGRADED: modo mantido, atualização limitada a 1 Hz.".to_string(),
        },
        ResourcePressure::Critical => OverlayResourcePolicy {
            max_update_hz: Some(0.0),
            compact: false,
            hide_window: true,
            release_window: true,
            suspend_updates: true,
            conservative,
            reason: "CRITICAL: ocultar e liberar a janela quando necessário.".to_string(),
        },
        ResourcePressure::Recovering => OverlayResourcePolicy {
            max_update_hz: Some(1.0),
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: false,
            conservative,
            reason: "RECOVERING: recuperação gradual.".to_string(),
        },
        ResourcePressure::Paused => OverlayResourcePolicy {
            max_update_hz: Some(0.0),
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: true,
            conservative,
            reason: "PAUSED: atualizações suspensas.".to_string(),
        },
        ResourcePressure::Initializing => OverlayResourcePolicy {
            max_update_hz: Some(1.0),
            compact: false,
            hide_window: false,
            release_window: false,
            suspend_updates: false,
            conservative: true,
            reason: "INITIALIZING: política conservadora.".to_string(),
        },
        ResourcePressure::Error => OverlayResourcePolicy {
            max_update_hz: Some(0.0),
            compact: false,
            hide_window: true,
            release_window: false,
            suspend_updates: true,
            conservative: true,
            reason: "ERROR: ocultar/encerrar com diagnóstico.".to_string(),
        },
    };
    if conservative && !matches!(pressure, ResourcePressure::Critical | ResourcePressure::Error | ResourcePressure::Paused)
    {
        // Sem telemetria confiável, o teto nunca passa de 1 Hz — mesmo
        // que a pressão reportada seja NORMAL.
        policy.max_update_hz = Some(policy.max_update_hz.map(|hz| hz.min(1.0)).unwrap_or(1.0));
        policy.reason.push_str(" Telemetria indisponível/backend desconectado: limites conservadores.");
    }
    policy
}

/// Controlador de consumo do overlay (§17).
#[derive(Debug, Clone)]
pub struct OverlayResourceController {
    pub registration: OverlayConsumerRegistration,
    pub state: OverlayConsumerState,
    /// Reserva ativa (a janela existe e consome a estimativa).
    pub reserved: bool,
}

impl Default for OverlayResourceController {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayResourceController {
    pub fn new() -> Self {
        Self {
            registration: OverlayConsumerRegistration {
                consumer_id: OVERLAY_CONSUMER_ID.to_string(),
                priority: OVERLAY_CONSUMER_PRIORITY.to_string(),
                state: "inactive".to_string(),
                requested_ram_bytes: ESTIMATED_OVERLAY_RAM_BYTES,
                granted_ram_bytes: None,
                requested_vram_bytes: None,
                granted_vram_bytes: None,
            },
            state: OverlayConsumerState::Inactive,
            reserved: false,
        }
    }

    /// Reserva estimada antes da criação da janela (§17).
    pub fn reserve(&mut self) {
        self.state = OverlayConsumerState::Active;
        self.registration.state = "active".to_string();
        self.reserved = true;
    }

    /// Admissão REAL antes da criação (§9.1, Fase 09.1): a janela só é
    /// criada quando o limite operacional vigente cobre a estimativa
    /// (50 MiB). Concessão conhecida e insuficiente → recusada
    /// (`ResourceExhausted`, §20); concessão desconhecida → vale o teto
    /// de referência (100 MiB), mesmo padrão do Capture Manager — a
    /// ausência de concessão nunca vira zero. A entrega da concessão
    /// pelo canal de estado de recursos (`set_granted_budget`) é o elo
    /// pendente da §9 (ver relatório): sem ela, o limite é sempre o
    /// teto de referência.
    pub fn try_reserve(&mut self) -> OverlayResult<()> {
        if self.operational_ram_limit() < ESTIMATED_OVERLAY_RAM_BYTES {
            return Err(OverlayError::new(
                crate::overlay::overlay_errors::OverlayErrorKind::ResourceExhausted,
                format!(
                    "Orçamento insuficiente para o overlay: concedidos {} MiB, estimados {} MiB.",
                    self.operational_ram_limit() / (1024 * 1024),
                    ESTIMATED_OVERLAY_RAM_BYTES / (1024 * 1024),
                ),
            ));
        }
        self.reserve();
        Ok(())
    }

    /// O limite operacional vigente cobre a estimativa de consumo?
    pub fn budget_sufficient(&self) -> bool {
        self.operational_ram_limit() >= ESTIMATED_OVERLAY_RAM_BYTES
    }

    /// Concessão informada pelo canal de estado de recursos (§17): a RAM
    /// concedida passa a ser o limite operacional. `None` = concessão
    /// desconhecida (nunca zero — sem concessão conhecida, só o teto
    /// global limita, mesmo padrão do Capture Manager).
    pub fn set_granted_budget(&mut self, ram_bytes: Option<u64>, vram_bytes: Option<u64>) {
        self.registration.granted_ram_bytes = ram_bytes;
        self.registration.granted_vram_bytes = vram_bytes;
    }

    /// Limite operacional de RAM: concessão conhecida, senão o teto de
    /// referência (§25).
    pub fn operational_ram_limit(&self) -> u64 {
        self.registration.granted_ram_bytes.unwrap_or(MAX_OVERLAY_RAM_BYTES)
    }

    pub fn suspend(&mut self) {
        if self.state == OverlayConsumerState::Active {
            self.state = OverlayConsumerState::Suspended;
            self.registration.state = "suspended".to_string();
        }
    }

    pub fn resume(&mut self) {
        if self.state == OverlayConsumerState::Suspended {
            self.state = OverlayConsumerState::Active;
            self.registration.state = "active".to_string();
        }
    }

    /// Libera a reserva no encerramento (§17). Não depende de concessão
    /// nem de telemetria: executa sempre.
    pub fn release(&mut self) {
        self.state = OverlayConsumerState::Released;
        self.registration.state = "released".to_string();
        self.reserved = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumer_identity_matches_spec() {
        let ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.registration.consumer_id, "floating_overlay");
        assert_eq!(ctrl.registration.priority, "P3");
        assert_eq!(ctrl.state, OverlayConsumerState::Inactive);
        assert_eq!(ctrl.registration.requested_ram_bytes, ESTIMATED_OVERLAY_RAM_BYTES);
        assert!(ctrl.registration.granted_ram_bytes.is_none());
    }

    #[test]
    fn critical_pressure_hides_and_releases() {
        let policy = policy_for_pressure(ResourcePressure::Critical, false, true);
        assert!(policy.hide_window && policy.release_window && policy.suspend_updates);
    }

    #[test]
    fn degraded_pressure_keeps_mode_and_caps_refresh() {
        // Mesmo desvio da config: DEGRADED não força compacto; só limita
        // a atualização a 1 Hz.
        let policy = policy_for_pressure(ResourcePressure::Degraded, false, true);
        assert!(!policy.compact);
        assert_eq!(policy.max_update_hz, Some(1.0));
    }

    #[test]
    fn telemetry_unavailable_never_presumes_normal() {
        // Pressão NORMAL reportada, mas telemetria indisponível → teto
        // conservador de 1 Hz, nunca o teto do perfil.
        let policy = policy_for_pressure(ResourcePressure::Normal, true, true);
        assert!(policy.conservative);
        assert_eq!(policy.max_update_hz, Some(1.0));
    }

    #[test]
    fn backend_disconnected_is_conservative() {
        let policy = policy_for_pressure(ResourcePressure::Normal, false, false);
        assert!(policy.conservative);
        assert_eq!(policy.max_update_hz, Some(1.0));
    }

    #[test]
    fn release_does_not_depend_on_grant() {
        let mut ctrl = OverlayResourceController::new();
        ctrl.reserve();
        assert!(ctrl.reserved);
        ctrl.release();
        assert!(!ctrl.reserved);
        assert_eq!(ctrl.state, OverlayConsumerState::Released);
    }

    #[test]
    fn insufficient_known_grant_refuses_reservation() {
        // §9.2 / §20: concedidos 40 MiB < estimados 50 MiB → recusa.
        let mut ctrl = OverlayResourceController::new();
        ctrl.set_granted_budget(Some(40 * 1024 * 1024), None);
        let err = ctrl.try_reserve().expect_err("40 MiB não cobre 50 MiB");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::ResourceExhausted);
        assert!(!ctrl.reserved, "sem reserva sem orçamento");
    }

    #[test]
    fn sufficient_known_grant_reserves_and_old_grant_is_discarded() {
        // §20: a concessão antiga (insuficiente) é substituída pela
        // nova — só a vigente vale para a tentativa.
        let mut ctrl = OverlayResourceController::new();
        ctrl.set_granted_budget(Some(40 * 1024 * 1024), None);
        assert!(ctrl.try_reserve().is_err());
        ctrl.set_granted_budget(Some(80 * 1024 * 1024), None);
        assert!(ctrl.try_reserve().is_ok());
        assert!(ctrl.reserved);
        assert_eq!(ctrl.operational_ram_limit(), 80 * 1024 * 1024);
    }

    #[test]
    fn unknown_grant_uses_reference_cap() {
        // Sem concessão conhecida, o teto de referência (100 MiB) cobre
        // a estimativa — a ausência nunca vira zero.
        let mut ctrl = OverlayResourceController::new();
        assert!(ctrl.budget_sufficient());
        assert!(ctrl.try_reserve().is_ok());
    }
}
