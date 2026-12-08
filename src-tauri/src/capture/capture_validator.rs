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
use crate::windows::window_types::{AuthorizedSourceSnapshot, WindowTrackingState};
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
    /// Horário de criação do processo dono (parte da identidade: PID
    /// reutilizado por outro processo não confirma a mesma janela).
    pub process_start_time: u64,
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

impl AuthorizedSource {
    /// Constrói a autorização a partir de um snapshot atômico
    /// (Fase 08.3, item 8): todos os campos vêm da MESMA leitura.
    pub fn from_snapshot(snapshot: &AuthorizedSourceSnapshot) -> Self {
        Self {
            window_id: snapshot.window_id.clone(),
            hwnd: snapshot.hwnd,
            pid: snapshot.pid,
            process_start_time: snapshot.process_start_time,
            title: snapshot.title.clone(),
            width: snapshot.width,
            height: snapshot.height,
            state: snapshot.state,
            revision: snapshot.revision,
            identity_generation: snapshot.identity_generation,
            selection_generation: snapshot.selection_generation,
        }
    }
}

/// Compara uma autorização com um snapshot ATÔMICO atual (Fase 08.3,
/// item 8): identidade completa (janela, HWND, PID, horário de criação
/// do processo, geração da identidade) E geração da seleção. Qualquer
/// divergência — inclusive remover a seleção e selecionar novamente a
/// mesma janela — invalida a autorização.
pub fn snapshot_matches(authorization: &AuthorizedSource, snapshot: &AuthorizedSourceSnapshot) -> bool {
    snapshot.window_id == authorization.window_id
        && snapshot.hwnd == authorization.hwnd
        && snapshot.pid == authorization.pid
        && snapshot.process_start_time == authorization.process_start_time
        && snapshot.identity_generation == authorization.identity_generation
        && snapshot.selection_generation == authorization.selection_generation
}

