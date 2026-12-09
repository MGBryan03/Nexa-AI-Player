//! Validação da origem e da autorização — Fase 09 (§10, §10.1).
//!
//! O overlay NUNCA confia numa origem só porque o frontend a informou:
//! a origem é lida do Window Manager (`selected_source_snapshot`, o
//! snapshot atômico da Fase 08.3) e comparada com o que o comando pediu.
//! Qualquer divergência de identidade, geração de seleção ou estado
//! invalida a sessão — nunca transfere a interface silenciosamente.

use super::overlay_errors::{OverlayError, OverlayResult};
use super::overlay_types::OverlayConfig;
use crate::windows::window_types::{AuthorizedSourceSnapshot, WindowTrackingState};

/// Origem validada, pronta para associar a uma sessão.
#[derive(Debug, Clone)]
pub struct ValidatedSource {
    pub snapshot: AuthorizedSourceSnapshot,
}

/// Valida o início de uma sessão (§10.1, §26: inicialização sem
/// autorização é rejeitada).
///
/// - `window_id` não vazio; `authorized` tem de ser `true` (ação
///   explícita do usuário — a seleção de uma janela NUNCA inicia o
///   overlay automaticamente, mesmo padrão da Fase 08);
/// - tem de existir uma origem selecionada no Window Manager, com o
///   mesmo `window_id`, identidade válida (hwnd/pid) e estado
///   `Tracking` (janela minimizada, oculta, encerrada ou perdida não
///   autoriza início);
/// - a geração da seleção do snapshot tem de ser a vigente (snapshot
///   defasado é descartado).
pub fn validate_start(
    window_id: &str,
    authorized: bool,
    source: Option<AuthorizedSourceSnapshot>,
    current_selection_generation: u64,
) -> OverlayResult<ValidatedSource> {
    if window_id.trim().is_empty() {
        return Err(OverlayError::invalid_argument("window_id não pode estar vazio."));
    }
    if !authorized {
        return Err(OverlayError::unauthorized(
            "overlay_start exige autorização explícita (authorized: true).",
        ));
    }
    let snapshot = source.ok_or_else(|| {
        OverlayError::invalid_source("Nenhuma janela selecionada/autorizada para o overlay.")
    })?;
    if snapshot.window_id != window_id {
        return Err(OverlayError::invalid_source(
            "A janela selecionada não corresponde à origem solicitada: nova associação explícita é exigida, sem transferência silenciosa.",
        ));
    }
    if snapshot.selection_generation != current_selection_generation {
        return Err(OverlayError::invalid_source(
            "Snapshot da origem defasado (geração de seleção divergente).",
        ));
    }
    if snapshot.hwnd == 0 || snapshot.pid == 0 {
        return Err(OverlayError::invalid_source("Identidade da origem inválida (hwnd/pid)."));
    }
    match snapshot.state {
        WindowTrackingState::Tracking => Ok(ValidatedSource { snapshot }),
        WindowTrackingState::Minimized => Err(OverlayError::invalid_source(
            "A janela de origem está minimizada: o overlay não pode iniciar visível.",
        )),
        WindowTrackingState::Hidden
        | WindowTrackingState::Unavailable
        | WindowTrackingState::Lost
        | WindowTrackingState::Unselected
        | WindowTrackingState::Validating
        | WindowTrackingState::Error => Err(OverlayError::invalid_source(format!(
            "A janela de origem não está disponível (estado {:?}).",
            snapshot.state
        ))),
    }
}

