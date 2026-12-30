// Declaring the app commands makes Tauri check every call against the capabilities,
// including calls from the bundled setup window (see src/access.rs).
const COMMANDS: &[&str] = &[
    "app_status",
    "permission_status",
    "request_permission",
    "open_permission_settings",
    "set_open_at_login",
    "set_background_work",
    "app_update_status",
    "app_update_check",
    "app_update_auto",
    "app_update_install",
    "get_app_icon",
    "set_app_icon",
    "get_app_theme",
    "set_app_theme",
    "set_app_language",
    "notify",
    "change_server",
    "file_open_with_apps",
    "file_open_with",
    "file_thumbnail",
    "file_original",
    "map_apps",
    "mac_apps",
    "mac_app_connect",
    "dictation_state",
    "dictation_install",
    "dictation_remove",
    "dictation_transcribe",
    "dictation_model",
    "mac_access_paused",
    "set_mac_access_paused",
    "connection_status",
    "connect",
    "cancel_connect",
    "forget_server_key",
    "setup_server",
    "update_server",
    "drag_helper_done",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("Tauri build configuration failed");
}
