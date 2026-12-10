#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod backend_bridge;
mod benchmark_export;
use crate::storage::ErrorCode;
use backend_bridge::{BackendBridge, BackendBridgeSnapshot, BackendLogEntry, ConnectionState};
mod capture;
mod overlay;
mod storage;
mod vision;
mod vision_commands;
mod windows;
use serde::Serialize;
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex}, time::Instant};
use tauri::{Manager, State};
use storage::{DiskStorage, NativeError, NativeResult, WindowPreferences};

struct Runtime { disk: Mutex<DiskStorage>, started: Instant, stopping: Mutex<bool>, shutdown_outcome: Mutex<Option<AppShutdownOutcome>> }

/// Resultado final observável do encerramento do aplicativo
/// (Fase 08.5, item 10): distingue encerramento LIMPO de encerramento
/// FORÇADO. Só `Clean` significa encerramento confirmado da captura.
/// `ForcedCaptureTimeout` = a segunda tentativa de encerramento da
/// captura também retornou `STOP_TIMEOUT` — o aplicativo encerrou de
/// forma controlada, mas SEM confirmação limpa; o handle e o
/// diagnóstico do Capture Manager continuam acompanhados por ele (nunca
/// descartados por `main.rs`) e o fato fica registrado no log de ciclo
/// de vida (`shutdown_forced_capture_timeout`). `CaptureFailed` =
/// encerramento da captura falhou (`STOP_FAILED`). Registrado em
/// `Runtime` no caminho de saída e exposto pelo comando
/// `app_shutdown_outcome` (diagnóstico); `None` = nenhum encerramento
/// registrado neste processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AppShutdownOutcome {
    Clean,
    ForcedCaptureTimeout,
    CaptureFailed,
}

/// Classifica o resultado do encerramento da captura após as (no
/// máximo duas) tentativas permitidas: só `Stopped` é limpo.
/// `StopTimeout` persistente e `StopFailed` são encerramento
/// forçado/não confirmado — nunca limpo por omissão. Os demais estados
/// (`Running`/`StopRequested`/`Stopping`) não ocorrem após
/// `shutdown()` e, se ocorressem, também não seriam confirmação.
fn classify_capture_shutdown(state: crate::capture::capture_manager::ShutdownState) -> AppShutdownOutcome {
    use crate::capture::capture_manager::ShutdownState;
    match state {
        ShutdownState::Stopped => AppShutdownOutcome::Clean,
        ShutdownState::StopTimeout => AppShutdownOutcome::ForcedCaptureTimeout,
        ShutdownState::StopFailed => AppShutdownOutcome::CaptureFailed,
        ShutdownState::Running | ShutdownState::StopRequested | ShutdownState::Stopping => {
            AppShutdownOutcome::ForcedCaptureTimeout
        }
    }
}
#[derive(Serialize)] struct Ack { ok: bool }
fn lock_error() -> NativeError { NativeError::io("Estado do aplicativo indisponível.") }
fn check_main(window: &tauri::WebviewWindow) -> NativeResult<()> {
    if window.label() != "main" { return Err(NativeError::invalid("Comando permitido somente na janela principal.")); }
    Ok(())
}
fn ready(runtime: &Runtime) -> NativeResult<()> {
    if *runtime.stopping.lock().map_err(|_| lock_error())? { return Err(NativeError { code: storage::ErrorCode::ShuttingDown, message: "Aplicação em encerramento.".into() }); }
    Ok(())
}
fn os_version() -> Option<String> {
    #[cfg(windows)] {
        use winreg::{enums::{HKEY_LOCAL_MACHINE, KEY_READ}, RegKey};
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", KEY_READ).ok()?;
        let build: String = key.get_value("CurrentBuildNumber").ok()?;
        let display: String = key.get_value("DisplayVersion").unwrap_or_default();
        let revision: u32 = key.get_value("UBR").ok()?;
        Some(format!("{} · build {}.{}", display, build, revision))
    }
    #[cfg(not(windows))] { None }
}
#[tauri::command]
fn desktop_diagnostics(window: tauri::WebviewWindow, app: tauri::AppHandle, runtime: State<'_, Runtime>, bridge: State<'_, BackendBridge>) -> NativeResult<Value> {
    check_main(&window)?; ready(&runtime)?;
    let disk = runtime.disk.lock().map_err(|_| lock_error())?;
    let p = disk.window_preferences()?;
    let mut dirs = vec![("Configurações",disk.data.join("configurations")),("Logs",disk.log.clone()),("Cache",disk.cache.clone())];
    for (name, folder) in [("Modelos","models"),("Datasets","datasets"),("Sessões de treinamento","training-sessions"),("Resultados de simulação","simulation-results")] { dirs.push((name,disk.data.join(folder))); }
    let directories: Vec<Value> = dirs.iter().map(|(name,path)| json!({"name":name,"path":path.to_string_lossy(),"accessible": storage::reject_link(path).is_ok() && std::fs::read_dir(path).is_ok()})).collect();
    let directories_ok = directories.iter().all(|d| d["accessible"] == true);
    let bridge_snap = bridge.snapshot();
    let backend_connected = bridge_snap.state == ConnectionState::Connected;
    let proc_detail = match bridge_snap.managed_pid {
        Some(pid) if backend_connected => format!("PID desktop {} e backend Python local ativo (PID {}).", std::process::id(), pid),
        Some(pid) => format!("PID desktop {} (backend PID {} em transição/reconexão).", std::process::id(), pid),
        None => format!("PID desktop {} (backend Python aguardando inicialização).", std::process::id()),
    };
    Ok(json!({
        "version":app.package_info().version.to_string(), "environment":"tauri", "mode":if cfg!(debug_assertions) {"development"} else {"production"},
        "os":std::env::consts::OS, "osVersion":os_version(), "architecture":std::env::consts::ARCH,
        "dataDirectory":disk.data.to_string_lossy(), "process":{"pid":std::process::id(),"uptimeSeconds":runtime.started.elapsed().as_secs()}, "state":"ready",
        "rememberWindow":p.remember, "directories":directories,
        "services":{"diagnostics":true,"storage":true,"windowManagement":true,"nativeCapture":true,"hardwareMonitoring":backend_connected,"pythonBackend":backend_connected,"vision":true,"simulation":false,"agents":false},
        "checks":[{"name":"Diretórios locais","ok":directories_ok,"detail":if directories_ok {"Diretórios acessíveis no perfil do usuário."} else {"Um ou mais diretórios não estão acessíveis."}},
        {"name":"Registros JSON","ok":disk.read_all().is_ok(),"detail":"Leitura e validação dos registros próprios do aplicativo."},
        {"name":"Processo próprio","ok":true,"detail":proc_detail}]
    }))
}
#[tauri::command]
fn storage_read_all(window: tauri::WebviewWindow, runtime: State<'_, Runtime>) -> NativeResult<Value> {
    check_main(&window)?; ready(&runtime)?; runtime.disk.lock().map_err(|_| lock_error())?.read_all()
}
#[tauri::command]
fn storage_write(window: tauri::WebviewWindow, runtime: State<'_, Runtime>, key: String, value: Value) -> NativeResult<Ack> {
    check_main(&window)?; ready(&runtime)?;
    runtime.disk.lock().map_err(|_| lock_error())?.write(&key, value)?; Ok(Ack{ok:true})
}
#[tauri::command]
fn set_window_preferences(window: tauri::WebviewWindow, runtime: State<'_, Runtime>, remember: bool) -> NativeResult<Ack> {
    check_main(&window)?; ready(&runtime)?;
    let disk = runtime.disk.lock().map_err(|_| lock_error())?;
    let mut p = disk.window_preferences()?; p.remember = remember; disk.save_window(&p)?; Ok(Ack{ok:true})
}
fn save_geometry(window: &tauri::Window, runtime: &Runtime) -> NativeResult<()> {
    let disk = runtime.disk.lock().map_err(|_| lock_error())?;
    let mut p = disk.window_preferences()?;
    if !p.remember || window.is_maximized().unwrap_or(false) || window.is_minimized().unwrap_or(false) { return Ok(()); }
    let scale = window.scale_factor().map_err(|_| NativeError::io("Escala DPI indisponível."))?;
    let size = window.inner_size().map_err(|_| NativeError::io("Tamanho da janela indisponível."))?.to_logical::<f64>(scale);
    let position = window.outer_position().map_err(|_| NativeError::io("Posição da janela indisponível."))?;
    p.width = Some(size.width.max(900.0)); p.height = Some(size.height.max(650.0)); p.x = Some(position.x); p.y = Some(position.y);
    disk.save_window(&p)
}
#[tauri::command]
fn window_action(window: tauri::WebviewWindow, runtime: State<'_, Runtime>, action: String) -> NativeResult<Ack> {
    check_main(&window)?; ready(&runtime)?;
    let result = match action.as_str() {
        "minimize" => window.minimize(), "maximize" => window.maximize(), "restore" => window.unmaximize().and_then(|_| window.unminimize()),
        "close" => {
            let disk = runtime.disk.lock().map_err(|_| lock_error())?;
            let mut preferences = disk.window_preferences()?;
            if preferences.remember && !window.is_maximized().unwrap_or(false) && !window.is_minimized().unwrap_or(false) {
                let scale = window.scale_factor().map_err(|_| NativeError::io("Escala DPI indisponível."))?;
                let size = window.inner_size().map_err(|_| NativeError::io("Tamanho da janela indisponível."))?.to_logical::<f64>(scale);
                let position = window.outer_position().map_err(|_| NativeError::io("Posição da janela indisponível."))?;
                preferences.width = Some(size.width.max(900.0)); preferences.height = Some(size.height.max(650.0));
                preferences.x = Some(position.x); preferences.y = Some(position.y);
                disk.save_window(&preferences)?;
            }
            disk.event("close_requested")?;
            drop(disk);
            // Destroy after frontend has drained acknowledged writes, bypassing its close-request listener.
            window.destroy()
        },
        _ => return Err(NativeError::invalid("Ação de janela não permitida.")),
    };
    result.map_err(|_| NativeError::io("Não foi possível alterar a janela principal."))?;
    Ok(Ack{ok:true})
}
fn restore_geometry(window: &tauri::WebviewWindow, p: &WindowPreferences) -> Result<(), Box<dyn std::error::Error>> {
    if !p.remember { return Ok(()); }
    if let (Some(w),Some(h)) = (p.width,p.height) {
        let monitor = window.current_monitor()?.or(window.primary_monitor()?);
        let (max_w,max_h) = monitor.map(|m| (m.size().width as f64 / m.scale_factor(),m.size().height as f64 / m.scale_factor())).unwrap_or((1440.0,900.0));
        window.set_size(tauri::LogicalSize::new(w.min(max_w).max(900.0),h.min(max_h).max(650.0)))?;
    }
    if let (Some(x),Some(y)) = (p.x,p.y) {
        // Recover off-screen windows after a monitor is disconnected.
        let visible = window.available_monitors()?.iter().any(|m| { let pos=m.position(); let size=m.size(); (x as i64) >= pos.x as i64 && (y as i64) >= pos.y as i64 && (x as i64)+100 < pos.x as i64 + size.width as i64 && (y as i64)+100 < pos.y as i64 + size.height as i64 });
        if visible { window.set_position(tauri::PhysicalPosition::new(x,y))?; } else { window.center()?; }
    }
    Ok(())
}

