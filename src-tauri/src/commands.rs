//! The commands the window may call (each one is also listed in build.rs and granted by name in
//! capabilities/main.json). They are thin: input arrives as plain values, [`App`] does the work.
//!
//! Every command except `app_status`, `vault_create` and `vault_unlock` needs the vault unlocked
//! and answers `{ code: "locked" }` otherwise, which sends the UI back to the unlock screen.

use std::sync::Arc;

use pocket_core::monitor::{LogSourceRef, TailEvent};
use pocket_core::store::{ServerInput, Settings};
use tauri::State;
use tauri::ipc::Channel;
use zeroize::Zeroizing;

use crate::app::{App, FeedView, KeyView, LogSources, Overview, ServerCard, Status};
use crate::error::UiError;

type AppState<'a> = State<'a, Arc<App>>;
type Res<T> = Result<T, UiError>;

#[tauri::command]
pub fn app_status(app: AppState<'_>) -> Status {
    app.status()
}

#[tauri::command]
pub async fn vault_create(app: AppState<'_>, pin: String) -> Res<Status> {
    let pin = Zeroizing::new(pin);
    app.create(&pin).await
}

#[tauri::command]
pub async fn vault_unlock(app: AppState<'_>, pin: String) -> Res<Status> {
    let pin = Zeroizing::new(pin);
    app.unlock(&pin).await
}

#[tauri::command]
pub fn vault_lock(app: AppState<'_>) -> Status {
    app.lock_now();
    app.status()
}

#[tauri::command]
pub async fn vault_change_pin(app: AppState<'_>, old_pin: String, new_pin: String) -> Res<()> {
    let (old_pin, new_pin) = (Zeroizing::new(old_pin), Zeroizing::new(new_pin));
    app.touch();
    app.change_pin(&old_pin, &new_pin).await
}

/// The user did something (a tap, a key). Background refreshes do not call this, so an idle app
/// still locks on time.
#[tauri::command]
pub fn touch(app: AppState<'_>) -> Res<()> {
    if app.auto_lock_check() {
        return Err(UiError::locked());
    }
    app.touch();
    Ok(())
}

#[tauri::command]
pub fn overview(app: AppState<'_>) -> Res<Overview> {
    app.overview()
}

#[tauri::command]
pub fn settings_save(app: AppState<'_>, settings: Settings) -> Res<Settings> {
    app.save_settings(settings)
}

#[tauri::command]
pub fn key_generate(app: AppState<'_>, label: String) -> Res<KeyView> {
    app.generate_key(&label)
}

#[tauri::command]
pub fn key_delete(app: AppState<'_>, id: String) -> Res<()> {
    app.delete_key(&id)
}

#[tauri::command]
pub fn server_save(app: AppState<'_>, id: Option<String>, input: ServerInput) -> Res<ServerCard> {
    app.save_server(id.as_deref(), input)
}

#[tauri::command]
pub fn server_delete(app: AppState<'_>, id: String) -> Res<()> {
    app.delete_server(&id)
}

#[tauri::command]
pub async fn server_connect(app: AppState<'_>, id: String) -> Res<ServerCard> {
    app.connect(&id).await
}

#[tauri::command]
pub async fn server_disconnect(app: AppState<'_>, id: String) -> Res<ServerCard> {
    app.disconnect(&id).await
}

#[tauri::command]
pub async fn server_refresh(app: AppState<'_>, id: String) -> Res<ServerCard> {
    app.refresh(&id).await
}

#[tauri::command]
pub async fn refresh_all(app: AppState<'_>) -> Res<Vec<ServerCard>> {
    app.refresh_all().await
}

#[tauri::command]
pub async fn hostkey_trust(app: AppState<'_>, id: String, fingerprint: String) -> Res<ServerCard> {
    app.trust(&id, &fingerprint).await
}

#[tauri::command]
pub fn hostkey_forget(app: AppState<'_>, id: String, fingerprint: String) -> Res<ServerCard> {
    app.forget_pin(&id, &fingerprint)
}

#[tauri::command]
pub async fn agent_enroll(app: AppState<'_>, id: String, config_path: Option<String>) -> Res<ServerCard> {
    let config_path = config_path.filter(|p| !p.trim().is_empty());
    app.enroll_agent(&id, config_path.as_deref()).await
}

#[tauri::command]
pub async fn agent_token_set(app: AppState<'_>, id: String, token: String) -> Res<ServerCard> {
    app.set_agent_token(&id, token).await
}

#[tauri::command]
pub async fn log_sources(app: AppState<'_>, id: String) -> Res<LogSources> {
    app.log_sources(&id).await
}

#[tauri::command]
pub async fn log_follow(app: AppState<'_>, id: String, source: LogSourceRef, lines: u32, on_event: Channel<TailEvent>) -> Res<u32> {
    app.inner().follow(&id, source, lines, move |event| on_event.send(event).is_ok()).await
}

#[tauri::command]
pub fn log_stop(app: AppState<'_>, tail: u32) {
    app.stop_tail(tail);
}

#[tauri::command]
pub fn deploy_feed(app: AppState<'_>) -> Res<FeedView> {
    app.feed()
}

#[tauri::command]
pub fn deploy_mark_seen(app: AppState<'_>) -> Res<FeedView> {
    app.mark_feed_seen()
}
