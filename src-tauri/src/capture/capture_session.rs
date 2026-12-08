//! Ciclo de vida das sessões de captura — Fase 08 (item 11).
//!
//! Cada sessão tem identificador único, geração, motivo das transições,
//! horário de inicialização e origem autorizada. A máquina de estados é
//! validada por `can_transition`: não há atalho `IDLE → CAPTURING` nem
//! retorno `STOPPED → CAPTURING` — uma sessão encerrada nunca volta, e
//! quadros de sessões anteriores são descartados (a geração da sessão é
//! verificada em cada quadro).

use super::capture_errors::{CaptureError, CaptureResult};
use super::capture_types::{
    can_transition, format_rfc3339, CaptureConfig, CaptureState, CaptureTransition, ResourcePressure,
    SuspensionReason, MAX_EVENT_HISTORY,
};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Contador global de sessões (identificadores únicos).
static SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Contador global de tentativas de admissão (identificadores únicos).
static ADMISSION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Gera um identificador único de sessão (`cap-<millis>-<contador>`).
pub fn new_session_id() -> String {
    let millis = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let counter = SESSION_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("cap-{millis}-{counter}")
}

/// Gera um identificador único de tentativa de admissão
/// (`adm-<millis>-<contador>`, Fase 08.5, item 7).
///
/// O Admission ID identifica UMA tentativa de captura, antes de existir
/// sessão — a concessão pré-sessão é vinculada a ele. O Rust gera o id
/// com o MESMO padrão dos ids de sessão (milissegundos + contador
/// atômico), para que uma única fonte produza identificadores únicos
/// sem depender de entrada do frontend. O frontend também gera o seu
/// próprio Admission ID na negociação que ele conduz
/// (`crypto.randomUUID`): o manager ACEITA ids externos — o registro
/// pendente é chaveado pela string do id, nunca pela origem dele — e
/// `request_admission` existe para o fluxo conduzido pelo Rust (e para
/// os testes). Um id aceito de fora nunca é re-gerado nem substituído.
pub fn new_admission_id() -> String {
    let millis = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let counter = ADMISSION_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("adm-{millis}-{counter}")
}

/// Estado de uma sessão de captura.
#[derive(Debug)]
pub struct CaptureSession {
    pub session_id: String,
    pub generation: u64,
    pub window_id: String,
    pub window_title: Option<String>,
    pub state: CaptureState,
    pub started_at: SystemTime,
    pub config_effective: CaptureConfig,
    pub source_revision: u64,
    /// Pausa solicitada pelo usuário (item 16): nunca anulada
    /// automaticamente pelo controlador de recursos.
    pub manual_paused: bool,
    /// Motivos de suspensão ativos (Fase 08.1, item 6): uma sessão pode
    /// ter vários motivos simultâneos; a retomada só ocorre quando
    /// NENHUM motivo permanece. Substitui o antigo booleano
    /// `auto_suspended`, que permitia que o tick retomasse a captura
    /// mesmo sob pressão crítica.
    pub suspension_reasons: HashSet<SuspensionReason>,
    pub resource_state: ResourcePressure,
    /// Próxima sequência de quadro (monotônica por sessão, item 12).
    pub next_sequence: u64,
    pub history: VecDeque<CaptureTransition>,
}

impl CaptureSession {
    pub fn new(
        window_id: String,
        window_title: Option<String>,
        generation: u64,
        config_effective: CaptureConfig,
        source_revision: u64,
    ) -> Self {
        Self {
            session_id: new_session_id(),
            generation,
            window_id,
            window_title,
            state: CaptureState::Idle,
            started_at: SystemTime::now(),
            config_effective,
            source_revision,
            manual_paused: false,
            suspension_reasons: HashSet::new(),
            resource_state: ResourcePressure::Normal,
            next_sequence: 1,
            history: VecDeque::new(),
        }
    }