#[tauri::command]
fn app_shutdown_outcome(runtime: State<'_, Runtime>) -> Option<AppShutdownOutcome> {
    runtime.shutdown_outcome.lock().ok().and_then(|g| *g)
}

#[tauri::command]
fn backend_status(bridge: tauri::State<'_, BackendBridge>) -> BackendBridgeSnapshot {
    bridge.snapshot()
}

#[tauri::command]
async fn backend_start(app: tauri::AppHandle, bridge: tauri::State<'_, BackendBridge>) -> Result<BackendBridgeSnapshot, NativeError> {
    bridge.start_managed(Some(app)).await.map_err(|issue| NativeError {
        code: ErrorCode::Io,
        message: format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
    })
}

#[tauri::command]
async fn backend_stop(app: tauri::AppHandle, bridge: tauri::State<'_, BackendBridge>) -> Result<BackendBridgeSnapshot, NativeError> {
    Ok(bridge.stop_managed(Some(app)).await)
}

#[tauri::command]
async fn backend_restart(app: tauri::AppHandle, bridge: tauri::State<'_, BackendBridge>) -> Result<BackendBridgeSnapshot, NativeError> {
    bridge.restart_managed(Some(app)).await.map_err(|issue| NativeError {
        code: ErrorCode::Io,
        message: format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
    })
}

#[tauri::command]
async fn backend_post(endpoint: String, body: Option<serde_json::Value>, bridge: tauri::State<'_, BackendBridge>) -> Result<serde_json::Value, NativeError> {
    bridge.fetch_authenticated_post(&endpoint, body).await.map_err(|issue| NativeError {
        code: ErrorCode::Io,
        message: format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
    })
}
#[tauri::command]
async fn backend_fetch(endpoint: String, bridge: tauri::State<'_, BackendBridge>) -> Result<serde_json::Value, NativeError> {
    bridge.fetch_authenticated_get(&endpoint).await.map_err(|issue| NativeError {
        code: ErrorCode::Io,
        message: format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
    })
}

#[tauri::command]
async fn backend_refresh_hardware(bridge: tauri::State<'_, BackendBridge>) -> Result<serde_json::Value, NativeError> {
    let info = bridge.refresh_hardware_inventory().await.map_err(|issue| NativeError {
        code: ErrorCode::Io,
        message: format!("[{}] {}: {}", issue.code, issue.title, issue.detail),
    })?;
    serde_json::to_value(info).map_err(|e| NativeError::io(&format!("Falha ao serializar inventario de hardware: {e}")))
}

#[tauri::command]
fn backend_logs(limit: Option<usize>, bridge: tauri::State<'_, BackendBridge>) -> Vec<BackendLogEntry> {
    bridge.recent_logs(limit.unwrap_or(150))
}

// ---------------------------------------------------------------------------
// Fase 07 — Gerenciamento de janelas externas (Windows).
//
// Nove comandos tipados, restritos à janela principal (`check_main`) e com
// validação de parâmetros e respostas. Não existe comando genérico que
// execute funções arbitrárias da API do Windows.
// ---------------------------------------------------------------------------

/// Converte um erro controlado do Window Manager em `NativeError`.
fn window_error(err: crate::windows::window_errors::WindowError) -> NativeError {
    use crate::windows::window_errors::WindowErrorKind;
    match err.kind {
        WindowErrorKind::InvalidArgument
        | WindowErrorKind::InvalidHwnd
        | WindowErrorKind::IdentityMismatch
        | WindowErrorKind::NotFound
        | WindowErrorKind::NotTracking
        | WindowErrorKind::AlreadySelected => NativeError::invalid(&err.message),
        _ => NativeError::io(&err.message),
    }
}

