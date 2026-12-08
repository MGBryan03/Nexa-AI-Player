//! Validação da origem autorizada — Fase 08 (item 10).
//!
//! O Capture Manager depende diretamente do Window Manager: a captura só
//! começa sobre uma janela SELECIONADA e AUTORIZADA, com identidade
//! validada. A seleção de uma janela para acompanhamento NUNCA inicia
//! automaticamente uma captura — a autorização é uma ação explícita do
//! usuário (`capture_start` com `authorized: true`).
//!
//! A captura nunca migra silenciosamente para outra janela: qualquer
//! divergência de identidade, seleção substituída ou autorização revogada
//! encerra a sessão — nunca a reassocia.

use super::capture_errors::{CaptureError, CaptureResult};
use crate::windows::window_types::WindowTrackingState;
use crate::windows::WindowManager;

/// Origem autorizada e validada para captura.
///
/// Fase 08.1 (item 10): a autorização é vinculada à identidade COMPLETA
/// da seleção — Window ID, HWND, PID, geração da identidade e geração
/// da seleção. Se o usuário remove a seleção e seleciona novamente a
/// mesma janela (mesmo `window_id`, nova seleção), a autorização
/// anterior NÃO é restaurada automaticamente: a geração da seleção mudou
/// e a revalidação invalida a sessão.
#[derive(Debug, Clone)]
pub struct AuthorizedSource {
    pub window_id: String,
    pub hwnd: u64,
    /// PID do processo dono da janela (parte da identidade).
    pub pid: u32,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub state: WindowTrackingState,
    /// Revisão do inventário no momento da validação.
    pub revision: u64,
    /// Geração da identidade da janela no momento da autorização.
    pub identity_generation: u32,
    /// Geração da seleção no momento da autorização.
    pub selection_generation: u64,
}

/// Valida a origem para INICIAR uma captura (item 10).
///
/// Exige: uma janela selecionada no Window Manager, com o mesmo
/// `window_id` solicitado, identidade válida e estado `TRACKING`.
/// Janela minimizada, oculta ou indisponível → `InvalidSource` (suspender
/// ou indicar indisponibilidade, nunca capturar). Janela encerrada ou sem
/// seleção → `Unauthorized`.
pub fn validate_source(manager: &WindowManager, window_id: &str) -> CaptureResult<AuthorizedSource> {
    let selected = manager
        .get_selected()
        .map_err(|err| CaptureError::invalid_source(format!("não foi possível validar a origem: {err}")))?
        .ok_or_else(|| {
            CaptureError::unauthorized(
                "nenhuma janela selecionada e autorizada para captura. Selecione uma janela na página Janelas e autorize a captura explicitamente.",
            )
        })?;
    if selected.window.window_id != window_id {
        return Err(CaptureError::unauthorized(
            "a janela solicitada não é a janela selecionada e autorizada. A captura nunca migra silenciosamente para outra janela.",
        ));
    }
    let state = selected.state;
    match state {
        WindowTrackingState::Tracking => Ok(AuthorizedSource {
            window_id: selected.window.window_id.clone(),
            hwnd: selected.window.hwnd,
            pid: selected.window.identity.pid,
            title: selected.window.title.clone(),
            width: selected.window.window_bounds.width,
            height: selected.window.window_bounds.height,
            state,
            revision: selected.selection.revision,
            identity_generation: selected.window.identity.generation,
            selection_generation: manager.selection_generation(),
        }),
        WindowTrackingState::Minimized => Err(CaptureError::invalid_source(
            "janela minimizada: a captura está suspensa até a restauração.",
        )),
        WindowTrackingState::Hidden => Err(CaptureError::invalid_source(
            "janela oculta: a captura está indisponível enquanto a janela estiver oculta.",
        )),
        WindowTrackingState::Unavailable => Err(CaptureError::invalid_source(
            "janela indisponível: a superfície ou a geometria não pode ser capturada.",
        )),
        WindowTrackingState::Lost => Err(CaptureError::unauthorized(
            "a janela autorizada foi encerrada ou perdeu a identidade. Selecione e autorize novamente.",
        )),
        _ => Err(CaptureError::invalid_source(format!(
            "janela em estado {state:?}: a captura exige uma janela válida e disponível."
        ))),
    }
}

/// Resultado da revalidação contínua de uma sessão ativa (tick).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceCheck {
    /// Origem válida, com dimensões atuais.
    Ok { width: u32, height: u32, revision: u64 },
    /// Janela minimizada: suspender (não encerrar).
    Minimized,
    /// Janela oculta ou indisponível: suspender.
    Unavailable,
    /// Janela encerrada: encerrar a captura.
    Lost,
    /// Identidade alterada ou seleção substituída: invalidar a autorização.
    IdentityChanged,
    /// Nenhuma seleção (autorização revogada): interromper imediatamente.
    Revoked,
}

