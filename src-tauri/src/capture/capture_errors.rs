//! Erros do Capture Manager — Fase 08.
//!
//! Erros controlados, no mesmo padrão de `windows::window_errors`: nenhuma
//! falha de API do Windows ou do provedor vaza como pânico ou valor
//! genérico para o frontend; cada erro carrega um tipo (`kind`)
//! serializável e uma mensagem legível. Falhas de dispositivo gráfico,
//! de inicialização e de quadro inválido são erros controlados — nunca
//! sessões abandonadas (item 25).

use serde::Serialize;
use std::fmt;

/// Tipo do erro (serializado para o frontend via `NativeError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureErrorKind {
    /// Plataforma sem suporte (ex.: execução fora do Windows).
    UnsupportedPlatform,
    /// Captura sem autorização explícita do usuário (item 10).
    Unauthorized,
    /// Origem inválida: janela não selecionada, minimizada, encerrada ou
    /// com identidade alterada (item 10).
    InvalidSource,
    /// Operação inválida para o estado atual da sessão (item 11).
    InvalidState,
    /// Falha do dispositivo gráfico (D3D11/WGC) — erro controlado (item 25).
    DeviceFailed,
    /// Falha durante a inicialização: recursos liberados, sem sessão
    /// abandonada (item 25).
    InitializationFailed,
    /// Quadro com formato inválido — descartado, não propagado (item 25).
    InvalidFrame,
    /// Falha do frame pool do provedor sem dispositivo removido
    /// (Fase 08.3, item 12): ausência temporária de quadro NÃO é este
    /// erro — é `Ok(None)`; `PoolError` é uma falha real do pool, que
    /// exige diagnóstico, recuperação limitada ou encerramento
    /// controlado, nunca silêncio.
    PoolError,
    /// Nenhuma sessão ativa.
    SessionNotFound,
    /// Já existe uma sessão ativa (item 25: inicializações simultâneas →
    /// uma única sessão ativa).
    AlreadyActive,
    /// Orçamento de recursos excedido (memória, buffers).
    ResourceExhausted,
    /// Provedor de captura indisponível.
    ProviderUnavailable,
    /// Parâmetro de comando inválido.
    InvalidArgument,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureError {
    pub kind: CaptureErrorKind,
    pub message: String,
}

impl CaptureError {
    pub fn new(kind: CaptureErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn unsupported_platform() -> Self {
        Self::new(
            CaptureErrorKind::UnsupportedPlatform,
            "Captura visual exige o aplicativo desktop no Windows (Windows Graphics Capture).",
        )
    }

    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::Unauthorized, detail)
    }

    pub fn invalid_source(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::InvalidSource, detail)
    }

    pub fn invalid_state(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::InvalidState, detail)
    }

    pub fn device_failed(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::DeviceFailed, detail)
    }

    pub fn initialization_failed(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::InitializationFailed, detail)
    }

    pub fn invalid_frame(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::InvalidFrame, detail)
    }

    pub fn pool_error(detail: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::PoolError, detail)
    }

    pub fn session_not_found() -> Self {
        Self::new(CaptureErrorKind::SessionNotFound, "Nenhuma sessão de captura ativa.")
    }

    pub fn already_active(session_id: &str) -> Self {
        Self::new(
            CaptureErrorKind::AlreadyActive,
            format!("Já existe uma sessão de captura ativa ({session_id}). Encerre-a antes de iniciar outra."),
        )
    }

    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(CaptureErrorKind::InvalidArgument, message)
    }
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{:?}] {}", self.kind, self.message)
    }
}

impl std::error::Error for CaptureError {}

/// Resultado das operações de captura.
pub type CaptureResult<T> = Result<T, CaptureError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_carries_kind_and_message() {
        let err = CaptureError::already_active("cap-1");
        assert_eq!(err.kind, CaptureErrorKind::AlreadyActive);
        assert!(err.to_string().contains("cap-1"));
    }
}