#[tauri::command]
fn window_list(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
    filter: Option<crate::windows::WindowFilter>,
) -> NativeResult<crate::windows::WindowListResponse> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.list_windows(filter.unwrap_or_default()).map_err(window_error)
}

#[tauri::command]
fn window_select(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
    window_id: String,
) -> NativeResult<crate::windows::SelectedWindowInfo> {
    check_main(&window)?;
    ready(&runtime)?;
    if window_id.trim().is_empty() {
        return Err(NativeError::invalid("Identificador da janela não pode estar vazio."));
    }
    manager.select(&window_id).map_err(window_error)
}

#[tauri::command]
fn window_deselect(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.deselect().map_err(window_error)?;
    Ok(Ack { ok: true })
}

#[tauri::command]
fn window_get_selected(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
) -> NativeResult<Option<crate::windows::SelectedWindowInfo>> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.get_selected().map_err(window_error)
}

#[tauri::command]
fn window_refresh(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
    profile: Option<String>,
    suspend_optional_discovery: Option<bool>,
) -> NativeResult<crate::windows::WindowListResponse> {
    check_main(&window)?;
    ready(&runtime)?;
    manager
        .refresh(profile, suspend_optional_discovery)
        .map_err(window_error)
}

#[tauri::command]
fn window_get_geometry(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
    window_id: String,
) -> NativeResult<crate::windows::WindowGeometryResponse> {
    check_main(&window)?;
    ready(&runtime)?;
    if window_id.trim().is_empty() {
        return Err(NativeError::invalid("Identificador da janela não pode estar vazio."));
    }
    manager.get_geometry(&window_id).map_err(window_error)
}

#[tauri::command]
fn window_get_monitors(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
) -> NativeResult<Vec<crate::windows::MonitorInfo>> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.get_monitors().map_err(window_error)
}

#[tauri::command]
fn window_get_status(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
) -> NativeResult<crate::windows::WindowManagerStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.status())
}

#[tauri::command]
fn window_get_diagnostics(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::windows::WindowManager>>,
) -> NativeResult<crate::windows::WindowDiagnostics> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.diagnostics())
}

// ---------------------------------------------------------------------------
// Fase 08 — Motor de captura visual em tempo real (Windows Graphics
// Capture + Direct3D 11).
//
// Doze comandos tipados, restritos à janela principal (`check_main`) e com
// validação de parâmetros e respostas. A seleção de uma janela NUNCA
// inicia captura automaticamente: `capture_start` exige `authorized:
// true` (ação explícita do usuário). Nenhum quadro trafega por eventos
// JSON — a prévia é binária, limitada e sob demanda
// (`capture_get_preview_frame` retorna `tauri::ipc::Response` com
// `[u32 LE tamanho-do-metadata][metadata JSON][pixels BGRA8]`).
// Fase 08.1: +2 comandos (`capture_note_preview_presented`,
// `capture_report_backend_unavailable`) — 14 comandos de captura.
// Fase 08.3: +1 comando (`capture_set_resource_budget`, item 10) e
// `capture_note_preview_presented` com identificação completa da
// confirmação (item 13) — 15 comandos de captura.
// Fase 08.4: +1 comando (`capture_estimate_session_cost`, item 7.1),
// `capture_note_preview_presented` com identificação OBRIGATÓRIA
// (item 13) e `capture_set_resource_budget` com identidade da sessão
// (item 7.2) — 16 comandos de captura.
// Fase 08.6: +2 comandos (`capture_request_admission` e
// `capture_cancel_admission`, item 6), `capture_start` com
// `admission_id` (roteia para `start_with_admission`) e identidade
// completa obrigatória nas concessões — 18 comandos de captura.
// Auditoria Fase 08.6 (item 7.1): `capture_start` sem Admission ID
// válido é REJEITADO (não existe mais início de produção pelo caminho
// simplificado sem admissão — ele é exclusivo de testes/benchmark).
// ---------------------------------------------------------------------------

/// Converte um erro controlado do Capture Manager em `NativeError`.
fn capture_error(err: crate::capture::capture_errors::CaptureError) -> NativeError {
    use crate::capture::capture_errors::CaptureErrorKind;
    match err.kind {
        CaptureErrorKind::InvalidArgument
        | CaptureErrorKind::Unauthorized
        | CaptureErrorKind::InvalidSource
        | CaptureErrorKind::InvalidState
        | CaptureErrorKind::SessionNotFound
        | CaptureErrorKind::AlreadyActive => NativeError::invalid(&err.message),
        _ => NativeError::io(&err.message),
    }
}

#[tauri::command]
fn capture_get_capabilities(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureCapabilities> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.capabilities())
}

#[tauri::command]
fn capture_start(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    window_id: String,
    _config: Option<crate::capture::CaptureConfig>,
    authorized: bool,
    admission_id: Option<String>,
) -> NativeResult<crate::capture::CaptureSessionInfo> {
    check_main(&window)?;
    ready(&runtime)?;
    if window_id.trim().is_empty() {
        return Err(NativeError::invalid("Identificador da janela não pode estar vazio."));
    }
    // Auditoria Fase 08.6 (item 7.1): o caminho de produção carrega o
    // Admission ID da tentativa registrada por
    // `capture_request_admission` e roteia para `start_with_admission`
    // — a concessão negociada é vinculada à tentativa exata,
    // transferida para a sessão e consumida definitivamente. Sem
    // `admission_id` (ausente ou vazio), o início de produção é
    // REJEITADO aqui, antes de qualquer sessão: não existe mais início
    // de produção sem admissão registrada. O método simplificado sem
    // Admission ID (`start_without_admission_for_tests`, em
    // `capture_manager.rs`) é exclusivo de testes e do benchmark
    // nativo e NUNCA é alcançado por este comando.
    match admission_id.as_deref() {
        Some(id) if !id.trim().is_empty() => manager
            .start_with_admission(id, &window_id, authorized)
            .map_err(capture_error),
        _ => Err(NativeError::invalid(
            "capture_start exige Admission ID válido (tentativa registrada por capture_request_admission): início de produção sem admissão registrada é rejeitado.",
        )),
    }
}

/// Registra uma tentativa única de admissão pré-sessão
/// (Fase 08.6, item 6): a negociação de orçamento acontece ANTES de
/// `capture_start` — o frontend registra a tentativa, negocia a
/// concessão (`capture_set_resource_budget` com o `admission_id`) e
/// inicia com o mesmo id (`capture_start` com `admission_id`).
#[tauri::command]
fn capture_request_admission(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    window_id: String,
    config: Option<crate::capture::CaptureConfig>,
    authorized: bool,
) -> NativeResult<crate::capture::AdmissionInfo> {
    check_main(&window)?;
    ready(&runtime)?;
    if window_id.trim().is_empty() {
        return Err(NativeError::invalid("Identificador da janela não pode estar vazio."));
    }
    manager.request_admission(&window_id, config, authorized).map_err(capture_error)
}

/// Cancela uma tentativa de admissão pendente (Fase 08.6, item 6): a
/// reserva negociada para a tentativa é INVALIDADA — a concessão
/// vinculada não pode mais ser transferida para nenhuma sessão, e um
/// `capture_start` posterior com esse Admission ID é rejeitado.
#[tauri::command]
fn capture_cancel_admission(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    admission_id: String,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    if admission_id.trim().is_empty() {
        return Err(NativeError::invalid("Admission ID não pode estar vazio."));
    }
    manager.cancel_admission(&admission_id).map_err(capture_error)?;
    Ok(Ack { ok: true })
}

