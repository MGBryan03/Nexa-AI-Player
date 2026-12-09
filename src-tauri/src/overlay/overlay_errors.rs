//! Erros estruturados do Overlay — Fase 09 (§19).
//!
//! No mesmo padrão de `capture::capture_errors` e
//! `windows::window_errors`: nenhuma falha vaza como pânico ou valor
//! genérico para o frontend; cada erro carrega um tipo (`kind`)
//! serializável e uma mensagem legível.

use serde::Serialize;
use std::fmt;

/// Tipo do erro (serializado para o frontend via `NativeError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayErrorKind {
    /// Plataforma sem suporte (overlay exige o desktop no Windows).
    UnsupportedPlatform,
    /// Overlay sem autorização explícita / origem autorizada (§10).
    Unauthorized,
    /// Origem inválida: janela não selecionada, minimizada, encerrada ou
    /// com identidade alterada (§10.1).
    InvalidSource,
    /// Operação inválida para o estado atual da sessão (§9).
    InvalidState,
    /// Falha ao criar a janela flutuante — limpeza completa (§24, §26).
    WindowCreationFailed,
    /// Falha ao destruir/ocultar a janela flutuante.
    WindowFailed,
    /// Nenhuma sessão ativa.
    SessionNotFound,
    /// Já existe uma sessão ativa (dois starts → uma única sessão, §24).
    AlreadyActive,
    /// Orçamento de recursos insuficiente para a sessão (§26).
    ResourceExhausted,
    /// Parâmetro de comando inválido (campo/limite, §19).
    InvalidArgument,
    /// Erro interno do manager (ex.: bloqueio indisponível).
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayError {
    pub kind: OverlayErrorKind,
    pub message: String,
}

pub type OverlayResult<T> = Result<T, OverlayError>;

impl OverlayError {
    pub fn new(kind: OverlayErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn unsupported_platform() -> Self {
        Self::new(
            OverlayErrorKind::UnsupportedPlatform,
            "Overlay exige o aplicativo desktop no Windows.",
        )
    }

    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::Unauthorized, detail)
    }

    pub fn invalid_source(detail: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::InvalidSource, detail)
    }

    pub fn invalid_state(detail: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::InvalidState, detail)
    }

    pub fn window_creation_failed(detail: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::WindowCreationFailed, detail)
    }

    pub fn window_failed(detail: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::WindowFailed, detail)
    }

    pub fn session_not_found() -> Self {
        Self::new(OverlayErrorKind::SessionNotFound, "Nenhuma sessão de overlay ativa.")
    }

    pub fn already_active(session_id: &str) -> Self {
        Self::new(
            OverlayErrorKind::AlreadyActive,
            format!("Já existe uma sessão de overlay ativa ({session_id})."),
        )
    }

    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::InvalidArgument, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(OverlayErrorKind::Internal, message)
    }
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{:?}] {}", self.kind, self.message)
    }
}

impl std::error::Error for OverlayError {}
