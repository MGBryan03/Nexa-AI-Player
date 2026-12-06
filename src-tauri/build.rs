fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["desktop_diagnostics", "storage_read_all", "storage_write", "set_window_preferences", "window_action"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("Configuração Tauri inválida");
}