#[tauri::command]
fn capture_stop(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.stop().map_err(capture_error)?;
    Ok(Ack { ok: true })
}

#[tauri::command]
fn capture_pause(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureSessionInfo> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.pause().map_err(capture_error)
}

#[tauri::command]
fn capture_resume(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureSessionInfo> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.resume().map_err(capture_error)
}

#[tauri::command]
fn capture_get_status(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_status())
}

#[tauri::command]
fn capture_get_statistics(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureStatistics> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_statistics())
}

#[tauri::command]
fn capture_get_config(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let (requested, effective) = manager.get_config();
    Ok(json!({ "requested": requested, "effective": effective }))
}

#[tauri::command]
fn capture_update_config(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    config: crate::capture::CaptureConfig,
) -> NativeResult<crate::capture::CaptureConfig> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.update_config(config).map_err(capture_error)
}

#[tauri::command]
fn capture_get_diagnostics(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<crate::capture::CaptureDiagnostics> {
    check_main(&window)?;
    ready(&runtime)?;
    Ok(manager.get_diagnostics())
}

#[tauri::command]
fn capture_get_preview_frame(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
) -> NativeResult<tauri::ipc::Response> {
    check_main(&window)?;
    ready(&runtime)?;
    let preview = manager.get_preview_frame().map_err(capture_error)?;
    Ok(preview_frame_response(preview))
}

/// Empacota uma prévia como resposta binária (Fase 08.1, item 8):
/// `[u32 LE tamanho-do-cabeçalho][cabeçalho JSON][pixels BGRA8]`.
///
/// O cabeçalho é `{ metadata, width, height, row_pitch }`
/// (`PreviewFrameHeader`, espelho de `PreviewFrameHeaderSchema` do
/// frontend): os metadados carregam sessão, gerações e métricas vivas,
/// e as dimensões descrevem os pixels que seguem. Corpo vazio (0
/// bytes) = nenhum quadro disponível. Os pixels NUNCA trafegam como
/// array JSON de números (o formato anterior custava ~7,69 MiB/s
/// contra 2,20 MiB/s em binário, a 320×180 e 10 FPS).
fn preview_frame_response(preview: Option<crate::capture::PreviewFrame>) -> tauri::ipc::Response {
    let Some(preview) = preview else {
        return tauri::ipc::Response::new(Vec::new());
    };
    let header = match serde_json::to_vec(&preview.header()) {
        Ok(json) => json,
        Err(_) => return tauri::ipc::Response::new(Vec::new()),
    };
    let mut body = Vec::with_capacity(4 + header.len() + preview.bytes.len());
    body.extend_from_slice(&(header.len() as u32).to_le_bytes());
    body.extend_from_slice(&header);
    body.extend_from_slice(&preview.bytes);
    tauri::ipc::Response::new(body)
}

#[tauri::command]
fn capture_note_preview_presented(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    sequence: u64,
    session_id: String,
    session_generation: u64,
    config_generation: u64,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    // Fase 08.4 (item 13): a confirmação é identificada por sessão,
    // gerações e sequência — os três campos de identidade são
    // OBRIGATÓRIOS no caminho de produção. Uma chamada sem eles é
    // rejeitada pelo Tauri antes de chegar ao manager (confirmação
    // parcial não existe mais); uma confirmação com identidade
    // divergente, de quadro nunca servido ou repetida é descartada
    // silenciosamente pelo manager, sem contar. O frontend passa os
    // quatro campos vindos do cabeçalho binário da prévia.
    let confirmation = crate::capture::capture_manager::PreviewConfirmation {
        session_id,
        session_generation,
        config_generation,
        sequence,
    };
    manager.note_preview_presented(confirmation).map_err(capture_error)?;
    Ok(Ack { ok: true })
}

#[tauri::command]
fn capture_set_resource_budget(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    ram_bytes: Option<u64>,
    vram_bytes: Option<u64>,
    session_id: Option<String>,
    session_generation: Option<u64>,
    budget_revision: Option<u64>,
    backend_session_id: Option<String>,
    admission_id: Option<String>,
) -> NativeResult<crate::capture::GrantOutcome> {
    check_main(&window)?;
    ready(&runtime)?;
    // Fase 08.3 (item 10): orçamento CONCEDIDO pelo Resource Management
    // Engine ao consumidor `visual_capture`. `None` = concessão
    // desconhecida (nunca zero — o frontend informa VRAM zero porque não
    // a mede; sem concessão conhecida, só o teto global limita).
    // Fase 08.4 (item 7.2): a concessão carrega identidade (opcional,
    // por compatibilidade com chamadas legadas): a sessão beneficiada,
    // sua geração, a revisão monotônica da concessão e a sessão do
    // backend que concedeu. Concessões de sessão antiga ou com revisão
    // obsoleta são descartadas pelo manager; concessões sem identidade
    // só aplicam quando não há conflito com uma concessão identificada
    // da sessão ativa.
    // Fase 08.5 (item 6): o comando devolve o resultado EXPLÍCITO
    // (`applied` / `discarded` / `rejected`) em vez de um `Ack`
    // genérico — descarte ou rejeição nunca mais parecem sucesso.
    // Fase 08.5 (item 7): `admission_id` vincula a concessão pré-sessão
    // à tentativa única de admissão negociada antes de `capture_start`.
    //
    // Fase 09.2 (§8) — esta concessão NÃO é repassada ao overlay:
    // ela pertence ao consumidor `visual_capture`, não ao
    // `floating_overlay` (estimativa própria de 50 MiB). Repassar o
    // orçamento da captura como se fosse do overlay seria afirmar um
    // orçamento que o Resource Engine nunca concedeu a ele. A entrega
    // da concessão do overlay tem canal próprio
    // (`overlay_set_resource_budget`, abaixo), com as mesmas garantias
    // de identidade da Fase 08.4/08.5 (revisão + sessão do backend +
    // tentativa de admissão) e identidade definitiva `floating_overlay`
    // P3 nos dois lados (Python: `resource_registry.py`; Rust:
    // `overlay_resource.rs`).
    let budget = crate::capture::ResourceBudget {
        ram_bytes,
        vram_bytes,
        session_id,
        session_generation,
        budget_revision,
        backend_session_id,
        admission_id,
    };
    manager.set_granted_budget(budget).map_err(capture_error)
}

/// Estima o custo de uma sessão de captura ANTES de criá-la
/// (Fase 08.4, item 7.1): a estimativa principal de custo é produzida
/// pelo Rust, que conhece as dimensões nativas, o frame pool e os
/// recursos efetivos — o frontend chama este comando antes de
/// `capture_start` para negociar o orçamento, em vez de manter um
/// modelo próprio de VRAM.
///
/// - `width`/`height`: dimensões NATIVAS da origem (a janela a
///   capturar) — a VRAM é calculada sobre elas (frame pool: 2 buffers
///   nativos + staging: 1 quadro nativo).
/// - `max_width`/`max_height`/`max_buffers`: limites da saída
///   processada — a RAM é calculada sobre eles (buffers processados +
///   prévia).
/// - Retorna `{ ram_bytes, vram_bytes }` (bytes). Dimensões inválidas
///   ou custo com overflow → erro (nunca saturação silenciosa).
#[tauri::command]
fn capture_estimate_session_cost(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    width: u32,
    height: u32,
    max_width: u32,
    max_height: u32,
    max_buffers: u32,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    if max_buffers == 0 || max_buffers as usize > crate::capture::capture_types::MAX_BUFFER_SLOTS {
        return Err(NativeError::invalid(&format!(
            "max_buffers fora do intervalo 1..={}.",
            crate::capture::capture_types::MAX_BUFFER_SLOTS
        )));
    }
    let cost = crate::capture::capture_types::estimate_session_cost_for_dimensions(
        width, height, max_width, max_height, max_buffers,
    )
    .ok_or_else(|| {
        NativeError::invalid("Dimensões inválidas ou custo estimado com overflow — estimativa recusada.")
    })?;
    Ok(json!({ "ram_bytes": cost.ram_bytes, "vram_bytes": cost.vram_bytes }))
}

#[tauri::command]
fn capture_report_backend_unavailable(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    app: tauri::AppHandle,
    unavailable: bool,
) -> NativeResult<Ack> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.report_backend_unavailable(unavailable).map_err(capture_error)?;
    // Fase 09: o overlay aplica a política conservadora (§17.1) —
    // best-effort, sem falhar o comando.
    if let Some(overlay) = app.try_state::<Arc<crate::overlay::OverlayManager>>() {
        let _ = overlay.report_backend_unavailable(unavailable);
    }
    Ok(Ack { ok: true })
}

