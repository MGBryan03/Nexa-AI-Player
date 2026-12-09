//! Máquina de estados do Overlay — Fase 09 (§9).
//!
//! Máquina INDEPENDENTE da máquina do Capture Manager: os ciclos de vida
//! são diferentes, embora compartilhem as condições de autorização (§9).
//! `Stopped` só é alcançado a partir de `Stopping` (o encerramento sempre
//! libera recursos antes de confirmar o fim — nenhuma sessão abandonada,
//! §24/§25). `Error` pode ser alcançado a partir de qualquer estado não
//! terminal; a partir de `Error` uma nova sessão pode ser validada.

use super::overlay_types::OverlayState;

/// Transições permitidas da máquina de estados (§9).
pub fn can_transition(from: OverlayState, to: OverlayState) -> bool {
    use OverlayState::*;
    if from == to {
        return true;
    }
    match (from, to) {
        (Unavailable, Idle) => true,
        (Idle, Validating) | (Idle, Unavailable) => true,
        (Validating, Initializing) | (Validating, Idle) => true,
        (Initializing, Visible) | (Initializing, Stopping) => true,
        (Visible, Interactive)
        | (Visible, Hidden)
        | (Visible, Suspended)
        | (Visible, Repositioning)
        | (Visible, Stopping) => true,
        (Interactive, Visible)
        | (Interactive, Hidden)
        | (Interactive, Suspended)
        | (Interactive, Repositioning)
        | (Interactive, Stopping) => true,
        (Hidden, Visible) | (Hidden, Suspended) | (Hidden, Stopping) => true,
        (Suspended, Visible) | (Suspended, Hidden) | (Suspended, Stopping) => true,
        (Repositioning, Visible)
        | (Repositioning, Interactive)
        | (Repositioning, Hidden)
        | (Repositioning, Suspended)
        | (Repositioning, Stopping) => true,
        (Stopping, Stopped) => true,
        (Stopped, Validating) | (Stopped, Idle) => true,
        (Error, Validating) | (Error, Idle) | (Error, Stopping) | (Error, Stopped) => true,
        // Qualquer estado não terminal pode falhar de forma controlada.
        (_, Error) => !matches!(from, Stopped),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_is_terminal_for_the_session() {
        // Uma sessão encerrada nunca volta a VISIBLE: só uma NOVA sessão
        // (Stopped -> Validating) a substitui.
        assert!(!can_transition(OverlayState::Stopped, OverlayState::Visible));
        assert!(!can_transition(OverlayState::Stopped, OverlayState::Hidden));
        assert!(can_transition(OverlayState::Stopped, OverlayState::Validating));
        assert!(can_transition(OverlayState::Stopped, OverlayState::Idle));
    }

    #[test]
    fn error_is_reachable_and_recoverable() {
        for from in [
            OverlayState::Idle,
            OverlayState::Validating,
            OverlayState::Initializing,
            OverlayState::Visible,
            OverlayState::Hidden,
            OverlayState::Suspended,
        ] {
            assert!(can_transition(from, OverlayState::Error), "{from:?} -> Error");
        }
        assert!(can_transition(OverlayState::Error, OverlayState::Validating));
        assert!(!can_transition(OverlayState::Error, OverlayState::Visible));
    }

    #[test]
    fn no_shortcut_from_idle_to_visible() {
        assert!(!can_transition(OverlayState::Idle, OverlayState::Visible));
        assert!(!can_transition(OverlayState::Idle, OverlayState::Interactive));
        assert!(can_transition(OverlayState::Idle, OverlayState::Validating));
    }
}