/// Revalida uma sessão ativa contra a origem vigente (§10.1, §13.1).
///
/// Devolve `Ok(())` quando a sessão continua válida, ou o erro que
/// explica por que ela deve ser encerrada/ocultada. A distinção importa:
/// - identidade alterada / seleção removida / janela encerrada →
///   `InvalidSource` (encerrar);
/// - minimizada → `InvalidSource` com motivo de minimização (ocultar);
/// - snapshot defasado → `InvalidSource` (revalidar depois, sem mostrar
///   dados de outra origem).
///
/// Fase 09.1 (§13): a geração da seleção do snapshot tem de ser
/// EXATAMENTE a geração autorizada da sessão. A condição anterior só
/// rejeitava quando o snapshot divergia da sessão E da seleção vigente
/// ao mesmo tempo — uma nova geração (8) era aceita só por coincidir
/// com a seleção atual (8), mesmo divergindo da autorizada (7). Agora
/// qualquer divergência da autorizada rejeita. A identidade do processo
/// (`process_start_time`) também é conferida: PID reutilizado por outro
/// processo não confirma a mesma janela.
pub fn revalidate_session_source(
    session_window_id: &str,
    session_selection_generation: u64,
    session_process_start_time: u64,
    source: Option<AuthorizedSourceSnapshot>,
) -> OverlayResult<ValidatedSource> {
    let snapshot = source.ok_or_else(|| {
        OverlayError::invalid_source("Seleção removida: o overlay associado é encerrado.")
    })?;
    if snapshot.window_id != session_window_id {
        return Err(OverlayError::invalid_source(
            "Nova janela selecionada: a sessão atual não é transferida; exige-se nova associação explícita.",
        ));
    }
    // A geração autorizada é a ÚNICA válida: a geração vigente da
    // seleção não legitima um snapshot de outra geração (§13.1) — por
    // isso a geração vigente nem é parâmetro desta função.
    if snapshot.selection_generation != session_selection_generation {
        return Err(OverlayError::invalid_source(
            "Geração de seleção divergente: a origem da sessão não é mais a vigente.",
        ));
    }
    if snapshot.process_start_time != session_process_start_time {
        return Err(OverlayError::invalid_source(
            "Identidade do processo alterada (PID reutilizado): a origem da sessão não é mais a mesma.",
        ));
    }
    match snapshot.state {
        WindowTrackingState::Tracking => Ok(ValidatedSource { snapshot }),
        WindowTrackingState::Minimized => Err(OverlayError::invalid_source(
            "Janela de origem minimizada: ocultar o overlay.",
        )),
        _ => Err(OverlayError::invalid_source(format!(
            "Janela de origem indisponível (estado {:?}): encerrar o overlay.",
            snapshot.state
        ))),
    }
}

/// A captura vinculada à sessão continua sendo a vigente (§13.2).
///
/// Só vale para sessões `CaptureBound`: a captura atual tem de ter o
/// mesmo identificador E a mesma geração da vinculada. Sessão de
/// diagnóstico (`None`) nunca "corresponde" a uma captura — ela não
/// adota capturas posteriores.
pub fn capture_binding_matches(
    session_capture_id: Option<&str>,
    session_capture_generation: Option<u64>,
    current_capture_id: Option<&str>,
    current_capture_generation: Option<u64>,
) -> bool {
    match (session_capture_id, current_capture_id) {
        (Some(bound), Some(current)) => {
            bound == current && session_capture_generation == current_capture_generation
        }
        _ => false,
    }
}

/// Verifica se um evento pertence à sessão vigente (§10.1, §26).
/// Eventos de sessão anterior (id ou geração divergentes) são
/// descartados — nunca reaparecem uma janela de sessão encerrada.
pub fn event_belongs_to_session(
    event_session_id: Option<&str>,
    event_generation: Option<u64>,
    session_id: &str,
    session_generation: u64,
) -> bool {
    match (event_session_id, event_generation) {
        (Some(id), Some(gen)) => id == session_id && gen == session_generation,
        (Some(id), None) => id == session_id,
        (None, Some(gen)) => gen == session_generation,
        (None, None) => false,
    }
}

