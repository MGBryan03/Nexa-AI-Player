//! Validação de identidade — Fase 07 (item 12).
//!
//! O Windows reutiliza HWNDs depois que uma janela é destruída. Uma seleção
//! só continua válida quando HWND, PID, início do processo e geração
//! conferem. Identidade não validável invalida a seleção — nunca associa
//! silenciosamente a outra janela.

use super::window_errors::{WindowError, WindowResult};
use super::window_types::WindowIdentity;

/// Valida a identidade atual contra a identidade esperada.
///
/// `process_start_time == 0` em qualquer um dos lados significa
/// "desconhecido" e não invalida sozinho (a comparação recai sobre HWND,
/// PID e geração).
pub fn validate_identity(expected: &WindowIdentity, current: &WindowIdentity) -> WindowResult<()> {
    if expected.hwnd != current.hwnd {
        return Err(WindowError::identity_mismatch(&expected.window_id()));
    }
    if expected.pid != current.pid {
        return Err(WindowError::identity_mismatch(&expected.window_id()));
    }
    if expected.process_start_time != 0
        && current.process_start_time != 0
        && expected.process_start_time != current.process_start_time
    {
        return Err(WindowError::identity_mismatch(&expected.window_id()));
    }
    if expected.generation != current.generation {
        return Err(WindowError::identity_mismatch(&expected.window_id()));
    }
    Ok(())
}

/// Detecta reutilização de HWND: mesmo HWND, outro processo ou outra
/// geração de processo.
pub fn hwnd_reused(previous: &WindowIdentity, current: &WindowIdentity) -> bool {
    previous.hwnd == current.hwnd
        && (previous.pid != current.pid
            || (previous.process_start_time != 0
                && current.process_start_time != 0
                && previous.process_start_time != current.process_start_time)
            || previous.generation != current.generation)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(hwnd: u64, pid: u32, start: u64, gen: u32) -> WindowIdentity {
        WindowIdentity { hwnd, pid, process_start_time: start, generation: gen }
    }

    #[test]
    fn same_identity_validates() {
        assert!(validate_identity(&id(10, 20, 30, 0), &id(10, 20, 30, 0)).is_ok());
    }

    #[test]
    fn reused_hwnd_with_other_pid_is_rejected() {
        let err = validate_identity(&id(10, 20, 30, 0), &id(10, 99, 30, 0)).unwrap_err();
        assert_eq!(err.kind, super::super::window_errors::WindowErrorKind::IdentityMismatch);
    }

    #[test]
    fn restarted_process_is_rejected() {
        assert!(validate_identity(&id(10, 20, 30, 0), &id(10, 20, 77, 0)).is_err());
        assert!(hwnd_reused(&id(10, 20, 30, 0), &id(10, 20, 77, 0)));
    }

    #[test]
    fn unknown_start_time_does_not_invalidate_alone() {
        assert!(validate_identity(&id(10, 20, 0, 0), &id(10, 20, 30, 0)).is_ok());
    }
}