    /// Transição validada: registra o motivo e o horário. Devolve a
    /// transição aplicada (`None` quando não houve mudança de estado).
    pub fn transition(
        &mut self,
        to: CaptureState,
        reason: &str,
        revision: u64,
    ) -> CaptureResult<Option<CaptureTransition>> {
        if to == self.state {
            return Ok(None);
        }
        if !can_transition(self.state, to) {
            return Err(CaptureError::invalid_state(format!(
                "transição inválida de {:?} para {:?} (sessão {}).",
                self.state, to, self.session_id
            )));
        }
        let transition = CaptureTransition {
            from: Some(self.state),
            to,
            reason: reason.to_string(),
            at: format_rfc3339(SystemTime::now()),
            session_id: Some(self.session_id.clone()),
            revision,
        };
        self.state = to;
        self.history.push_back(transition.clone());
        while self.history.len() > MAX_EVENT_HISTORY {
            self.history.pop_front();
        }
        Ok(Some(transition))
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self.state, CaptureState::Stopped | CaptureState::Error)
    }

    /// Registra um motivo de suspensão (Fase 08.1, item 6).
    pub fn add_suspension(&mut self, reason: SuspensionReason) {
        self.suspension_reasons.insert(reason);
    }

    /// Libera um motivo de suspensão. A pausa manual é liberada aqui
    /// junto com `manual_paused = false` (o chamador mantém os dois
    /// sincronizados).
    pub fn clear_suspension(&mut self, reason: SuspensionReason) {
        self.suspension_reasons.remove(&reason);
    }

    /// Há algum motivo de suspensão ativo.
    pub fn has_suspensions(&self) -> bool {
        !self.suspension_reasons.is_empty()
    }

    /// Um motivo específico está ativo.
    pub fn has_suspension(&self, reason: SuspensionReason) -> bool {
        self.suspension_reasons.contains(&reason)
    }

    /// A sessão pode retomar a captura: nenhum motivo de suspensão e
    /// nenhuma pausa manual ativa.
    pub fn can_resume(&self) -> bool {
        !self.has_suspensions() && !self.manual_paused
    }

    /// Próxima sequência monotônica de quadro (item 12).
    pub fn take_sequence(&mut self) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        sequence
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> CaptureSession {
        CaptureSession::new(
            "w-100-111-0".to_string(),
            Some("App".to_string()),
            1,
            CaptureConfig::default(),
            1,
        )
    }

    #[test]
    fn session_ids_are_unique() {
        let a = session();
        let b = session();
        assert_ne!(a.session_id, b.session_id);
    }

    #[test]
    fn admission_ids_are_unique() {
        // Fase 08.5 (item 7): cada tentativa de admissão tem id único.
        assert_ne!(new_admission_id(), new_admission_id());
    }

    #[test]
    fn session_lifecycle_follows_state_machine() {
        let mut session = session();
        assert!(session.transition(CaptureState::Validating, "autorização", 1).is_ok());
        assert!(session.transition(CaptureState::Initializing, "dispositivo", 2).is_ok());
        assert!(session.transition(CaptureState::Capturing, "quadros", 3).is_ok());
        assert!(session.transition(CaptureState::Paused, "pausa manual", 4).is_ok());
        assert!(session.transition(CaptureState::Capturing, "retomada autorizada", 5).is_ok());
        assert!(session.transition(CaptureState::Stopping, "encerramento", 6).is_ok());
        assert!(session.transition(CaptureState::Stopped, "recursos liberados", 7).is_ok());
        assert!(session.is_terminal());
        assert_eq!(session.history.len(), 7);
    }

    #[test]
    fn invalid_session_transition_is_rejected() {
        let mut session = session();
        assert!(session.transition(CaptureState::Capturing, "atalho", 1).is_err());
        assert_eq!(session.state, CaptureState::Idle);
    }

    #[test]
    fn sequence_is_monotonic_per_session() {
        let mut session = session();
        assert_eq!(session.take_sequence(), 1);
        assert_eq!(session.take_sequence(), 2);
        assert_eq!(session.take_sequence(), 3);
    }

    #[test]
    fn suspension_reasons_are_independent() {
        // Fase 08.1 (item 6): vários motivos simultâneos; liberar um não
        // libera os demais — a retomada exige zero motivos.
        let mut session = session();
        assert!(session.can_resume());
        session.add_suspension(SuspensionReason::CriticalPressure);
        session.add_suspension(SuspensionReason::WindowMinimized);
        assert!(!session.can_resume());
        session.clear_suspension(SuspensionReason::WindowMinimized);
        assert!(!session.can_resume());
        assert!(session.has_suspension(SuspensionReason::CriticalPressure));
        session.clear_suspension(SuspensionReason::CriticalPressure);
        assert!(session.can_resume());
        // Pausa manual também bloqueia a retomada.
        session.manual_paused = true;
        assert!(!session.can_resume());
    }
}