#[tauri::command]
fn capture_apply_resource_state(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::capture::CaptureManager>>,
    app: tauri::AppHandle,
    state: String,
) -> NativeResult<crate::capture::CaptureStatus> {
    check_main(&window)?;
    ready(&runtime)?;
    let pressure = crate::capture::ResourcePressure::from_operational_state(state.trim())
        .ok_or_else(|| NativeError::invalid("Estado operacional inválido (NORMAL, CONSTRAINED, DEGRADED, CRITICAL, RECOVERING, INITIALIZING, PAUSED ou ERROR)."))?;
    let status = manager.apply_resource_state(pressure).map_err(capture_error)?;
    // Fase 09: o overlay aplica a mesma pressão operacional (política
    // própria por pressão, §17.1) — best-effort, sem falhar o comando.
    if let Some(overlay) = app.try_state::<Arc<crate::overlay::OverlayManager>>() {
        let _ = overlay.apply_resource_state(pressure);
    }
    Ok(status)
}

// ---------------------------------------------------------------------------
// Fase 09 — Overlay e interface flutuante inteligente.
//
// Doze comandos tipados, restritos à janela principal (`check_main`) e com
// validação de parâmetros e respostas. O overlay NUNCA inicia sem origem
// autorizada válida (`overlay_start` sem autorização é rejeitado); a
// sessão é própria do overlay, com geração e revisões, e nunca é
// transferida silenciosamente para outra origem. Nenhum pixel trafega por
// aqui — só metadados e indicadores autorizados (§13, §23). A janela
// overlay não herda as permissões da janela principal (capability própria
// `capabilities/overlay.json`).
// ---------------------------------------------------------------------------

/// Converte um erro controlado do Overlay Manager em `NativeError`.
fn overlay_error(err: crate::overlay::overlay_errors::OverlayError) -> NativeError {
    use crate::overlay::overlay_errors::OverlayErrorKind;
    match err.kind {
        OverlayErrorKind::InvalidArgument
        | OverlayErrorKind::Unauthorized
        | OverlayErrorKind::InvalidSource
        | OverlayErrorKind::InvalidState
        | OverlayErrorKind::SessionNotFound
        | OverlayErrorKind::AlreadyActive => NativeError::invalid(&err.message),
        _ => NativeError::io(&err.message),
    }
}

fn check_overlay_reader(window: &tauri::WebviewWindow) -> NativeResult<()> {
    let l = window.label();
    if l != "main" && l != "overlay" {
        return Err(NativeError::invalid("Acesso restrito ao overlay."));
    }
    Ok(())
}
/// Propagação de eventos do Window Manager para o overlay (§14, Fase
/// 09.1): os eventos `windows://*` chegam ao `OverlayManager` pelo
/// `on_window_event` — a detecção deixa de depender só do tick de
/// 50 ms. `inventory-changed` é ignorado (o tick revalida). O payload
/// é lido como JSON genérico (`window_id`, `state` como strings) — sem
/// novos derives. A revogação tem prioridade: `target-lost` e
/// `selection-changed` (afastamento) encerram a sessão imediatamente,
/// sem esperar o próximo tick.
fn register_overlay_window_event_listeners(app: &tauri::AppHandle, overlay: Arc<crate::overlay::OverlayManager>) {
    use crate::overlay::OverlaySourceEvent;
    use tauri::Listener;
    // Geometria / monitor / alvo perdido: a origem moveu,
    // redimensionou, trocou de monitor ou foi encerrada.
    for (name, event) in [
        (crate::windows::window_events::EVENT_GEOMETRY_CHANGED, OverlaySourceEvent::GeometryChanged),
        (crate::windows::window_events::EVENT_MONITOR_CHANGED, OverlaySourceEvent::MonitorChanged),
        (crate::windows::window_events::EVENT_TARGET_LOST, OverlaySourceEvent::SourceClosed),
    ] {
        let manager = overlay.clone();
        app.listen(name, move |ev| {
            let payload: serde_json::Value = serde_json::from_str(ev.payload()).unwrap_or(serde_json::Value::Null);
            let window_id = payload.get("window_id").and_then(|v| v.as_str()).unwrap_or("");
            manager.on_window_event(event.clone(), window_id);
        });
    }
    // Estado da origem: minimizada / restaurada / perdida — o `state`
    // do payload (SCREAMING_SNAKE_CASE) decide o evento do overlay.
    {
        let manager = overlay.clone();
        app.listen(crate::windows::window_events::EVENT_STATE_CHANGED, move |ev| {
            let payload: serde_json::Value = serde_json::from_str(ev.payload()).unwrap_or(serde_json::Value::Null);
            let window_id = payload.get("window_id").and_then(|v| v.as_str()).unwrap_or("");
            let state = payload.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let event = match state {
                "MINIMIZED" => OverlaySourceEvent::SourceMinimized,
                "TRACKING" => OverlaySourceEvent::SourceRestored,
                _ => OverlaySourceEvent::SourceClosed,
            };
            manager.on_window_event(event.clone(), window_id);
        });
    }
    // Captura associada (§10.4, Fase 09.2): pausa/retomada/encerramento
    // da captura chegam por evento — o tick continua como reconciliação
    // periódica, não como único caminho. `state-changed` carrega o
    // estado SCREAMING da captura no payload (`PAUSED`/`CAPTURING`).
    {
        let manager = overlay.clone();
        app.listen("capture://session-ended", move |_ev| {
            manager.on_capture_event(OverlaySourceEvent::CaptureEnded);
        });
    }
    {
        let manager = overlay.clone();
        app.listen("capture://source-lost", move |_ev| {
            manager.on_capture_event(OverlaySourceEvent::CaptureEnded);
        });
    }
    {
        let manager = overlay.clone();
        app.listen("capture://state-changed", move |ev| {
            let payload: serde_json::Value = serde_json::from_str(ev.payload()).unwrap_or(serde_json::Value::Null);
            let state = payload.get("state").and_then(|v| v.as_str()).unwrap_or("");
            match state {
                "PAUSED" => manager.on_capture_event(OverlaySourceEvent::CapturePaused),
                "CAPTURING" => manager.on_capture_event(OverlaySourceEvent::CaptureResumed),
                _ => {}
            }
        });
    }
    // Seleção: só importa quando a seleção SE AFASTA da nossa origem —
    // quando a nova seleção É a nossa janela, nada acontece.
    {
        let manager = overlay.clone();
        app.listen(crate::windows::window_events::EVENT_SELECTION_CHANGED, move |ev| {
            let payload: serde_json::Value = serde_json::from_str(ev.payload()).unwrap_or(serde_json::Value::Null);
            let window_id = payload.get("window_id").and_then(|v| v.as_str());
            let ours = manager.get_status().session.map(|s| s.window_id);
            match (window_id, ours) {
                (Some(id), Some(ours)) if id == ours => {}
                _ => manager.on_window_event(OverlaySourceEvent::SelectionRemoved, ""),
            }
        });
    }
}

