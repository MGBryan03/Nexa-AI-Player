fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "desktop_diagnostics",
        "storage_read_all",
        "storage_write",
        "set_window_preferences",
        "window_action",
        "backend_status",
        "backend_start",
        "backend_stop",
        "backend_restart",
        "backend_fetch",
        "backend_post",
        "backend_logs",
        "window_list",
        "window_select",
        "window_deselect",
        "window_get_selected",
        "window_refresh",
        "window_get_geometry",
        "window_get_monitors",
        "window_get_status",
        "window_get_diagnostics",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("Configura??o Tauri inv?lida");
}