/// Valida uma configuração solicitada (§15, §19, §26).
pub fn validate_config(config: &OverlayConfig) -> OverlayResult<()> {
    config.validate().map_err(OverlayError::invalid_argument)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::window_types::AuthorizedSourceSnapshot;

    fn source(window_id: &str, state: WindowTrackingState, generation: u64) -> AuthorizedSourceSnapshot {
        AuthorizedSourceSnapshot {
            window_id: window_id.to_string(),
            hwnd: 1234,
            pid: 5678,
            process_start_time: 1,
            title: "Janela de teste".to_string(),
            class_name: "Test".to_string(),
            process_name: Some("test.exe".to_string()),
            x: 100,
            y: 80,
            client_x: 100,
            client_y: 80,
            width: 800,
            height: 600,
            client_width: 800,
            client_height: 600,
            focused: true,
            state,
            revision: 1,
            identity_generation: 1,
            selection_generation: generation,
            monitor_id: Some("DISPLAY1".to_string()),
            dpi: 96,
        }
    }

    #[test]
    fn start_without_authorization_is_rejected() {
        let err = validate_start("w1", false, Some(source("w1", WindowTrackingState::Tracking, 1)), 1)
            .expect_err("sem authorized:true o início deve ser rejeitado");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::Unauthorized);
    }

    #[test]
    fn start_without_selected_source_is_rejected() {
        let err = validate_start("w1", true, None, 1).expect_err("sem origem selecionada");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::InvalidSource);
    }

    #[test]
    fn start_with_minimized_source_is_rejected() {
        let err = validate_start(
            "w1",
            true,
            Some(source("w1", WindowTrackingState::Minimized, 1)),
            1,
        )
        .expect_err("origem minimizada não autoriza início");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::InvalidSource);
    }

    #[test]
    fn start_with_wrong_window_is_rejected_not_transferred() {
        let err = validate_start(
            "w2",
            true,
            Some(source("w1", WindowTrackingState::Tracking, 1)),
            1,
        )
        .expect_err("origem divergente não transfere autorização");
        assert!(err.message.contains("não é transferida") || err.message.contains("transfer"));
    }

    #[test]
    fn new_selection_generation_invalidates_previous_authorization() {
        // §13 / §20: simulação da especificação — geração autorizada 7,
        // snapshot 8, seleção vigente 8: REJEITA. A coincidência com a
        // seleção vigente não legitima uma geração diferente da
        // autorizada.
        let err = revalidate_session_source(
            "w1",
            7,
            1,
            Some(source("w1", WindowTrackingState::Tracking, 8)),
        )
        .expect_err("geração 8 não é a autorizada (7)");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::InvalidSource);
    }

    #[test]
    fn matching_authorized_generation_is_accepted() {
        let ok = revalidate_session_source(
            "w1",
            7,
            1,
            Some(source("w1", WindowTrackingState::Tracking, 7)),
        );
        assert!(ok.is_ok(), "geração autorizada (7) continua válida");
    }

    #[test]
    fn process_start_time_mismatch_is_rejected() {
        // PID reutilizado por outro processo: a janela não é a mesma.
        let mut snap = source("w1", WindowTrackingState::Tracking, 1);
        snap.process_start_time = 999;
        let err = revalidate_session_source("w1", 1, 1, Some(snap))
            .expect_err("process_start_time divergente");
        assert_eq!(err.kind, crate::overlay::overlay_errors::OverlayErrorKind::InvalidSource);
    }

    #[test]
    fn capture_binding_requires_same_id_and_generation() {
        assert!(capture_binding_matches(
            Some("cap-1"),
            Some(2),
            Some("cap-1"),
            Some(2)
        ));
        assert!(!capture_binding_matches(
            Some("cap-1"),
            Some(2),
            Some("cap-1"),
            Some(3)
        ));
        assert!(!capture_binding_matches(
            Some("cap-1"),
            Some(2),
            Some("cap-2"),
            Some(2)
        ));
        // Sessão de diagnóstico nunca corresponde a uma captura.
        assert!(!capture_binding_matches(None, None, Some("cap-1"), Some(1)));
        assert!(!capture_binding_matches(Some("cap-1"), Some(1), None, None));
    }

    #[test]
    fn stale_event_from_previous_session_is_discarded() {
        assert!(!event_belongs_to_session(Some("ovl-old"), Some(1), "ovl-new", 2));
        assert!(!event_belongs_to_session(Some("ovl-new"), Some(1), "ovl-new", 2));
        assert!(event_belongs_to_session(Some("ovl-new"), Some(2), "ovl-new", 2));
        assert!(!event_belongs_to_session(None, None, "ovl-new", 2));
    }
}
