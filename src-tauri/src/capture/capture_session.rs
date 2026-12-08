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
    MAX_EVENT_HISTORY,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Contador global de sessões (identificadores únicos).
static SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Gera um identificador único de sessão (`cap-<millis>-<contador>`).
pub fn new_session_id() -> String {
    let millis = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let counter = SESSION_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("cap-{millis}-{counter}")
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
    /// Suspensão automática (recurso crítico, janela minimizada, etc.).
    pub auto_suspended: bool,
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
            auto_suspended: false,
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
}
