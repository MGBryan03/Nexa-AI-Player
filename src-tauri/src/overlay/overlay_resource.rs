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

/// Estado da concessão conhecida pelo overlay (Fase 09.2, §7.2/§8.2).
///
/// A distinção é diagnóstica e de admissão: um limite LOCAL nunca pode
/// ser apresentado como concessão real do backend. `Unknown` = nenhuma
/// concessão recebida; `Negotiated` = concessão real do Resource
/// Registry, com identidade e revisão; `LocalFallback` = teto de
/// referência local (100 MiB) usado porque o backend estava indisponível
/// — admissão conservadora, nunca confundida com concessão negociada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayGrantState {
    Unknown,
    Negotiated,
    LocalFallback,
}

impl OverlayGrantState {
    pub fn as_str(&self) -> &'static str {
        match self {
            OverlayGrantState::Unknown => "UNKNOWN",
            OverlayGrantState::Negotiated => "NEGOTIATED",
            OverlayGrantState::LocalFallback => "LOCAL_FALLBACK",
        }
    }
}

/// Identidade de uma concessão do Resource Registry (Fase 09.2, §8.2).
///
/// A concessão é vinculada a quem concedeu (`backend_session_id`), a
/// quem (`admission_id` pré-sessão ou `session_id` + `session_generation`
/// da sessão ativa) e ordenada por `budget_revision`. A revisão é
/// ordenada quando presente, mas NÃO é exigida: o backend pode conceder
/// legitimamente sem revisão (primeira concessão), e a ausência de
/// revisão só desliga a ordenação — nunca a validação de instância e de
/// vínculo (mesmo padrão do Capture Manager, Fase 08.6, item 7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayGrantIdentity {
    pub backend_session_id: Option<String>,
    pub budget_revision: Option<u64>,
    pub admission_id: Option<String>,
    pub session_id: Option<String>,
    pub session_generation: Option<u64>,
}

/// Resultado da aplicação de uma concessão (Fase 09.2, §8.2 — mesmo
/// vocabulário do `GrantOutcomeKind` da captura).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayGrantOutcome {
    /// Concessão aplicada (valores, identidade e revisão armazenados).
    Applied,
    /// Concessão descartada (obsoleta — revisão menor que a vigente,
    /// sessão diferente da ativa, backend anterior); nada é armazenado.
    Discarded,
    /// Concessão rejeitada (sem identidade completa, ou vinculada a
    /// tentativa desconhecida); nada é armazenado.
    Rejected,
}

/// Concessão de orçamento informada ao overlay (Fase 09.2, §8.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayGrantBudget {
    pub ram_bytes: Option<u64>,
    pub vram_bytes: Option<u64>,
    pub identity: OverlayGrantIdentity,
    /// `true` = fallback local explícito (backend indisponível): o
    /// teto de referência passa a valer como limite, marcado como
    /// `LocalFallback` — nunca como concessão negociada.
    pub local_fallback: bool,
}

/// Tentativa de admissão pendente do overlay (Fase 09.2, §8.2 — mesmo
/// padrão da captura, Fase 08.5, item 7). Só existe UMA tentativa
/// pendente por vez; uma tentativa é UMA tentativa, nunca reutilizada.
/// A concessão pré-sessão fica armazenada aqui até o `start_with_admission`
/// (transferência) ou o `cancel_admission` (invalidação).
#[derive(Debug, Clone)]
pub struct PendingOverlayAdmission {
    pub admission_id: String,
    pub window_id: String,
    pub budget: Option<OverlayGrantBudget>,
}

