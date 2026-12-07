//! Erros do Window Manager — Fase 07.
//!
//! Erros controlados: nenhuma falha de API do Windows vaza como pânico ou
//! como valor genérico para o frontend; cada erro carrega um tipo
//! (`kind`) serializável e uma mensagem legível.

use serde::Serialize;
use std::fmt;

/// Tipo do erro (serializado para o frontend via `NativeError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowErrorKind {
    /// Plataforma sem suporte (ex.: execução fora do Windows).
    UnsupportedPlatform,
    /// HWND inválido ou janela inexistente.
    InvalidHwnd,
    /// A identidade (HWND + PID + início do processo + geração) não confere:
    /// HWND reutilizado ou processo reiniciado.
    IdentityMismatch,
    /// Janela não encontrada no inventário.
    NotFound,
    /// Parâmetro de comando inválido.
    InvalidArgument,
    /// Uma API do Windows falhou de forma controlada.
    ApiFailed,
    /// Falha ao instalar/remover o hook de eventos nativos.
    HookFailed,
    /// Operação exige uma janela sendo acompanhada.
    NotTracking,
    /// Janela já selecionada.
    AlreadySelected,
    /// Provedor nativo indisponível.
    ProviderUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowError {
    pub kind: WindowErrorKind,
    pub message: String,
}

impl WindowError {
    pub fn new(kind: WindowErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn unsupported_platform() -> Self {
        Self::new(
            WindowErrorKind::UnsupportedPlatform,
            "Gerenciamento de janelas externas exige o aplicativo desktop no Windows.",
        )
    }

    pub fn invalid_hwnd(hwnd: u64) -> Self {
        Self::new(WindowErrorKind::InvalidHwnd, format!("HWND inválido ou janela inexistente: {hwnd}."))
    }

    pub fn identity_mismatch(window_id: &str) -> Self {
        Self::new(
            WindowErrorKind::IdentityMismatch,
            format!(
                "Identidade da janela {window_id} não pôde ser validada (HWND reutilizado ou processo reiniciado). Seleção invalidada."
            ),
        )
    }

    pub fn not_found(window_id: &str) -> Self {
        Self::new(WindowErrorKind::NotFound, format!("Janela não encontrada no inventário: {window_id}."))
    }

    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(WindowErrorKind::InvalidArgument, message)
    }

    pub fn api_failed(api: &str, detail: impl Into<String>) -> Self {
        Self::new(WindowErrorKind::ApiFailed, format!("Falha controlada na API do Windows {api}: {}.", detail.into()))
    }

    pub fn hook_failed(detail: impl Into<String>) -> Self {
        Self::new(WindowErrorKind::HookFailed, format!("Falha no hook de eventos nativos: {}.", detail.into()))
    }
}

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{:?}] {}", self.kind, self.message)
    }
}

impl std::error::Error for WindowError {}

/// Resultado das operações do Window Manager.
pub type WindowResult<T> = Result<T, WindowError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_carries_kind_and_message() {
        let err = WindowError::invalid_hwnd(42);
        assert_eq!(err.kind, WindowErrorKind::InvalidHwnd);
        assert!(err.to_string().contains("42"));
    }
}