fn overlay_status_json(
    manager: &crate::overlay::OverlayManager,
    wm: &crate::windows::window_manager::WindowManager,
) -> Value {
    let st = manager.get_status();
    let diag = manager.get_diagnostics();
    let (_, eff_cfg) = manager.get_config();
    let _ = eff_cfg;
    // Geometria REAL do manager (§19, Fase 09.1) — nunca fabricada
    // (o 340×260 com offsets de posição era inventado aqui).
    let geom = if st.state.is_active() {
        Some(manager.get_geometry())
    } else {
        None
    };
    let eff_hz = if diag.effective_update_hz > 0.0 { Some(diag.effective_update_hz) } else { None };
    let reason = diag
        .event_history
        .last()
        .map(|t| t.reason.clone())
        .unwrap_or_else(|| "Overlay inativo.".to_string());
    crate::overlay::overlay_ipc_adapter::status_to_ipc(&st, geom.as_ref(), eff_hz, &reason, wm)
}

#[tauri::command]
fn overlay_get_capabilities(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    let caps = manager.capabilities();
    Ok(crate::overlay::overlay_ipc_adapter::capabilities_to_ipc(&caps, false))
}

#[tauri::command(rename_all = "snake_case")]
async fn overlay_start(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    window_id: String,
    authorized: bool,
    config: Option<Value>,
    admission_id: Option<String>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    if !manager.capabilities().supported {
        return Err(overlay_error(crate::overlay::overlay_errors::OverlayError::unsupported_platform()));
    }
    if window_id.trim().is_empty() {
        return Err(NativeError::invalid("Identificador da janela não pode estar vazio."));
    }
    // Fase 09.2 (§8.2): o início de produção exige a tentativa de
    // admissão registrada por `overlay_request_admission` — sem ela,
    // não há criação de janela (a concessão pré-sessão é transferida
    // no início; sem concessão conhecida, a criação é recusada).
    let admission_id = admission_id
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| NativeError::invalid("overlay_start exige admission_id (solicite overlay_request_admission antes)."))?;
    let (cur_req, _) = manager.get_config();
    let parsed_cfg = match config {
        Some(v) if !v.is_null() => Some(crate::overlay::overlay_ipc_adapter::config_from_ipc(&v, &cur_req).map_err(overlay_error)?),
        _ => None,
    };
    let session = manager
        .start_with_admission(&admission_id, &window_id, authorized, parsed_cfg)
        .map_err(overlay_error)?;
    Ok(crate::overlay::overlay_ipc_adapter::session_to_ipc(&session))
}

/// Solicita uma tentativa de admissão do overlay (Fase 09.2, §8.2).
/// Devolve o Admission ID a ser usado em `overlay_set_resource_budget`
/// (concessão pré-sessão) e em `overlay_start`.
#[tauri::command]
fn overlay_request_admission(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    window_id: String,
    authorized: bool,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let admission_id = manager.request_admission(&window_id, authorized).map_err(overlay_error)?;
    Ok(json!({ "admission_id": admission_id, "window_id": window_id }))
}

/// Cancela uma tentativa de admissão pendente (Fase 09.2, §8.2): a
/// reserva negociada para a tentativa é invalidada.
#[tauri::command]
fn overlay_cancel_admission(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    admission_id: String,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    manager.cancel_admission(&admission_id).map_err(overlay_error)?;
    Ok(json!({ "ok": true, "admission_id": admission_id }))
}

/// Concessão de recursos do consumidor `floating_overlay` (Fase 09.2,
/// §8.2 — mesmo padrão de `capture_set_resource_budget`, com as mesmas
/// garantias de identidade: `backend_session_id` + sessão com geração,
/// ou tentativa de admissão; revisão ordenada quando presente).
/// `local_fallback: true` declara o fallback local explícito (backend
/// indisponível): o teto de referência vale como limite, marcado como
/// `LOCAL_FALLBACK` — nunca como concessão negociada. O resultado é
/// EXPLÍCITO (`applied` / `discarded` / `rejected`): descarte ou
/// rejeição nunca parecem sucesso.
#[tauri::command]
fn overlay_set_resource_budget(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    ram_bytes: Option<u64>,
    vram_bytes: Option<u64>,
    session_id: Option<String>,
    session_generation: Option<u64>,
    budget_revision: Option<u64>,
    backend_session_id: Option<String>,
    admission_id: Option<String>,
    local_fallback: Option<bool>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let budget = crate::overlay::overlay_resource::OverlayGrantBudget {
        ram_bytes,
        vram_bytes,
        identity: crate::overlay::overlay_resource::OverlayGrantIdentity {
            backend_session_id,
            budget_revision,
            admission_id,
            session_id,
            session_generation,
        },
        local_fallback: local_fallback.unwrap_or(false),
    };
    let outcome = manager.set_granted_budget(budget).map_err(overlay_error)?;
    let outcome_str = match outcome {
        crate::overlay::overlay_resource::OverlayGrantOutcome::Applied => "applied",
        crate::overlay::overlay_resource::OverlayGrantOutcome::Discarded => "discarded",
        crate::overlay::overlay_resource::OverlayGrantOutcome::Rejected => "rejected",
    };
    Ok(json!({
        "outcome": outcome_str,
        "grant_state": manager.get_diagnostics().consumer.grant_state,
    }))
}

