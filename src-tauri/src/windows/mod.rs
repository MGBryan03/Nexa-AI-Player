//! Gerenciamento inteligente de janelas externas no Windows — Fase 07.
//!
//! O Rust é o proprietário das operações nativas (Win32/DWM/DPI). O Python
//! não consulta o Windows; o frontend consome os comandos IPC tipados e os
//! eventos `windows://*`. Esta fase não faz captura de tela, reconhecimento
//! visual ou controle automatizado de aplicativos externos.

pub mod monitor_manager;
pub mod window_discovery;
pub mod window_errors;
pub mod window_events;
pub mod window_geometry;
pub mod window_manager;
pub mod window_registry;
pub mod window_tracker;
pub mod window_types;
pub mod window_validator;

pub use window_manager::{reconciliation_interval_for_profile, WindowManager};
pub use window_types::{
    MonitorInfo, SelectedWindowInfo, StateTransition, WindowDiagnostics, WindowEventKind,
    WindowEventPayload, WindowFilter, WindowGeometryResponse, WindowInfo, WindowListResponse,
    WindowManagerStatus, WindowSelection, WindowTrackingState, WINDOW_CONTRACT_VERSION,
};
