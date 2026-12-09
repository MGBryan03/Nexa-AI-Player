#![allow(dead_code)]
//! Overlay e interface flutuante inteligente — Fase 09.
//!
//! O Rust é o responsável pela janela flutuante nativa (Tauri 2
//! multiwindow), pela geometria/DPI, pela máquina de estados independente,
//! pela agregação de snapshots autorizados e pelo ciclo de vida da sessão.
//! O overlay NÃO reconstrói os motores existentes (Window Manager,
//! Capture Manager, Resource Management Engine, Hardware Manager): consome
//! snapshots e eventos autorizados deles. Nenhum pixel trafega pelo
//! overlay — sem `latest_frame_for_consumer`, Frame Buffer ou Vision
//! Manager (desabilitado por padrão e não tocado aqui). Nenhum controle de
//! mouse/teclado externo, automação, injeção ou leitura de memória externa
//! (§23).
//!
//! O frontend consome os comandos IPC tipados (`overlay_*`, em
//! `main.rs`) e os eventos `overlay://*`; a janela overlay não herda as
//! permissões da janela principal (capability própria
//! `capabilities/overlay.json`).

pub mod overlay_config;
pub mod overlay_ipc_adapter;
pub mod overlay_data;
pub mod overlay_errors;
pub mod overlay_events;
pub mod overlay_layout;
pub mod overlay_manager;
pub mod overlay_position;
pub mod overlay_resource;
pub mod overlay_scheduler;
pub mod overlay_state;
pub mod overlay_types;
pub mod overlay_validator;
pub mod overlay_window;

pub use overlay_manager::{OverlayManager, OverlayShutdownState};
pub use overlay_types::{
    OverlayAuthorizationIdentity, OverlayCapabilities, OverlayConfig, OverlayDiagnostics, OverlayEventKind,
    OverlayEventPayload, OverlayGeometry, OverlayMode, OverlayPosition,
    OverlaySession, OverlaySnapshot, OverlaySourceEvent, OverlayState, OverlayStatus,
};