#[tauri::command]
async fn overlay_stop(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let _ = manager.stop().map_err(overlay_error)?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
async fn overlay_show(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let _ = manager.show().map_err(overlay_error)?;
    Ok(overlay_status_json(manager.inner(), wm.inner()))
}

#[tauri::command]
async fn overlay_hide(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let _ = manager.hide().map_err(overlay_error)?;
    Ok(overlay_status_json(manager.inner(), wm.inner()))
}

#[tauri::command]
async fn overlay_set_mode(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
    mode: crate::overlay::OverlayMode,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    let _ = manager.set_mode(mode).map_err(overlay_error)?;
    Ok(overlay_status_json(manager.inner(), wm.inner()))
}

#[tauri::command]
fn overlay_get_status(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    Ok(overlay_status_json(manager.inner(), wm.inner()))
}
#[tauri::command]
fn overlay_get_config(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    let (requested, effective) = manager.get_config();
    Ok(json!({
        "requested": crate::overlay::overlay_ipc_adapter::config_to_ipc(&requested),
        "effective": crate::overlay::overlay_ipc_adapter::config_to_ipc(&effective),
    }))
}

#[tauri::command]
fn overlay_update_config(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    config: Value,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let (cur_req, _) = manager.get_config();
    let rust_cfg = crate::overlay::overlay_ipc_adapter::config_from_ipc(&config, &cur_req).map_err(overlay_error)?;
    let eff = manager.update_config(rust_cfg).map_err(overlay_error)?;
    Ok(crate::overlay::overlay_ipc_adapter::config_to_ipc(&eff))
}

#[tauri::command]
async fn overlay_set_position(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
    position: Value,
) -> NativeResult<Value> {
    check_main(&window)?;
    ready(&runtime)?;
    let (cur_req, eff_cfg) = manager.get_config();
    let rust_pos = crate::overlay::overlay_ipc_adapter::position_from_ipc(&position, &cur_req.position).map_err(overlay_error)?;
    let geom = manager.set_position(rust_pos).map_err(overlay_error)?;
    Ok(crate::overlay::overlay_ipc_adapter::geometry_to_ipc(&geom, &eff_cfg, wm.inner()))
}

#[tauri::command]
fn overlay_get_snapshot(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    // Fase 09.2 (§10.2): consulta e produção são separadas — esta
    // função NUNCA constrói por conta própria nem dispara o tick: serve
    // o cache autorizado (ou indisponibilidade). A produção de
    // snapshots é do tick/agendador.
    let snap = manager
        .get_snapshot()
        .ok_or_else(|| NativeError::invalid("Nenhum snapshot de overlay disponível."))?;
    Ok(crate::overlay::overlay_ipc_adapter::snapshot_to_ipc(&snap))
}

#[tauri::command]
fn overlay_get_authorization_identity(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    serde_json::to_value(manager.current_authorization_identity()).map_err(|e| NativeError::io(&e.to_string()))
}

#[tauri::command]
fn overlay_get_diagnostics(
    window: tauri::WebviewWindow,
    runtime: State<'_, Runtime>,
    manager: State<'_, Arc<crate::overlay::OverlayManager>>,
    wm: State<'_, Arc<crate::windows::window_manager::WindowManager>>,
) -> NativeResult<Value> {
    check_overlay_reader(&window)?;
    ready(&runtime)?;
    let diag = manager.get_diagnostics();
    Ok(crate::overlay::overlay_ipc_adapter::diagnostics_to_ipc(&diag, wm.inner()))
}

fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let disk = DiskStorage::initialize(app.path().app_local_data_dir()?, app.path().app_log_dir()?, app.path().app_cache_dir()?).map_err(|e| std::io::Error::other(e.message))?;
            let preferences = disk.window_preferences().map_err(|e| std::io::Error::other(e.message))?;
            let overlay_prefs_path = disk.config_path("overlay.json").ok();
            // Invalid records abort startup without overwriting user files.
            disk.read_all().map_err(|e| std::io::Error::other(e.message))?;
            if let Some(window) = app.get_webview_window("main") { restore_geometry(&window,&preferences)?; }
            app.manage(Runtime { disk:Mutex::new(disk),started:Instant::now(),stopping:Mutex::new(false),shutdown_outcome:Mutex::new(None) });
            // Fase 07 — Window Manager: proprietário das operações nativas
            // de janelas externas (Windows). Fora do Windows responde com
            // erro controlado de plataforma sem suporte.
            let window_manager = Arc::new(crate::windows::WindowManager::new());
            window_manager.set_app_handle(app.handle().clone());
            window_manager.start_background_tasks();
            app.manage(window_manager.clone());
            // Fase 08 — Capture Manager: depende do Window Manager
            // (identidade, geometria, disponibilidade) e do provedor WGC.
            // Fora do Windows responde com erro controlado de plataforma
            // sem suporte.
            let capture_manager = Arc::new(crate::capture::CaptureManager::new(window_manager.clone()));
            capture_manager.set_app_handle(app.handle().clone());
            capture_manager.start_background_tasks();
            app.manage(capture_manager.clone());
            let vision_manager = Arc::new(crate::vision::VisionManager::new(Arc::clone(&capture_manager)));
            vision_manager.set_app_handle(app.handle().clone());
            vision_manager.start_background_tasks();
            app.manage(vision_manager);
            let bridge = BackendBridge::new();
            let bridge_boot = bridge.clone();
            // Fase 08.6 (item 7): o Capture Manager valida as concessões
            // contra a instância do backend VIGENTE, lida do bridge
            // (`current_backend_session_id()`), e exige identidade
            // COMPLETA das concessões no caminho de produção
            // (`backend_session_id` + sessão com geração, ou tentativa
            // de admissão). Contratos simplificados (sem identidade)
            // continuam valendo só nos testes Rust.
            capture_manager.set_backend_bridge(Arc::new(bridge.clone()));
            capture_manager.set_require_full_grant_identity(true);
            // Fase 09 — Overlay Manager: consome Window Manager, Capture
            // Manager e Backend Bridge (snapshots e eventos autorizados —
            // sem pixels, sem Vision Manager). A janela flutuante só é
            // criada sob demanda, pelo manager.
            let overlay_manager = Arc::new(crate::overlay::OverlayManager::new_live(
                window_manager.clone(),
                capture_manager.clone(),
                Some(Arc::new(bridge.clone())),
                app.handle().clone(),
            ));
            if let Some(path) = overlay_prefs_path {
                overlay_manager.set_prefs_path(path);
            }
            overlay_manager.load_prefs();
            // Fase 09.2 (§8.2): o Overlay Manager valida as concessões
            // contra a instância do backend VIGENTE e exige identidade
            // COMPLETA das concessões no caminho de produção — mesmo
            // padrão do Capture Manager (Fase 08.6, item 7).
            overlay_manager.set_require_full_grant_identity(true);
            app.manage(overlay_manager.clone());
            overlay_manager.start_background_tasks();
            // Fase 09.2 (§12.3): exportador local de diagnóstico para o
            // benchmark — só ativa com NEXA_BENCHMARK_EXPORT=1.
            benchmark_export::maybe_start_benchmark_export(
                capture_manager.clone(),
                overlay_manager.clone(),
                &app.handle().clone(),
            );
            // Fase 09.1 (§14): eventos do Window Manager chegam ao
            // overlay em produção — a detecção não depende só do tick.
            register_overlay_window_event_listeners(&app.handle().clone(), overlay_manager.clone());
            let app_boot = app.handle().clone();
            app.manage(bridge);
            tauri::async_runtime::spawn(async move {
                let _ = bridge_boot.start_managed(Some(app_boot)).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![desktop_diagnostics, storage_read_all, storage_write, set_window_preferences, window_action, app_shutdown_outcome, backend_status, backend_start, backend_stop, backend_restart, backend_fetch, backend_post, backend_refresh_hardware, backend_logs, window_list, window_select, window_deselect, window_get_selected, window_refresh, window_get_geometry, window_get_monitors, window_get_status, window_get_diagnostics, capture_get_capabilities, capture_start, capture_request_admission, capture_cancel_admission, capture_stop, capture_pause, capture_resume, capture_get_status, capture_get_statistics, capture_get_config, capture_update_config, capture_get_diagnostics, capture_get_preview_frame, capture_note_preview_presented, capture_report_backend_unavailable, capture_apply_resource_state, capture_set_resource_budget, capture_estimate_session_cost,
            vision_commands::vision_get_status,
            vision_commands::vision_start,
            vision_commands::vision_stop,
            vision_commands::vision_pause,
            vision_commands::vision_resume,
            vision_commands::vision_get_config,
            vision_commands::vision_update_config,
            vision_commands::vision_get_latest_detections,
            vision_commands::vision_get_capture_identity,
            vision_commands::vision_get_diagnostics,
            vision_commands::vision_report_backend_unavailable,
            vision_commands::vision_apply_resource_state,
            vision_commands::vision_set_resource_budget,
            overlay_get_capabilities,
            overlay_request_admission,
            overlay_cancel_admission,
            overlay_set_resource_budget,
            overlay_start,
            overlay_stop,
            overlay_show,
            overlay_hide,
            overlay_set_mode,
            overlay_get_status,
            overlay_get_config,
            overlay_update_config,
            overlay_set_position,
            overlay_get_snapshot,
            overlay_get_authorization_identity,
            overlay_get_diagnostics
        ])
        .on_window_event(|window,event| {
            if window.label() != "main" { return; }
            if matches!(event, tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed) {
                if let Some(runtime) = window.app_handle().try_state::<Runtime>() {
                    if let Err(error) = save_geometry(window,&runtime) { eprintln!("{}",error.message); }
                }
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app,event| {
            if matches!(event,tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit) {
                if let Some(runtime) = app.try_state::<Runtime>() {
                    if let Ok(mut stopping) = runtime.stopping.lock() {
                        if !*stopping {
                            *stopping = true;
                            // Fase 09 — a janela flutuante é destruída
                            // ANTES dos serviços dos quais ela depende
                            // (Vision, Capture, Window Manager, backend).
                            if let Some(overlay) = app.try_state::<Arc<crate::overlay::OverlayManager>>() {
                                overlay.shutdown();
                                // Fase 09.1 (§19): como na captura — se o
                                // join da thread de fundo atingiu o
                                // timeout (`StopTimeout`), UMA nova
                                // tentativa após 500 ms, antes dos demais
                                // serviços. Um encerramento não confirmado
                                // nunca é registrado como limpo.
                                if matches!(
                                    overlay.shutdown_state(),
                                    crate::overlay::OverlayShutdownState::StopTimeout
                                ) {
                                    std::thread::sleep(std::time::Duration::from_millis(500));
                                    overlay.shutdown();
                                }
                                if matches!(
                                    overlay.shutdown_state(),
                                    crate::overlay::OverlayShutdownState::StopTimeout
                                        | crate::overlay::OverlayShutdownState::StopFailed
                                ) {
                                    eprintln!(
                                        "Encerramento do overlay NAO confirmado: estado {:?} apos {} timeout(s) — a janela flutuante pode permanecer registrada.",
                                        overlay.shutdown_state(),
                                        overlay.shutdown_timeout_count()
                                    );
                                }
                            }
                            // Fase 08 — encerra a sessão de captura (sem
                            // sessão abandonada) antes de liberar os hooks
                            // do Window Manager e encerrar o backend.
                            if let Some(vision) = app.try_state::<Arc<crate::vision::VisionManager>>() {
                            vision.shutdown();
                        }
                        if let Some(capture) = app.try_state::<Arc<crate::capture::CaptureManager>>() {
                                capture.shutdown();
                                // Fase 08.4 (item 11): se o encerramento
                                // da captura atingiu o timeout
                                // (`STOP_TIMEOUT`), UMA nova tentativa
                                // COORDENADA acontece antes da finalização
                                // dos demais serviços — sem bloquear
                                // indefinidamente: aguarda um intervalo
                                // limitado (500 ms) e tenta novamente.
                                if matches!(
                                    capture.shutdown_state(),
                                    crate::capture::capture_manager::ShutdownState::StopTimeout
                                ) {
                                    std::thread::sleep(std::time::Duration::from_millis(500));
                                    capture.shutdown();
                                }
                                // Fase 08.5 (item 10): se a segunda
                                // tentativa TAMBÉM retornou `STOP_TIMEOUT`
                                // (ou `STOP_FAILED`), o encerramento é
                                // registrado como FORÇADO/NÃO CONFIRMADO
                                // — nunca como limpo. O handle e o
                                // diagnóstico continuam acompanhados pelo
                                // Capture Manager (`shutdown()` nunca os
                                // descarta em `StopTimeout`); NÃO há
                                // terceira tentativa nem espera nova — o
                                // fluxo segue de forma controlada para os
                                // demais serviços, e a interface não fica
                                // bloqueada aguardando a thread travada.
                                let outcome = classify_capture_shutdown(capture.shutdown_state());
                                if let Ok(mut slot) = runtime.shutdown_outcome.lock() {
                                    *slot = Some(outcome);
                                }
                                if outcome != AppShutdownOutcome::Clean {
                                    eprintln!(
                                        "Encerramento FORCADO (nao confirmado): captura em estado {:?} apos {} timeout(s) — recursos seguem acompanhados pelo Capture Manager.",
                                        capture.shutdown_state(),
                                        capture.shutdown_timeout_count()
                                    );
                                }
                            }
                            // Fase 07 — libera hooks nativos e tarefas do
                            // Window Manager antes de encerrar o backend.
                            if let Some(manager) = app.try_state::<Arc<crate::windows::WindowManager>>() {
                                manager.shutdown();
                            }
                            if let Some(bridge) = app.try_state::<BackendBridge>() {
                                tauri::async_runtime::block_on(bridge.stop_managed(None));
                            }
                            if let Ok(disk) = runtime.disk.lock() {
                                // Fase 08.5 (item 10): o evento de ciclo
                                // de vida registra o resultado FINAL do
                                // encerramento — limpo (`shutdown`) ou
                                // forçado (`shutdown_forced_capture_timeout`
                                // / `shutdown_capture_failed`). Um
                                // encerramento forçado nunca é registrado
                                // como limpo.
                                let outcome = runtime.shutdown_outcome.lock().ok().and_then(|g| *g);
                                let event = match outcome {
                                    Some(AppShutdownOutcome::ForcedCaptureTimeout) => "shutdown_forced_capture_timeout",
                                    Some(AppShutdownOutcome::CaptureFailed) => "shutdown_capture_failed",
                                    Some(AppShutdownOutcome::Clean) | None => "shutdown",
                                };
                                if let Err(e) = disk.event(event) {
                                    eprintln!("{}", e.message);
                                }
                            }
                        }
                    }
                }
            }
        }),
        Err(error) => { eprintln!("Falha de inicialização do Nexa AI Player: {error}"); std::process::exit(1); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_manager::ShutdownState;

    #[test]
    fn persistent_timeout_is_forced_never_clean() {
        // Fase 08.5, item 10 / item 13: segunda tentativa também
        // `STOP_TIMEOUT` → encerramento FORÇADO registrado, nunca
        // limpo. Só `Stopped` é limpo; `StopFailed` é falha registrada
        // (também não limpa); estados intermediários nunca contam como
        // confirmação.
        assert_eq!(
            classify_capture_shutdown(ShutdownState::StopTimeout),
            AppShutdownOutcome::ForcedCaptureTimeout
        );
        assert_ne!(
            classify_capture_shutdown(ShutdownState::StopTimeout),
            AppShutdownOutcome::Clean
        );
        assert_eq!(
            classify_capture_shutdown(ShutdownState::StopFailed),
            AppShutdownOutcome::CaptureFailed
        );
        assert_ne!(
            classify_capture_shutdown(ShutdownState::StopFailed),
            AppShutdownOutcome::Clean
        );
        assert_eq!(
            classify_capture_shutdown(ShutdownState::Stopped),
            AppShutdownOutcome::Clean
        );
        for pending in [
            ShutdownState::Running,
            ShutdownState::StopRequested,
            ShutdownState::Stopping,
        ] {
            assert_ne!(
                classify_capture_shutdown(pending),
                AppShutdownOutcome::Clean,
                "estado {pending:?} nao pode ser encerramento limpo"
            );
        }
    }
}