/// Revalida a origem de uma sessão ativa (item 10).
///
/// Usado pelo tick do Capture Manager: a identidade e a disponibilidade
/// continuam monitoradas durante toda a sessão. A comparação usa a
/// autorização armazenada na sessão (`authorization`): Window ID, HWND,
/// PID, geração da identidade e geração da seleção. Qualquer divergência
/// — inclusive remover a seleção e selecionar novamente a mesma janela —
/// invalida a autorização (`IdentityChanged`).
pub fn revalidate_source(manager: &WindowManager, authorization: &AuthorizedSource) -> SourceCheck {
    let selected = match manager.get_selected() {
        Ok(Some(selected)) => selected,
        Ok(None) => return SourceCheck::Revoked,
        Err(_) => return SourceCheck::Unavailable,
    };
    if selected.window.window_id != authorization.window_id
        || selected.window.hwnd != authorization.hwnd
        || selected.window.identity.pid != authorization.pid
        || selected.window.identity.generation != authorization.identity_generation
        || manager.selection_generation() != authorization.selection_generation
    {
        // Seleção substituída ou refeita, ou identidade alterada: a
        // sessão anterior é encerrada, nunca migrada nem reautorizada.
        return SourceCheck::IdentityChanged;
    }
    match selected.state {
        WindowTrackingState::Tracking => SourceCheck::Ok {
            width: selected.window.window_bounds.width,
            height: selected.window.window_bounds.height,
            revision: selected.selection.revision,
        },
        WindowTrackingState::Minimized => SourceCheck::Minimized,
        WindowTrackingState::Hidden | WindowTrackingState::Unavailable => SourceCheck::Unavailable,
        WindowTrackingState::Lost | WindowTrackingState::Error => SourceCheck::Lost,
        _ => SourceCheck::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::window_discovery::{MockWindowProvider, RawWindow};
    use crate::windows::window_tracker::NoopHook;
    use crate::windows::WindowManager;
    use crate::windows::monitor_manager::MockMonitorProvider;
    use std::sync::Arc;

    fn manager_with(windows: Vec<RawWindow>) -> Arc<WindowManager> {
        Arc::new(WindowManager::with_providers(
            Arc::new(MockWindowProvider::new(windows)),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ))
    }

    fn listed_ids(mgr: &WindowManager) -> Vec<String> {
        mgr.list_windows(Default::default())
            .expect("list")
            .windows
            .into_iter()
            .map(|w| w.window_id)
            .collect()
    }

    fn selected_manager() -> (Arc<WindowManager>, String) {
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let id = listed_ids(&mgr).into_iter().next().unwrap();
        mgr.select(&id).expect("select");
        (mgr, id)
    }

    #[test]
    fn capture_without_authorized_selection_is_rejected() {
        // Item 25: captura sem autorização → rejeitada.
        let mgr = manager_with(vec![RawWindow::test_window(100, 111, "App")]);
        let id = listed_ids(&mgr).into_iter().next().unwrap();
        let err = validate_source(&mgr, &id).expect_err("sem seleção, sem captura");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
    }

    #[test]
    fn capture_with_selected_window_is_authorized() {
        let (mgr, id) = selected_manager();
        let source = validate_source(&mgr, &id).expect("origem válida");
        assert_eq!(source.window_id, id);
        assert_eq!(source.hwnd, 100);
        assert_eq!((source.width, source.height), (800, 600));
    }

    #[test]
    fn capture_of_another_window_is_rejected() {
        // Item 10: a captura nunca migra silenciosamente para outra janela.
        let (mgr, _id) = selected_manager();
        let err = validate_source(&mgr, "w-200-222-0").expect_err("outra janela");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::Unauthorized);
    }

    #[test]
    fn revalidation_detects_revoked_authorization() {
        let (mgr, id) = selected_manager();
        let auth = validate_source(&mgr, &id).expect("autorização");
        assert!(matches!(revalidate_source(&mgr, &auth), SourceCheck::Ok { .. }));
        mgr.deselect().expect("deselect");
        assert_eq!(revalidate_source(&mgr, &auth), SourceCheck::Revoked);
    }

    #[test]
    fn revalidation_detects_replaced_selection() {
        let provider = Arc::new(MockWindowProvider::new(vec![
            RawWindow::test_window(100, 111, "App A"),
            RawWindow::test_window(200, 222, "App B"),
        ]));
        let mgr = Arc::new(WindowManager::with_providers(
            provider,
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let ids = listed_ids(&mgr);
        mgr.select(&ids[0]).expect("select A");
        let auth = validate_source(&mgr, &ids[0]).expect("autorização A");
        assert!(matches!(revalidate_source(&mgr, &auth), SourceCheck::Ok { .. }));
        mgr.select(&ids[1]).expect("select B");
        assert_eq!(revalidate_source(&mgr, &auth), SourceCheck::IdentityChanged);
    }

    #[test]
    fn reselecting_same_window_invalidates_previous_authorization() {
        // Fase 08.1 (item 10/17): remover a seleção e selecionar
        // novamente a MESMA janela (mesmo window_id) cria uma NOVA
        // geração de seleção — a autorização anterior não é restaurada.
        let (mgr, id) = selected_manager();
        let auth = validate_source(&mgr, &id).expect("autorização");
        assert!(matches!(revalidate_source(&mgr, &auth), SourceCheck::Ok { .. }));
        mgr.deselect().expect("deselect");
        mgr.select(&id).expect("select novamente");
        assert_eq!(revalidate_source(&mgr, &auth), SourceCheck::IdentityChanged);
        // A nova autorização (nova geração) é válida.
        let auth2 = validate_source(&mgr, &id).expect("nova autorização");
        assert!(matches!(revalidate_source(&mgr, &auth2), SourceCheck::Ok { .. }));
    }
}
