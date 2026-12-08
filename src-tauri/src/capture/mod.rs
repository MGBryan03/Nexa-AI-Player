#![allow(dead_code)]
//! Motor de captura visual em tempo real — Fase 08.
//!
//! O Rust é o responsável pela infraestrutura nativa de captura: Windows
//! Graphics Capture + Direct3D 11 no Windows, provedor simulado nos testes
//! e fora do Windows. O Python não realiza segunda captura independente
//! da mesma janela. O frontend consome os comandos IPC tipados e os
//! eventos `capture://*`; nenhum quadro trafega por eventos JSON.
//!
//! Esta fase NÃO implementa reconhecimento por IA, overlay ou controle
//! automatizado de aplicativos externos (item 6).

pub mod capture_device;
pub mod capture_engine;
pub mod capture_errors;
pub mod capture_manager;
pub mod capture_session;
pub mod capture_statistics;
pub mod capture_types;
pub mod capture_validator;
pub mod capture_wgc;
pub mod frame_buffer;
pub mod frame_scheduler;
pub mod frame_transport;

pub use capture_manager::CaptureManager;
pub use capture_types::{
    AdmissionInfo, CaptureCapabilities, CaptureConfig, CaptureDiagnostics, CaptureSessionInfo,
    CaptureStatistics, CaptureStatus, ConsumerFrameIdentity, GrantOutcome, PreviewFrame, ResourceBudget,
    ResourcePressure,
};

#[cfg(test)]
mod benchmark_wgc;
