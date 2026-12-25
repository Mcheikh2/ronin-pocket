//! Ronin Pocket, the app: a Tauri 2 shell around `pocket-core`.
//!
//! Desktop builds open one phone-sized window (412x915, or `RONIN_POCKET_WINDOW=390x844`); phone
//! builds enter through the same [`run`] function, marked as the mobile entry point.

// pocket-core's SshError carries the presented and pinned host keys so the app can show them; it is returned
// at most once per connection attempt, so its size does not matter and boxing would only add noise.
#![allow(clippy::result_large_err)]

mod app;
mod commands;
mod error;

use std::sync::Arc;
use std::time::Duration;

use tauri::Manager;

use crate::app::App;

/// Overrides the folder that holds the vault (tests and portable use).
pub const DATA_DIR_ENV: &str = "RONIN_POCKET_DATA_DIR";
/// `WIDTHxHEIGHT` of the desktop window in logical pixels.
pub const WINDOW_ENV: &str = "RONIN_POCKET_WINDOW";
/// Test runs only: lock after this many seconds of inactivity when that is sooner than the
/// vault's own setting. It can shorten the auto-lock, never lengthen it.
pub const AUTO_LOCK_TEST_ENV: &str = "RONIN_POCKET_AUTO_LOCK_SECONDS";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app::data_dir(std::env::var_os(DATA_DIR_ENV), || app.path().app_data_dir().ok())
                .ok_or("no folder for the vault: set RONIN_POCKET_DATA_DIR")?;
            std::fs::create_dir_all(&dir)?;
            let auto_lock_override =
                std::env::var(AUTO_LOCK_TEST_ENV).ok().and_then(|v| v.trim().parse::<i64>().ok()).map(|s| s.saturating_mul(1000));
            let state = Arc::new(App::new(dir, auto_lock_override));
            app.manage(state.clone());
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    state.auto_lock_check();
                }
            });
            // The window is made here ("create": false in tauri.conf.json) so desktop builds can
            // take their size from RONIN_POCKET_WINDOW.
            let main = app.config().app.windows.iter().find(|w| w.label == "main").ok_or("tauri.conf.json has no window labelled main")?;
            let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), main)?;
            #[cfg(desktop)]
            let builder = match std::env::var(WINDOW_ENV).ok().as_deref().and_then(app::parse_window_size) {
                Some((w, h)) => builder.inner_size(w, h),
                None => builder,
            };
            builder.build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event
                && let Some(state) = window.try_state::<Arc<App>>()
            {
                state.lock_now();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::vault_create,
            commands::vault_unlock,
            commands::vault_lock,
            commands::vault_change_pin,
            commands::touch,
            commands::overview,
            commands::settings_save,
            commands::key_generate,
            commands::key_delete,
            commands::server_save,
            commands::server_delete,
            commands::server_connect,
            commands::server_disconnect,
            commands::server_refresh,
            commands::refresh_all,
            commands::hostkey_trust,
            commands::hostkey_forget,
            commands::agent_enroll,
            commands::agent_token_set,
            commands::log_sources,
            commands::log_follow,
            commands::log_stop,
            commands::deploy_feed,
            commands::deploy_mark_seen,
        ])
        .run(tauri::generate_context!())
        .expect("Ronin Pocket could not start");
}