/// Valida a origem para INICIAR uma captura (item 10).
///
/// Fase 08.3 (item 8): UMA única consulta atômica
/// (`selected_source_snapshot`) — identidade, geração da seleção,
/// estado, geometria e revisão vêm do MESMO snapshot. Não há mais duas
/// consultas separadas (`get_selected` + `selection_generation`) com
/// uma troca de seleção podendo se intercalar entre elas.
///
/// Exige: uma janela selecionada no Window Manager, com o mesmo
/// `window_id` solicitado, identidade válida e estado `TRACKING`.
/// Janela minimizada, oculta ou indisponível → `InvalidSource` (suspender
/// ou indicar indisponibilidade, nunca capturar). Janela encerrada ou sem
/// seleção → `Unauthorized`.
pub fn validate_source(manager: &WindowManager, window_id: &str) -> CaptureResult<AuthorizedSource> {
    let snapshot = manager
        .selected_source_snapshot()
        .map_err(|err| CaptureError::invalid_source(format!("não foi possível validar a origem: {err}")))?
        .ok_or_else(|| {
            CaptureError::unauthorized(
                "nenhuma janela selecionada e autorizada para captura. Selecione uma janela na página Janelas e autorize a captura explicitamente.",
            )
        })?;
    if snapshot.window_id != window_id {
        return Err(CaptureError::unauthorized(
            "a janela solicitada não é a janela selecionada e autorizada. A captura nunca migra silenciosamente para outra janela.",
        ));
    }
    let state = snapshot.state;
    match state {
        WindowTrackingState::Tracking => Ok(AuthorizedSource::from_snapshot(&snapshot)),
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
/// Fase 08.3 (item 8): UMA única consulta atômica
/// (`selected_source_snapshot`) — a comparação usa a autorização
/// armazenada na sessão (`authorization`): Window ID, HWND, PID,
/// horário de criação do processo, geração da identidade e geração da
/// seleção. Qualquer divergência — inclusive remover a seleção e
/// selecionar novamente a mesma janela — invalida a autorização
/// (`IdentityChanged`).
pub fn revalidate_source(manager: &WindowManager, authorization: &AuthorizedSource) -> SourceCheck {
    let snapshot = match manager.selected_source_snapshot() {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return SourceCheck::Revoked,
        Err(_) => return SourceCheck::Unavailable,
    };
    check_snapshot(authorization, &snapshot)
}

/// Revalida a origem com consulta NATIVA FRESCA (Fase 08.5, item 9):
/// o Window Manager relê a janela selecionada no Windows
/// (`revalidate_selected_native` — `read_window` por HWND + atualização
/// do inventário) ANTES de comparar com a autorização armazenada. O
/// snapshot interno pode estar defasado — janela encerrada ou processo
/// recriado depois da última descoberta, sem que o inventário saiba —
/// e só a releitura nativa detecta isso antes de criar a sessão
/// gráfica. Identidade nativa alterada → `IdentityChanged` (captura
/// rejeitada); janela encerrada → `Lost`; sem seleção → `Revoked`.
pub fn revalidate_source_native(manager: &WindowManager, authorization: &AuthorizedSource) -> SourceCheck {
    let snapshot = match manager.revalidate_selected_native() {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return SourceCheck::Revoked,
        Err(_) => return SourceCheck::Unavailable,
    };
    check_snapshot(authorization, &snapshot)
}

/// Compara uma autorização com um snapshot atual (nativo ou interno) e
/// classifica o resultado (Fase 08.3, item 8): identidade completa +
/// geração da seleção + estado.
fn check_snapshot(authorization: &AuthorizedSource, snapshot: &AuthorizedSourceSnapshot) -> SourceCheck {
    if !snapshot_matches(authorization, snapshot) {
        // Seleção substituída ou refeita, ou identidade alterada: a
        // sessão anterior é encerrada, nunca migrada nem reautorizada.
        return SourceCheck::IdentityChanged;
    }
    match snapshot.state {
        WindowTrackingState::Tracking => SourceCheck::Ok {
            width: snapshot.width,
            height: snapshot.height,
            revision: snapshot.revision,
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

    #[test]
    fn snapshot_matches_detects_each_identity_field() {
        // Fase 08.3 (item 8/15): a comparação do snapshot é por campo —
        // qualquer divergência de identidade ou geração invalida a
        // autorização (cenário do PDF: janela A lida com a geração da
        // seleção nova nunca forma um snapshot consistente).
        let (mgr, id) = selected_manager();
        let auth = validate_source(&mgr, &id).expect("autorização");
        // O snapshot carrega o horário de criação do processo (identidade).
        assert_eq!(auth.process_start_time, 1_000_000);
        let snapshot = mgr.selected_source_snapshot().expect("snapshot").expect("snapshot");
        assert!(snapshot_matches(&auth, &snapshot));
        let mut changed = snapshot.clone();
        changed.selection_generation += 1;
        assert!(!snapshot_matches(&auth, &changed));
        let mut changed = snapshot.clone();
        changed.identity_generation += 1;
        assert!(!snapshot_matches(&auth, &changed));
        let mut changed = snapshot.clone();
        changed.process_start_time += 1;
        assert!(!snapshot_matches(&auth, &changed));
        let mut changed = snapshot.clone();
        changed.pid += 1;
        assert!(!snapshot_matches(&auth, &changed));
        let mut changed = snapshot.clone();
        changed.hwnd += 1;
        assert!(!snapshot_matches(&auth, &changed));
        // Geometria e revisão NÃO fazem parte da identidade: mudam sem
        // invalidar a autorização (o redimensionamento é tratado à parte).
        let mut changed = snapshot.clone();
        changed.width += 100;
        changed.revision += 1;
        assert!(snapshot_matches(&auth, &changed));
    }

    #[test]
    fn selection_change_during_validation_invalidates_authorization() {
        // Fase 08.3 (item 8/15): troca de seleção durante a validação →
        // autorização invalidada. O snapshot lido ANTES da troca não
        // casa com o snapshot lido DEPOIS dela: janela antiga + geração
        // nova nunca validam juntas.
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
        let auth_a = validate_source(&mgr, &ids[0]).expect("autorização A");
        let snap_a = mgr.selected_source_snapshot().expect("snapshot").expect("snapshot A");
        assert!(snapshot_matches(&auth_a, &snap_a));
        // A seleção muda "durante a validação": o snapshot antigo não
        // casa com o estado atual, e a revalidação invalida a sessão.
        mgr.select(&ids[1]).expect("select B");
        let snap_b = mgr.selected_source_snapshot().expect("snapshot").expect("snapshot B");
        assert!(!snapshot_matches(&auth_a, &snap_b));
        assert_eq!(revalidate_source(&mgr, &auth_a), SourceCheck::IdentityChanged);
        // A autorização da seleção atual é válida e consistente.
        let auth_b = validate_source(&mgr, &ids[1]).expect("autorização B");
        assert!(snapshot_matches(&auth_b, &snap_b));
        assert!(matches!(revalidate_source(&mgr, &auth_b), SourceCheck::Ok { .. }));
    }

    #[test]
    fn native_revalidation_detects_window_closed_after_selection() {
        // Fase 08.5 (item 9): a janela some no Windows depois da
        // seleção, sem nova descoberta — o snapshot interno ainda a
        // conhece, mas a releitura nativa detecta o encerramento antes
        // de criar a sessão gráfica.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = listed_ids(&mgr).into_iter().next().unwrap();
        mgr.select(&id).expect("select");
        let auth = validate_source(&mgr, &id).expect("autorização");
        assert!(matches!(revalidate_source(&mgr, &auth), SourceCheck::Ok { .. }));
        provider.set_windows(vec![]);
        // Sem descoberta, o snapshot interno ainda conhece a janela...
        assert!(matches!(revalidate_source(&mgr, &auth), SourceCheck::Ok { .. }));
        // ...mas a revalidação nativa detecta o encerramento.
        assert_eq!(revalidate_source_native(&mgr, &auth), SourceCheck::Revoked);
    }

    #[test]
    fn native_revalidation_detects_recreated_process() {
        // Fase 08.5 (item 9): processo recriado com o mesmo HWND (PID
        // diferente, outro horário de criação) depois da seleção — a
        // releitura nativa detecta a identidade alterada.
        let provider = Arc::new(MockWindowProvider::new(vec![RawWindow::test_window(100, 111, "App")]));
        let mgr = Arc::new(WindowManager::with_providers(
            provider.clone(),
            Box::new(MockMonitorProvider::dual_different_dpi()),
            Box::new(NoopHook),
        ));
        let id = listed_ids(&mgr).into_iter().next().unwrap();
        mgr.select(&id).expect("select");
        let auth = validate_source(&mgr, &id).expect("autorização");
        let mut recreated = RawWindow::test_window(100, 222, "App");
        recreated.process_start_time = 2_000_000;
        provider.set_windows(vec![recreated]);
        assert_eq!(revalidate_source_native(&mgr, &auth), SourceCheck::Revoked);
    }
}