/// Novo ID de tentativa de admissão do overlay (`ovl-adm-<ms>-<n>`).
pub fn new_overlay_admission_id(counter: u64) -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("ovl-adm-{millis}-{counter}")
}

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
    /// Tentativa de admissão pendente (Fase 09.2, §8.2).
    pub pending_admission: Option<PendingOverlayAdmission>,
    /// Estado da concessão conhecida (Fase 09.2, §7.2/§8.2).
    pub grant_state: OverlayGrantState,
    /// Identidade da concessão vigente (Fase 09.2, §8.2).
    pub grant_identity: OverlayGrantIdentity,
    /// Contador monotônico dos IDs de admissão.
    pub admission_counter: u64,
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
                grant_state: OverlayGrantState::Unknown.as_str().to_string(),
            },
            state: OverlayConsumerState::Inactive,
            reserved: false,
            pending_admission: None,
            grant_state: OverlayGrantState::Unknown,
            grant_identity: OverlayGrantIdentity::default(),
            admission_counter: 0,
        }
    }

    /// Cria uma tentativa de admissão (Fase 09.2, §8.2 — mesmo padrão
    /// da captura). Só existe UMA tentativa pendente por vez: uma nova
    /// tentativa SUBSTITUI a anterior (que fica invalidada) e devolve o
    /// novo Admission ID. O chamador registra a substituição como erro
    /// de diagnóstico.
    pub fn request_admission(&mut self, window_id: &str) -> String {
        self.admission_counter += 1;
        let admission_id = new_overlay_admission_id(self.admission_counter);
        self.pending_admission = Some(PendingOverlayAdmission {
            admission_id: admission_id.clone(),
            window_id: window_id.to_string(),
            budget: None,
        });
        admission_id
    }

    /// Admission ID da tentativa pendente, quando existe.
    pub fn pending_admission_id(&self) -> Option<String> {
        self.pending_admission.as_ref().map(|p| p.admission_id.clone())
    }

    /// Consome a tentativa pendente quando o id confere (Fase 09.2,
    /// §8.2): a tentativa é retirada — sucesso ou falha do início, uma
    /// tentativa é UMA tentativa, nunca reutilizada. `None` quando não
    /// há tentativa pendente com esse id (desconhecida, cancelada ou
    /// consumida).
    pub fn take_pending_admission(&mut self, admission_id: &str) -> Option<PendingOverlayAdmission> {
        match &self.pending_admission {
            Some(pending) if pending.admission_id == admission_id => self.pending_admission.take(),
            _ => None,
        }
    }

    /// Cancela uma tentativa de admissão pendente (Fase 09.2, §8.2): a
    /// reserva negociada para a tentativa é INVALIDADA — a concessão
    /// vinculada não pode mais ser transferida para nenhuma sessão.
    /// `false` = tentativa desconhecida ou já consumida/invalidada.
    pub fn cancel_admission(&mut self, admission_id: &str) -> bool {
        match &self.pending_admission {
            Some(pending) if pending.admission_id == admission_id => {
                self.pending_admission = None;
                true
            }
            _ => false,
        }
    }

    /// Armazena uma concessão pré-sessão vinculada a uma tentativa de
    /// admissão (Fase 09.2, §8.2 — mesmo padrão da captura, Fase 08.6,
    /// item 6). A concessão NÃO toca na sessão ativa nem no orçamento
    /// dela — fica pendente até o `start_with_admission`
    /// (transferência) ou o `cancel_admission` (invalidação).
    ///
    /// Ordenação por revisão DENTRO da tentativa (a mesma regra do
    /// item 6, no escopo da tentativa): revisão menor ou igual à última
    /// da tentativa → `Discarded`; troca de instância do backend
    /// reinicia a ordenação da tentativa. Tentativa desconhecida →
    /// `Rejected` e nada é armazenado.
    pub fn store_admission_grant(&mut self, admission_id: &str, budget: OverlayGrantBudget) -> OverlayGrantOutcome {
        let Some(pending) = self.pending_admission.as_mut() else {
            return OverlayGrantOutcome::Rejected;
        };
        if pending.admission_id != admission_id {
            return OverlayGrantOutcome::Rejected;
        }
        if let Some(previous) = &pending.budget {
            let same_backend = previous.identity.backend_session_id == budget.identity.backend_session_id;
            if same_backend {
                if let (Some(prev_rev), Some(new_rev)) =
                    (previous.identity.budget_revision, budget.identity.budget_revision)
                {
                    if new_rev <= prev_rev {
                        return OverlayGrantOutcome::Discarded;
                    }
                }
            }
        }
        pending.budget = Some(budget);
        OverlayGrantOutcome::Applied
    }

    /// Aplica uma concessão vinculada à sessão ativa (Fase 09.2, §8.2).
    /// A validação de identidade completa (backend + vínculo com a
    /// sessão) é feita pelo manager, que conhece a sessão ativa; aqui
    /// só vale a ordenação por revisão: dentro da mesma instância do
    /// backend, revisão menor que a vigente → `Discarded`; troca de
    /// instância do backend aceita a concessão nova e reinicia a
    /// ordenação.
    pub fn apply_grant(&mut self, budget: OverlayGrantBudget) -> OverlayGrantOutcome {
        let same_backend = self.grant_identity.backend_session_id == budget.identity.backend_session_id
            && budget.identity.backend_session_id.is_some();
        if same_backend {
            if let (Some(prev_rev), Some(new_rev)) =
                (self.grant_identity.budget_revision, budget.identity.budget_revision)
            {
                if new_rev < prev_rev {
                    return OverlayGrantOutcome::Discarded;
                }
            }
        }
        self.set_granted_budget(budget.ram_bytes, budget.vram_bytes);
        self.grant_identity = budget.identity;
        self.grant_state = OverlayGrantState::Negotiated;
        self.registration.grant_state = self.grant_state.as_str().to_string();
        OverlayGrantOutcome::Applied
    }

    /// Aplica o fallback local explícito (Fase 09.2, §7.2/§9.1): o teto
    /// de referência (100 MiB) passa a valer como limite operacional,
    /// marcado como `LocalFallback` — nunca como concessão negociada.
    /// Uma concessão negociada vigente NUNCA é substituída por um
    /// fallback (um fallback atrasado não pode rebaixar um grant real):
    /// nesse caso devolve `Discarded` e nada muda.
    pub fn apply_local_fallback(&mut self) -> OverlayGrantOutcome {
        if self.grant_state == OverlayGrantState::Negotiated {
            return OverlayGrantOutcome::Discarded;
        }
        self.registration.granted_ram_bytes = Some(MAX_OVERLAY_RAM_BYTES);
        self.registration.granted_vram_bytes = None;
        self.grant_identity = OverlayGrantIdentity::default();
        self.grant_state = OverlayGrantState::LocalFallback;
        self.registration.grant_state = self.grant_state.as_str().to_string();
        OverlayGrantOutcome::Applied
    }

    /// Estado da concessão conhecida (diagnóstico / admissão).
    pub fn grant_state(&self) -> OverlayGrantState {
        self.grant_state
    }

    /// Identidade da concessão vigente (diagnóstico / ordenação).
    pub fn grant_identity(&self) -> &OverlayGrantIdentity {
        &self.grant_identity
    }

    /// Reserva estimada antes da criação da janela (§17).
    pub fn reserve(&mut self) {
        self.state = OverlayConsumerState::Active;
        self.registration.state = "active".to_string();
        self.reserved = true;
    }

    /// Admissão REAL antes da criação (§9.1, Fase 09.2): a janela só é
    /// criada quando há uma concessão CONHECIDA (negociada ou fallback
    /// local explícito) que cobre a estimativa (50 MiB). Concessão
    /// conhecida e insuficiente → recusada (`ResourceExhausted`, §20).
    /// Concessão DESCONHECIDA → recusada: para um componente opcional
    /// P3, a regra preferencial é NÃO criar uma nova janela sem
    /// orçamento confiável — o teto de referência (100 MiB) só vale
    /// como limite quando o fallback local foi declarado explicitamente
    /// (`apply_local_fallback`), nunca como presunção silenciosa.
    /// O estado da concessão é distinguível no diagnóstico
    /// (`grant_state`: UNKNOWN / NEGOTIATED / LOCAL_FALLBACK).
    pub fn try_reserve(&mut self) -> OverlayResult<()> {
        if self.grant_state == OverlayGrantState::Unknown {
            return Err(OverlayError::new(
                crate::overlay::overlay_errors::OverlayErrorKind::ResourceExhausted,
                "Orçamento do overlay desconhecido: nenhuma concessão negociada nem fallback local declarado — criação recusada sem orçamento confiável.".to_string(),
            ));
        }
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
    /// Exige concessão CONHECIDA (Fase 09.2, §9.1): sem concessão,
    /// o teto de referência não conta como cobertura.
    pub fn budget_sufficient(&self) -> bool {
        self.grant_state != OverlayGrantState::Unknown
            && self.operational_ram_limit() >= ESTIMATED_OVERLAY_RAM_BYTES
    }

    /// Concessão informada pelo canal de estado de recursos (§17):
    /// a RAM concedida passa a ser o limite operacional. `None` =
    /// concessão desconhecida (nunca zero). Setter de baixo nível,
    /// usado por `apply_grant`/`apply_local_fallback` — o caminho de
    /// produção é `OverlayManager::set_granted_budget`, que valida a
    /// identidade completa antes de aplicar.
    pub fn set_granted_budget(&mut self, ram_bytes: Option<u64>, vram_bytes: Option<u64>) {
        self.registration.granted_ram_bytes = ram_bytes;
        self.registration.granted_vram_bytes = vram_bytes;
    }

    /// Limite operacional de RAM: concessão conhecida, senão o teto de
    /// referência (§25). Só é usado como limite quando `grant_state`
    /// não é `Unknown` — `try_reserve` recusa a criação sem concessão
    /// conhecida antes de consultar este valor.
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

    fn grant(ram_mb: u64, revision: u64) -> OverlayGrantBudget {
        OverlayGrantBudget {
            ram_bytes: Some(ram_mb * 1024 * 1024),
            vram_bytes: None,
            identity: OverlayGrantIdentity {
                backend_session_id: Some("backend-1".to_string()),
                budget_revision: Some(revision),
                admission_id: None,
                session_id: Some("ovl-1".to_string()),
                session_generation: Some(1),
            },
            local_fallback: false,
        }
    }

    #[test]
    fn insufficient_known_grant_refuses_reservation() {
        // §9.2 / §20: concedidos 40 MiB < estimados 50 MiB → recusa.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.apply_grant(grant(40, 1)), OverlayGrantOutcome::Applied);
        let err = ctrl.try_reserve().expect_err("40 MiB não cobre 50 MiB");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::ResourceExhausted);
        assert!(!ctrl.reserved, "sem reserva sem orçamento");
    }

    #[test]
    fn sufficient_known_grant_reserves_and_old_grant_is_discarded() {
        // §20: a concessão antiga (insuficiente) é substituída pela
        // nova — só a vigente vale para a tentativa.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.apply_grant(grant(40, 1)), OverlayGrantOutcome::Applied);
        assert!(ctrl.try_reserve().is_err());
        assert_eq!(ctrl.apply_grant(grant(80, 2)), OverlayGrantOutcome::Applied);
        assert!(ctrl.try_reserve().is_ok());
        assert!(ctrl.reserved);
        assert_eq!(ctrl.operational_ram_limit(), 80 * 1024 * 1024);
    }

    #[test]
    fn unknown_grant_refuses_reservation() {
        // Fase 09.2 (§9.1): sem concessão conhecida, a criação é
        // RECUSADA — para um componente opcional P3, não se cria janela
        // sem orçamento confiável; o teto de referência só vale quando
        // o fallback local foi declarado explicitamente.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.grant_state(), OverlayGrantState::Unknown);
        let err = ctrl.try_reserve().expect_err("sem concessão, sem criação");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::ResourceExhausted);
        assert!(!ctrl.reserved);
    }

    #[test]
    fn explicit_local_fallback_reserves_with_reference_cap() {
        // Fallback local EXPLÍCITO (backend indisponível): o teto de
        // referência (100 MiB) cobre a estimativa e a reserva acontece
        // — marcada como LOCAL_FALLBACK, nunca como concessão real.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.apply_local_fallback(), OverlayGrantOutcome::Applied);
        assert_eq!(ctrl.grant_state(), OverlayGrantState::LocalFallback);
        assert_eq!(ctrl.registration.grant_state, "LOCAL_FALLBACK");
        assert!(ctrl.try_reserve().is_ok());
        assert!(ctrl.reserved);
    }

    #[test]
    fn local_fallback_never_downgrades_negotiated_grant() {
        // Um fallback atrasado não pode rebaixar uma concessão real.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.apply_grant(grant(80, 1)), OverlayGrantOutcome::Applied);
        assert_eq!(ctrl.apply_local_fallback(), OverlayGrantOutcome::Discarded);
        assert_eq!(ctrl.grant_state(), OverlayGrantState::Negotiated);
        assert_eq!(ctrl.operational_ram_limit(), 80 * 1024 * 1024);
    }

    #[test]
    fn stale_revision_is_discarded_and_new_backend_restarts_ordering() {
        // Mesma instância do backend: revisão menor → Discarded, nada
        // muda. Nova instância: a concessão nova é aceita e a ordenação
        // reinicia.
        let mut ctrl = OverlayResourceController::new();
        assert_eq!(ctrl.apply_grant(grant(80, 5)), OverlayGrantOutcome::Applied);
        assert_eq!(ctrl.apply_grant(grant(90, 3)), OverlayGrantOutcome::Discarded);
        assert_eq!(ctrl.operational_ram_limit(), 80 * 1024 * 1024);
        let mut fresh = grant(50, 1);
        fresh.identity.backend_session_id = Some("backend-2".to_string());
        assert_eq!(ctrl.apply_grant(fresh), OverlayGrantOutcome::Applied);
        assert_eq!(ctrl.operational_ram_limit(), 50 * 1024 * 1024);
    }

    #[test]
    fn admission_is_single_use_and_cancel_invalidates_it() {
        // Uma tentativa é UMA tentativa: consumo e cancelamento
        // invalidam; tentativa desconhecida não pode armazenar grant.
        let mut ctrl = OverlayResourceController::new();
        let admission = ctrl.request_admission("win-1");
        assert_eq!(ctrl.pending_admission_id().as_deref(), Some(admission.as_str()));
        assert_eq!(
            ctrl.store_admission_grant("ovl-adm-desconhecido", grant(50, 1)),
            OverlayGrantOutcome::Rejected
        );
        assert_eq!(ctrl.store_admission_grant(&admission, grant(50, 1)), OverlayGrantOutcome::Applied);
        let taken = ctrl.take_pending_admission(&admission).expect("tentativa pendente");
        assert_eq!(taken.window_id, "win-1");
        assert!(taken.budget.is_some());
        assert!(ctrl.take_pending_admission(&admission).is_none());
        let second = ctrl.request_admission("win-1");
        assert!(ctrl.cancel_admission(&second));
        assert!(!ctrl.cancel_admission(&second));
        assert!(ctrl.pending_admission_id().is_none());
    }

    #[test]
    fn admission_grant_revision_orders_within_attempt() {
        // Dentro da tentativa: revisão menor ou igual → Discarded;
        // troca de instância do backend reinicia a ordenação.
        let mut ctrl = OverlayResourceController::new();
        let admission = ctrl.request_admission("win-1");
        assert_eq!(ctrl.store_admission_grant(&admission, grant(50, 2)), OverlayGrantOutcome::Applied);
        assert_eq!(ctrl.store_admission_grant(&admission, grant(60, 2)), OverlayGrantOutcome::Discarded);
        assert_eq!(ctrl.store_admission_grant(&admission, grant(60, 1)), OverlayGrantOutcome::Discarded);
        let mut fresh = grant(60, 1);
        fresh.identity.backend_session_id = Some("backend-2".to_string());
        assert_eq!(ctrl.store_admission_grant(&admission, fresh), OverlayGrantOutcome::Applied);
    }
}
