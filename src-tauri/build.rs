// Declares every app command so Tauri generates one permission per command; capabilities/main.json
// grants them one by one. A command left out of that file is refused at runtime.
const COMMANDS: &[&str] = &[
    "app_status",
    "vault_create",
    "vault_unlock",
    "vault_lock",
    "vault_change_pin",
    "touch",
    "overview",
    "settings_save",
    "key_generate",
    "key_delete",
    "server_save",
    "server_delete",
    "server_connect",
    "server_disconnect",
    "server_refresh",
    "refresh_all",
    "hostkey_trust",
    "hostkey_forget",
    "agent_enroll",
    "agent_token_set",
    "log_sources",
    "log_follow",
    "log_stop",
    "deploy_feed",
    "deploy_mark_seen",
];

fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)))
        .expect("tauri-build failed");
}
