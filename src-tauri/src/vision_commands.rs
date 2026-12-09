//! Comandos IPC do Vision Manager experimental (Fase 08.4, item 10).
//!
//! Contrato de ativação: `vision_start` (ação explícita do usuário na
//! interface) é o ÚNICO caminho que ativa o processamento visual. Os
//! demais comandos apenas operam sobre um manager já ativado (ou
//! devolvem erro/estado inativo) — nunca iniciam o consumo de quadros
//! por si sós. O manager nasce desabilitado e o worker de fundo
//! permanece inerte até a ativação (ver `VisionManager`).
use crate::capture::capture_types::ConsumerFrameIdentity;
use crate::storage::{ErrorCode, NativeError, NativeResult};
use crate::vision::{
    VisionConfig, VisionDiagnostics, VisionError, VisionFrameResult, VisionManager,
    VisionResourceBudget, VisionStatus,
};
use crate::{check_main, ready, Ack, Runtime};
use serde::Serialize;
use std::sync::Arc;
use tauri::{State, WebviewWindow};

#[derive(Serialize)]
pub struct VisionConfigBundle {
    pub requested: VisionConfig,
    pub effective: VisionConfig,
}

fn vision_error(err: VisionError) -> NativeError {
    let code = match err.code {
        "INVALID_ARGUMENT" => ErrorCode::InvalidArgument,
        "INVALID_STATE" | "RESOURCE_BUDGET_EXCEEDED" => ErrorCode::InvalidArgument,
        _ => ErrorCode::Io,
    };
    NativeError { code, message: err.message }
}

#[tauri::command]
pub fn vision_get_status(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_status())
}

#[tauri::command]
pub fn vision_start(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
    config: Option<VisionConfig>,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.start(config).map_err(vision_error)
}

#[tauri::command]
pub fn vision_stop(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.stop().map_err(vision_error)
}

#[tauri::command]
pub fn vision_pause(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.pause().map_err(vision_error)
}

#[tauri::command]
pub fn vision_resume(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.resume().map_err(vision_error)
}

#[tauri::command]
pub fn vision_get_config(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionConfigBundle> {
    check_main(&window)?;
    ready(&runtime)?;
    let (requested, effective) = manager.get_config();
    Ok(VisionConfigBundle { requested, effective })
}

#[tauri::command]
pub fn vision_update_config(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
    config: VisionConfig,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.update_config(config).map_err(vision_error)
}

#[tauri::command]
pub fn vision_get_latest_detections(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<Option<VisionFrameResult>> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_latest_detections())
}

/// Identidade de autorização VIGENTE da captura (item 7.2 da
/// auditoria da Fase 08.6): o snapshot leve de
/// `CaptureManager::consumer_frame_identity()`, sem clonar quadros.
/// O frontend revalida a identidade CARREGADA por cada evento visual
/// (`vision://detections-updated`) contra esta identidade antes de
/// aceitá-lo — eventos em trânsito cuja captura deixou de ser válida
/// são descartados na entrega. `None` sem sessão ativa, sem quadro
/// retido, ou com a autorização vigente revogada; a ausência já
/// significa "não autorizado". Comando só de LEITURA: nunca ativa o
/// Vision Manager nem consome quadros.
#[tauri::command]
pub fn vision_get_capture_identity(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<Option<ConsumerFrameIdentity>> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.current_capture_identity())
}

#[tauri::command]
pub fn vision_get_diagnostics(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
) -> NativeResult<VisionDiagnostics> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_diagnostics())
}

#[tauri::command]
pub fn vision_report_backend_unavailable(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
    unavailable: bool,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.report_backend_unavailable(unavailable).map_err(vision_error)?;
    Ok(Ack { ok: true })
}

#[tauri::command]
pub fn vision_apply_resource_state(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
    state: String,
) -> NativeResult<VisionStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    let pressure = crate::capture::ResourcePressure::from_operational_state(state.trim())
        .ok_or_else(|| NativeError::invalid("Estado operacional invalido."))?;
    manager.apply_resource_state(pressure).map_err(vision_error)
}

#[tauri::command]
pub fn vision_set_resource_budget(
    window: WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<VisionManager>>,
    ram_bytes: Option<u64>,
    vram_bytes: Option<u64>,
    max_inference_fps: Option<u32>,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    let budget = VisionResourceBudget { ram_bytes, vram_bytes, max_inference_fps };
    manager.set_granted_budget(budget).map_err(vision_error)?;
    Ok(Ack { ok: true })
}