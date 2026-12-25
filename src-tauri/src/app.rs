//! The app's state between commands: the unlocked vault, open SSH sessions, the last report of
//! each server, the deploy feed and the running log tails.
//!
//! Rules kept here rather than in the UI:
//! - Nothing secret leaves this process except a key's public half.
//! - A host is only ever logged in to after its key is pinned; the first contact stops at the host
//!   key and waits for the user to confirm exactly the key that was shown ([`App::trust`]).
//! - Locking (by hand or after inactivity) drops the decrypted vault, closes every session and
//!   stops every tail. Work that was in flight when the lock happened is discarded on return
//!   (the `generation` counter).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use pocket_core::hostkey::{self, HostPin, PresentedKey};
use pocket_core::monitor::{self, LogSourceRef, ServerReport, TailEvent};
use pocket_core::proto::{DeployEvent, now_ms};
use pocket_core::ssh::{self, SshError, SshSession, Target};
use pocket_core::store::{ServerEntry, ServerInput, Settings, StoredKey, VaultData};
use pocket_core::throttle::Throttle;
use pocket_core::vault::{self, UnlockedVault, VaultError};
use pocket_core::{agent_client, keys};
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::error::UiError;

pub const VAULT_FILE: &str = "pocket.vault";
pub const THROTTLE_FILE: &str = "unlock-throttle.json";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const FEED_LIMIT: usize = 300;
const LOG_POLL: Duration = Duration::from_millis(1500);

/// How a server's connection stands, as the UI shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Link {
    /// Not connected in this session yet.
    Idle,
    Connected,
    /// First contact: the key is shown for confirmation; nothing was sent to the server.
    UnknownHost {
        presented: PresentedKey,
        grouped: String,
    },
    /// The key differs from the pinned one: blocked before login.
    Mismatch {
        pinned: HostPin,
        presented: PresentedKey,
        pinned_grouped: String,
        presented_grouped: String,
    },
    /// The server refused the key; `public_key` is what to add to its authorized_keys.
    AuthRejected {
        public_key: String,
    },
    Unreachable {
        message: String,
    },
    Certificate,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone)]
struct View {
    link: Link,
    report: Option<ServerReport>,
    checked_at: Option<i64>,
}

impl Default for View {
    fn default() -> Self {
        View { link: Link::Idle, report: None, checked_at: None }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PinView {
    pub algorithm: String,
    pub fingerprint: String,
    pub grouped: String,
    pub pinned_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerCard {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key_id: String,
    pub key_label: String,
    pub agent_port: Option<u16>,
    pub agent_enrolled: bool,
    pub log_files: Vec<pocket_core::store::LogFile>,
    pub units: Vec<String>,
    pub pin: Option<PinView>,
    pub link: Link,
    pub report: Option<ServerReport>,
    /// The report is from an earlier, successful refresh; the server cannot be reached now.
    pub stale: bool,
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeyView {
    pub id: String,
    pub label: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub public_openssh: String,
    pub created_at: i64,
    pub used_by: Vec<String>,
}

impl KeyView {
    fn new(k: &StoredKey, data: &VaultData) -> Self {
        KeyView {
            id: k.id.clone(),
            label: k.label.clone(),
            algorithm: k.algorithm.clone(),
            fingerprint: k.fingerprint.clone(),
            public_openssh: k.public_openssh.clone(),
            created_at: k.created_at,
            used_by: data.servers.iter().filter(|s| s.key_id == k.id).map(|s| s.name.clone()).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// "missing", "locked", "unlocked" or "unreadable".
    pub vault: &'static str,
    pub detail: Option<String>,
    pub version: &'static str,
    pub data_dir: String,
    pub wait_ms: i64,
    pub attempts_left: u32,
    pub settings: Option<Settings>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub servers: Vec<ServerCard>,
    pub keys: Vec<KeyView>,
    pub settings: Settings,
    pub pins: Vec<HostPin>,
    pub feed_unread: usize,
    pub kdf: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeedItem {
    pub server_id: String,
    pub server_name: String,
    pub event: DeployEvent,
    pub unread: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeedView {
    pub items: Vec<FeedItem>,
    pub unread: usize,
}

#[derive(Debug, Default)]
struct Feed {
    /// Newest first.
    items: Vec<(String, DeployEvent)>,
    /// Highest event number fetched, per server id.
    known: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogSources {
    pub sources: Vec<LogSourceRef>,
    pub problem: Option<String>,
}

pub struct App {
    dir: PathBuf,
    vault: Mutex<Option<UnlockedVault>>,
    sessions: Mutex<HashMap<String, Arc<SshSession>>>,
    /// One async lock per server so two refreshes never race to connect.
    server_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The key each server presented at its last unconfirmed first contact.
    pending: Mutex<HashMap<String, PresentedKey>>,
    views: Mutex<HashMap<String, View>>,
    feed: Mutex<Feed>,
    tails: Mutex<HashMap<u32, watch::Sender<bool>>>,
    next_tail: AtomicU32,
    last_activity: AtomicI64,
    generation: AtomicU64,
    unlock_gate: tokio::sync::Mutex<()>,
    /// Test runs may shorten (never lengthen) the auto-lock delay.
    auto_lock_override_ms: Option<i64>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether the vault should lock now.
pub fn should_lock(now: i64, last_activity: i64, minutes: u32, override_ms: Option<i64>) -> bool {
    let mut limit = i64::from(minutes) * 60_000;
    if let Some(ms) = override_ms {
        limit = limit.min(ms.max(1000));
    }
    now.saturating_sub(last_activity) >= limit
}

fn throttled(wait: i64) -> UiError {
    UiError {
        code: "throttled",
        message: format!("Too many wrong PINs. Wait {} s.", (wait + 999) / 1000),
        wait_ms: Some(wait),
        attempts_left: Some(0),
    }
}

/// Records a wrong PIN (on the lock screen or in CHANGE PIN) and says how long to wait.
fn wrong_pin(throttle: &mut Throttle, throttle_path: &std::path::Path) -> UiError {
    let now = now_ms();
    throttle.record_failure(now);
    if let Err(e) = throttle.save(throttle_path) {
        return UiError::new("io", format!("cannot record the failed attempt: {e}"));
    }
    let wait = throttle.wait_ms(now);
    UiError {
        code: "wrong_pin",
        message: if wait > 0 {
            format!("Wrong PIN. Wait {} s before the next try.", (wait + 999) / 1000)
        } else {
            "Wrong PIN, or the vault file was changed.".to_string()
        },
        wait_ms: Some(wait),
        attempts_left: Some(throttle.attempts_left()),
    }
}

fn link_for(error: SshError, public_key: &str) -> Link {
    match error {
        SshError::UnknownHost(presented) => Link::UnknownHost { grouped: hostkey::grouped(&presented.fingerprint), presented },
        SshError::HostKeyMismatch { pinned, presented } => Link::Mismatch {
            pinned_grouped: hostkey::grouped(&pinned.fingerprint),
            presented_grouped: hostkey::grouped(&presented.fingerprint),
            pinned,
            presented,
        },
        SshError::AuthRejected => Link::AuthRejected { public_key: public_key.to_string() },
        SshError::CertificateNotSupported => Link::Certificate,
        e if e.is_network() => Link::Unreachable { message: e.to_string() },
        e => Link::Error { message: e.to_string() },
    }
}

impl App {
    pub fn new(dir: PathBuf, auto_lock_override_ms: Option<i64>) -> Self {
        App {
            dir,
            vault: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            server_locks: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            views: Mutex::new(HashMap::new()),
            feed: Mutex::new(Feed::default()),
            tails: Mutex::new(HashMap::new()),
            next_tail: AtomicU32::new(1),
            last_activity: AtomicI64::new(now_ms()),
            generation: AtomicU64::new(0),
            unlock_gate: tokio::sync::Mutex::new(()),
            auto_lock_override_ms,
        }
    }

    pub fn vault_path(&self) -> PathBuf {
        self.dir.join(VAULT_FILE)
    }

    fn throttle_path(&self) -> PathBuf {
        self.dir.join(THROTTLE_FILE)
    }

    pub fn touch(&self) {
        self.last_activity.store(now_ms(), Ordering::Relaxed);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Runs `f` on the unlocked vault data.
    fn read<T>(&self, f: impl FnOnce(&VaultData) -> Result<T, UiError>) -> Result<T, UiError> {
        let guard = lock(&self.vault);
        let v = guard.as_ref().ok_or_else(UiError::locked)?;
        f(&v.data)
    }

    /// Runs `f` on the vault data and writes the vault if it succeeds.
    fn write<T>(&self, f: impl FnOnce(&mut VaultData) -> Result<T, UiError>) -> Result<T, UiError> {
        let mut guard = lock(&self.vault);
        let v = guard.as_mut().ok_or_else(UiError::locked)?;
        let before = v.data.clone();
        match f(&mut v.data) {
            Ok(out) => match v.save() {
                Ok(()) => Ok(out),
                Err(e) => {
                    v.data = before;
                    Err(e.into())
                }
            },
            Err(e) => {
                v.data = before;
                Err(e)
            }
        }
    }

    pub fn status(&self) -> Status {
        let throttle = Throttle::load(&self.throttle_path());
        let now = now_ms();
        let guard = lock(&self.vault);
        let (state, detail, settings) = if let Some(v) = guard.as_ref() {
            ("unlocked", None, Some(v.data.settings.clone()))
        } else {
            match vault::inspect(&self.vault_path()) {
                Ok(_) => ("locked", None, None),
                Err(VaultError::Missing) => ("missing", None, None),
                Err(e) => ("unreadable", Some(e.to_string()), None),
            }
        };
        Status {
            vault: state,
            detail,
            version: env!("CARGO_PKG_VERSION"),
            data_dir: self.dir.display().to_string(),
            wait_ms: throttle.wait_ms(now),
            attempts_left: throttle.attempts_left(),
            settings,
        }
    }

    pub async fn create(&self, pin: &str) -> Result<Status, UiError> {
        vault::check_pin(pin)?;
        let _gate = self.unlock_gate.lock().await;
        let path = self.vault_path();
        let pin = pin.to_string();
        let created = tokio::task::spawn_blocking(move || {
            let pin = zeroize::Zeroizing::new(pin);
            UnlockedVault::create(&path, &pin, VaultData::new(now_ms()))
        })
        .await
        .map_err(|e| UiError::new("internal", e.to_string()))??;
        *lock(&self.vault) = Some(created);
        self.touch();
        Ok(self.status())
    }

    pub async fn unlock(&self, pin: &str) -> Result<Status, UiError> {
        let _gate = self.unlock_gate.lock().await;
        if lock(&self.vault).is_some() {
            return Ok(self.status());
        }
        let throttle_path = self.throttle_path();
        let mut throttle = Throttle::load(&throttle_path);
        let wait = throttle.wait_ms(now_ms());
        if wait > 0 {
            return Err(throttled(wait));
        }
        let path = self.vault_path();
        let pin = pin.to_string();
        let opened = tokio::task::spawn_blocking(move || {
            let pin = zeroize::Zeroizing::new(pin);
            UnlockedVault::open(&path, &pin)
        })
        .await
        .map_err(|e| UiError::new("internal", e.to_string()))?;
        match opened {
            Ok(v) => {
                throttle.reset();
                let _ = throttle.save(&throttle_path);
                *lock(&self.vault) = Some(v);
                self.touch();
                Ok(self.status())
            }
            Err(VaultError::WrongPinOrTampered) => Err(wrong_pin(&mut throttle, &throttle_path)),
            Err(e) => Err(e.into()),
        }
    }

    /// Drops every secret held in memory and closes every connection.
    pub fn lock_now(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let vault = lock(&self.vault).take();
        drop(vault);
        for (_, stop) in lock(&self.tails).drain() {
            let _ = stop.send(true);
        }
        let sessions: Vec<Arc<SshSession>> = lock(&self.sessions).drain().map(|(_, s)| s).collect();
        lock(&self.pending).clear();
        lock(&self.views).clear();
        *lock(&self.feed) = Feed::default();
        if !sessions.is_empty() {
            tauri::async_runtime::spawn(async move {
                for s in sessions {
                    s.close().await;
                }
            });
        }
    }

    /// Locks if the vault has been idle past its auto-lock time. Returns whether it locked.
    pub fn auto_lock_check(&self) -> bool {
        let minutes = match lock(&self.vault).as_ref() {
            Some(v) => v.data.settings.auto_lock_minutes,
            None => return false,
        };
        if should_lock(now_ms(), self.last_activity.load(Ordering::Relaxed), minutes, self.auto_lock_override_ms) {
            self.lock_now();
            return true;
        }
        false
    }

    pub async fn change_pin(&self, old_pin: &str, new_pin: &str) -> Result<(), UiError> {
        vault::check_pin(new_pin)?;
        let _gate = self.unlock_gate.lock().await;
        let path = self.vault_path();
        if lock(&self.vault).is_none() {
            return Err(UiError::locked());
        }
        // A wrong old PIN counts against the same throttle as the lock screen, so this form is no
        // faster way to try PINs than unlocking.
        let throttle_path = self.throttle_path();
        let mut throttle = Throttle::load(&throttle_path);
        let wait = throttle.wait_ms(now_ms());
        if wait > 0 {
            return Err(throttled(wait));
        }
        // Re-open with the old PIN first (on a worker thread: Argon2id takes a moment), so a
        // wrong old PIN fails without touching the file.
        let (old, new) = (old_pin.to_string(), new_pin.to_string());
        let reopened = tokio::task::spawn_blocking(move || {
            let (old, new) = (zeroize::Zeroizing::new(old), zeroize::Zeroizing::new(new));
            let mut v = UnlockedVault::open(&path, &old)?;
            v.change_pin(&old, &new)?;
            Ok::<_, VaultError>(v)
        })
        .await
        .map_err(|e| UiError::new("internal", e.to_string()))?;
        let reopened = match reopened {
            Ok(v) => {
                throttle.reset();
                let _ = throttle.save(&throttle_path);
                v
            }
            Err(VaultError::WrongPinOrTampered) => return Err(wrong_pin(&mut throttle, &throttle_path)),
            Err(e) => return Err(e.into()),
        };
        let mut guard = lock(&self.vault);
        match guard.as_mut() {
            Some(current) => {
                // Keep the in-memory data (it may be newer than the file only if a save failed).
                let data = std::mem::replace(&mut current.data, VaultData::new(0));
                *current = reopened;
                current.data = data;
                current.save()?;
                Ok(())
            }
            None => Err(UiError::locked()),
        }
    }

    pub fn overview(&self) -> Result<Overview, UiError> {
        let guard = lock(&self.vault);
        let v = guard.as_ref().ok_or_else(UiError::locked)?;
        let data = &v.data;
        let views = lock(&self.views);
        let servers = data.servers.iter().map(|s| card(s, data, views.get(&s.id))).collect();
        let keys = data.keys.iter().map(|k| KeyView::new(k, data)).collect();
        let p = v.kdf_params();
        let unread = self.feed_view_locked(data).unread;
        Ok(Overview {
            servers,
            keys,
            settings: data.settings.clone(),
            pins: data.pins.clone(),
            feed_unread: unread,
            kdf: format!(
                "Argon2id, {} MiB, {} passes, {} {}",
                p.m_cost_kib / 1024,
                p.t_cost,
                p.p_cost,
                if p.p_cost == 1 { "lane" } else { "lanes" }
            ),
        })
    }

    pub fn save_settings(&self, settings: Settings) -> Result<Settings, UiError> {
        self.write(|d| {
            d.update_settings(settings)?;
            Ok(d.settings.clone())
        })
    }

    pub fn generate_key(&self, label: &str) -> Result<KeyView, UiError> {
        let key = keys::generate(keys::new_id(), label, now_ms())?;
        self.write(move |d| {
            d.add_key(key.clone())?;
            Ok(KeyView::new(&key, d))
        })
    }

    pub fn delete_key(&self, id: &str) -> Result<(), UiError> {
        self.write(|d| Ok(d.remove_key(id)?))
    }

    pub fn save_server(&self, id: Option<&str>, input: ServerInput) -> Result<ServerCard, UiError> {
        let id = match id {
            Some(id) => {
                self.write(|d| {
                    d.update_server(id, input)?;
                    Ok(id.to_string())
                })?;
                self.forget_session(id);
                id.to_string()
            }
            None => {
                let new_id = keys::new_id();
                self.write(|d| {
                    d.add_server(input, new_id.clone(), now_ms())?;
                    Ok(())
                })?;
                new_id
            }
        };
        self.card(&id)
    }

    pub fn delete_server(&self, id: &str) -> Result<(), UiError> {
        self.write(|d| Ok(d.remove_server(id)?))?;
        self.forget_session(id);
        lock(&self.views).remove(id);
        let mut feed = lock(&self.feed);
        feed.items.retain(|(sid, _)| sid != id);
        feed.known.remove(id);
        Ok(())
    }

    /// Closes a server's session and forgets its last state (after an edit or a delete).
    fn forget_session(&self, id: &str) {
        lock(&self.pending).remove(id);
        lock(&self.views).remove(id);
        if let Some(s) = lock(&self.sessions).remove(id) {
            tauri::async_runtime::spawn(async move { s.close().await });
        }
    }

    pub fn card(&self, id: &str) -> Result<ServerCard, UiError> {
        let guard = lock(&self.vault);
        let v = guard.as_ref().ok_or_else(UiError::locked)?;
        let entry = v.data.server(id)?;
        Ok(card(entry, &v.data, lock(&self.views).get(id)))
    }

    fn server_lock(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.server_locks).entry(id.to_string()).or_default().clone()
    }

    fn set_link(&self, id: &str, link: Link) {
        let mut views = lock(&self.views);
        let view = views.entry(id.to_string()).or_default();
        view.link = link;
        view.checked_at = Some(now_ms());
    }

    /// An open session for the server, connecting if needed. Connecting needs a pin unless
    /// `first_contact` is set, in which case an unknown key comes back for confirmation.
    async fn session(&self, id: &str, first_contact: bool) -> Result<Arc<SshSession>, Link> {
        if let Some(s) = lock(&self.sessions).get(id).cloned()
            && !s.is_closed()
        {
            return Ok(s);
        }
        lock(&self.sessions).remove(id);
        let generation = self.generation();
        let prepared = self.read(|d| {
            let entry = d.server(id)?;
            let stored = d.key(&entry.key_id)?;
            let key = keys::load_private(stored)?;
            let pinned = hostkey::find_pin(&d.pins, &entry.host, entry.port).is_some();
            let target = Target { host: entry.host.clone(), port: entry.port, user: entry.user.clone() };
            Ok((target, key, d.pins.clone(), stored.public_openssh.clone(), pinned))
        });
        let (target, key, pins, public_key, pinned) = prepared.map_err(|e| Link::Error { message: e.message })?;
        if !pinned && !first_contact {
            return Err(Link::Idle);
        }
        match ssh::connect(&target, &key, &pins, CONNECT_TIMEOUT).await {
            Ok(session) => {
                let session = Arc::new(session);
                if self.generation() != generation {
                    session.close().await;
                    return Err(Link::Error { message: "the vault was locked".into() });
                }
                lock(&self.pending).remove(id);
                lock(&self.sessions).insert(id.to_string(), session.clone());
                Ok(session)
            }
            Err(e) => {
                if let SshError::UnknownHost(presented) = &e {
                    lock(&self.pending).insert(id.to_string(), presented.clone());
                }
                Err(link_for(e, &public_key))
            }
        }
    }

    /// Connects (first contact allowed), then refreshes.
    pub async fn connect(&self, id: &str) -> Result<ServerCard, UiError> {
        self.refresh_inner(id, true).await
    }

    pub async fn refresh(&self, id: &str) -> Result<ServerCard, UiError> {
        self.refresh_inner(id, false).await
    }

    async fn refresh_inner(&self, id: &str, first_contact: bool) -> Result<ServerCard, UiError> {
        let server_lock = self.server_lock(id);
        let _guard = server_lock.lock().await;
        let generation = self.generation();
        let entry = self.read(|d| Ok(d.server(id)?.clone()))?;
        let session = match self.session(id, first_contact).await {
            Ok(s) => s,
            // A server without a pinned key is only contacted when the user asks; a background
            // refresh leaves its last state (for example a failed first attempt) as it was.
            Err(Link::Idle) => return self.card(id),
            Err(link) => {
                if self.generation() == generation {
                    self.set_link(id, link);
                }
                return self.card(id);
            }
        };
        let known = lock(&self.feed).known.get(id).copied();
        let mut report = monitor::refresh(&session, &entry, known).await;
        if self.generation() != generation {
            return Err(UiError::locked());
        }
        if report.health.is_none() && session.is_closed() {
            lock(&self.sessions).remove(id);
            let message = report.problems.first().cloned().unwrap_or_else(|| "the connection closed".into());
            self.set_link(id, Link::Unreachable { message });
            return self.card(id);
        }
        let deploys = std::mem::take(&mut report.new_deploys);
        self.absorb_deploys(id, report.latest_deploy_seq, deploys);
        {
            let mut views = lock(&self.views);
            let view = views.entry(id.to_string()).or_default();
            view.link = Link::Connected;
            view.report = Some(report);
            view.checked_at = Some(now_ms());
        }
        self.card(id)
    }

    /// Refreshes every server that has a pinned key, all at once.
    pub async fn refresh_all(&self) -> Result<Vec<ServerCard>, UiError> {
        let ids: Vec<String> = self.read(|d| Ok(d.servers.iter().map(|s| s.id.clone()).collect()))?;
        let results = futures_util::future::join_all(ids.iter().map(|id| self.refresh(id))).await;
        if let Some(Err(e)) = results.iter().find(|r| matches!(r, Err(e) if e.code == "locked")) {
            return Err(e.clone());
        }
        self.read(|d| {
            let views = lock(&self.views);
            Ok(d.servers.iter().map(|s| card(s, d, views.get(&s.id))).collect())
        })
    }

    pub async fn disconnect(&self, id: &str) -> Result<ServerCard, UiError> {
        let session = lock(&self.sessions).remove(id);
        if let Some(s) = session {
            s.close().await;
        }
        self.set_link(id, Link::Idle);
        self.card(id)
    }

    /// Pins the key the server presented at the last first contact, if it is the one the user
    /// confirmed, then connects.
    pub async fn trust(&self, id: &str, fingerprint: &str) -> Result<ServerCard, UiError> {
        let presented = lock(&self.pending)
            .get(id)
            .cloned()
            .ok_or_else(|| UiError::new("pin", "There is no host key waiting for confirmation. Connect again."))?;
        self.write(|d| {
            let entry = d.server(id)?.clone();
            hostkey::pin(&mut d.pins, &entry.host, entry.port, &presented, fingerprint, now_ms())?;
            Ok(())
        })?;
        lock(&self.pending).remove(id);
        self.refresh_inner(id, false).await
    }

    /// Removes the pin of a server's address. `fingerprint` must be the pinned one the user saw.
    pub fn forget_pin(&self, id: &str, fingerprint: &str) -> Result<ServerCard, UiError> {
        self.write(|d| {
            let entry = d.server(id)?.clone();
            match hostkey::find_pin(&d.pins, &entry.host, entry.port) {
                Some(p) if p.fingerprint == fingerprint => {}
                Some(_) => return Err(UiError::new("pin", "The pinned key changed since this screen opened. Reopen it.")),
                None => return Err(UiError::new("pin", "This server has no pinned key.")),
            }
            hostkey::forget(&mut d.pins, &entry.host, entry.port);
            Ok(())
        })?;
        // Every server at that address loses its session and state.
        let address = self.read(|d| {
            let e = d.server(id)?;
            Ok((e.host.clone(), e.port))
        })?;
        let same: Vec<String> =
            self.read(|d| Ok(d.servers.iter().filter(|s| (s.host.clone(), s.port) == address).map(|s| s.id.clone()).collect()))?;
        for sid in same {
            self.forget_session(&sid);
        }
        self.card(id)
    }

    pub async fn enroll_agent(&self, id: &str, config_path: Option<&str>) -> Result<ServerCard, UiError> {
        let session = self.session(id, false).await.map_err(link_error)?;
        let token = agent_client::enroll_token(&session, config_path).await?;
        self.write(|d| Ok(d.set_agent_token(id, token)?))?;
        self.refresh(id).await
    }

    pub async fn set_agent_token(&self, id: &str, token: String) -> Result<ServerCard, UiError> {
        self.write(|d| Ok(d.set_agent_token(id, token)?))?;
        self.refresh(id).await
    }

    pub async fn log_sources(&self, id: &str) -> Result<LogSources, UiError> {
        let entry = self.read(|d| Ok(d.server(id)?.clone()))?;
        let session = self.session(id, false).await.map_err(link_error)?;
        let (sources, problem) = monitor::log_sources(&session, &entry).await;
        Ok(LogSources { sources, problem })
    }

    /// Starts following a log; events go to `sink` until [`App::stop_tail`], a lock, or the
    /// receiving side going away.
    pub async fn follow(
        self: &Arc<Self>,
        id: &str,
        source: LogSourceRef,
        lines: u32,
        sink: impl Fn(TailEvent) -> bool + Send + Sync + 'static,
    ) -> Result<u32, UiError> {
        let entry = self.read(|d| Ok(d.server(id)?.clone()))?;
        let session = self.session(id, false).await.map_err(link_error)?;
        let (stop_tx, stop_rx) = watch::channel(false);
        let tail = self.next_tail.fetch_add(1, Ordering::Relaxed);
        lock(&self.tails).insert(tail, stop_tx.clone());
        let app = self.clone();
        tauri::async_runtime::spawn(async move {
            let (tx, mut rx) = mpsc::channel::<TailEvent>(64);
            let forward = async {
                while let Some(event) = rx.recv().await {
                    if !sink(event) {
                        let _ = stop_tx.send(true);
                        break;
                    }
                }
            };
            let follow = async {
                let result = monitor::follow(&session, &entry, &source, lines.clamp(1, 2000), LOG_POLL, tx, stop_rx).await;
                if let Err(e) = result {
                    let _ = stop_tx.send(true);
                    return Some(e.to_string());
                }
                None
            };
            let (_, failure) = tokio::join!(forward, follow);
            if let Some(reason) = failure {
                sink(TailEvent::Ended { reason });
            }
            lock(&app.tails).remove(&tail);
        });
        Ok(tail)
    }

    pub fn stop_tail(&self, tail: u32) {
        if let Some(stop) = lock(&self.tails).remove(&tail) {
            let _ = stop.send(true);
        }
    }

    fn absorb_deploys(&self, id: &str, latest: Option<u64>, events: Vec<DeployEvent>) {
        let mut reset = false;
        {
            let mut feed = lock(&self.feed);
            let known = feed.known.get(id).copied();
            if let (Some(latest), Some(k)) = (latest, known)
                && latest < k
            {
                // The agent's journal started over: forget what came from it before.
                feed.items.retain(|(sid, _)| sid != id);
                feed.known.remove(id);
                reset = true;
            }
            let known = feed.known.get(id).copied();
            let mut max = known.unwrap_or(0);
            for e in events {
                if known.is_none_or(|k| e.seq > k) {
                    max = max.max(e.seq);
                    feed.items.push((id.to_string(), e));
                }
            }
            if latest.is_some() {
                feed.known.insert(id.to_string(), max);
            }
            feed.items.sort_by(|a, b| b.1.at.cmp(&a.1.at).then(b.1.seq.cmp(&a.1.seq)));
            feed.items.truncate(FEED_LIMIT);
        }
        if reset && let Some(v) = lock(&self.vault).as_mut() {
            v.data.deploy_seen.insert(id.to_string(), 0);
        }
    }

    fn feed_view_locked(&self, data: &VaultData) -> FeedView {
        let feed = lock(&self.feed);
        let names: HashMap<&str, &str> = data.servers.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect();
        let items: Vec<FeedItem> = feed
            .items
            .iter()
            .filter_map(|(sid, e)| {
                let name = names.get(sid.as_str())?;
                let seen = data.deploy_seen.get(sid).copied().unwrap_or(0);
                Some(FeedItem { server_id: sid.clone(), server_name: name.to_string(), event: e.clone(), unread: e.seq > seen })
            })
            .collect();
        let unread = items.iter().filter(|i| i.unread).count();
        FeedView { items, unread }
    }

    pub fn feed(&self) -> Result<FeedView, UiError> {
        let guard = lock(&self.vault);
        let v = guard.as_ref().ok_or_else(UiError::locked)?;
        Ok(self.feed_view_locked(&v.data))
    }

    pub fn mark_feed_seen(&self) -> Result<FeedView, UiError> {
        let known: Vec<(String, u64)> = lock(&self.feed).known.iter().map(|(k, v)| (k.clone(), *v)).collect();
        self.write(|d| {
            for (id, seq) in known {
                if d.servers.iter().any(|s| s.id == id) {
                    d.deploy_seen.insert(id, seq);
                }
            }
            Ok(())
        })?;
        self.feed()
    }
}

fn link_error(link: Link) -> UiError {
    match link {
        Link::Idle => UiError::new("not_connected", "Connect to this server first."),
        Link::UnknownHost { .. } => UiError::new("not_connected", "Confirm the server's host key first."),
        Link::Mismatch { .. } => UiError::new("blocked", "The server's host key changed; the connection is blocked."),
        Link::AuthRejected { .. } => UiError::new("auth", "The server refused the key."),
        Link::Unreachable { message } => UiError::new("unreachable", message),
        Link::Certificate => UiError::new("ssh", "The server presented a host certificate, which Ronin Pocket does not accept."),
        Link::Error { message } => UiError::new("ssh", message),
        Link::Connected => UiError::new("internal", "connected"),
    }
}

fn card(entry: &ServerEntry, data: &VaultData, view: Option<&View>) -> ServerCard {
    let default = View::default();
    let view = view.unwrap_or(&default);
    let pin = hostkey::find_pin(&data.pins, &entry.host, entry.port).map(|p| PinView {
        algorithm: p.algorithm.clone(),
        fingerprint: p.fingerprint.clone(),
        grouped: hostkey::grouped(&p.fingerprint),
        pinned_at: p.pinned_at,
    });
    let key_label = data.keys.iter().find(|k| k.id == entry.key_id).map(|k| k.label.clone()).unwrap_or_default();
    ServerCard {
        id: entry.id.clone(),
        name: entry.name.clone(),
        host: entry.host.clone(),
        port: entry.port,
        user: entry.user.clone(),
        key_id: entry.key_id.clone(),
        key_label,
        agent_port: entry.agent.as_ref().map(|a| a.port),
        agent_enrolled: entry.agent.as_ref().is_some_and(|a| a.token.is_some()),
        log_files: entry.log_files.clone(),
        units: entry.units.clone(),
        pin,
        stale: view.report.is_some() && view.link != Link::Connected,
        link: view.link.clone(),
        report: view.report.clone(),
        checked_at: view.checked_at,
    }
}

/// The folder holding the vault: `RONIN_POCKET_DATA_DIR` when set (tests, portable use), else
/// the platform's app-data folder.
pub fn data_dir(env_value: Option<std::ffi::OsString>, platform_default: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match env_value.filter(|v| !v.is_empty()) {
        Some(v) => Some(PathBuf::from(v)),
        None => platform_default(),
    }
}

/// `WIDTHxHEIGHT` in logical pixels, within sane bounds.
pub fn parse_window_size(value: &str) -> Option<(f64, f64)> {
    let (w, h) = value.trim().split_once(['x', 'X'])?;
    let (w, h): (u32, u32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    ((240..=2000).contains(&w) && (400..=2000).contains(&h)).then_some((f64::from(w), f64::from(h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_lock_decision() {
        let minute = 60_000;
        assert!(!should_lock(10 * minute, 6 * minute, 5, None));
        assert!(should_lock(11 * minute, 6 * minute, 5, None));
        // An override only shortens the delay, and never below one second.
        assert!(should_lock(6 * minute + 2000, 6 * minute, 5, Some(1500)));
        assert!(!should_lock(6 * minute + 500, 6 * minute, 5, Some(10)));
        assert!(!should_lock(8 * minute, 6 * minute, 5, Some(60 * minute)));
        // A clock that went backwards does not lock.
        assert!(!should_lock(5 * minute, 6 * minute, 5, None));
    }

    #[test]
    fn window_size_parsing() {
        assert_eq!(parse_window_size("390x844"), Some((390.0, 844.0)));
        assert_eq!(parse_window_size(" 412X915 "), Some((412.0, 915.0)));
        assert_eq!(parse_window_size("10x10"), None);
        assert_eq!(parse_window_size("390"), None);
        assert_eq!(parse_window_size("ax b"), None);
    }

    #[test]
    fn data_dir_prefers_the_variable() {
        let d = data_dir(Some("C:/x".into()), || Some(PathBuf::from("C:/default")));
        assert_eq!(d, Some(PathBuf::from("C:/x")));
        let d = data_dir(Some("".into()), || Some(PathBuf::from("C:/default")));
        assert_eq!(d, Some(PathBuf::from("C:/default")));
    }

    /// A fresh folder under the repository's `.scratch/test-tmp`, removed when the test ends or fails.
    /// Declare it before the `App`, so the app (and its open files) goes first.
    fn scratch(name: &str) -> pocket_proto::testdir::TestDir {
        pocket_proto::testdir::TestDir::new(&format!("app-{name}"))
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    #[test]
    fn create_lock_unlock_and_throttle() {
        let dir = scratch("unlock");
        let app = App::new(dir.to_path_buf(), None);
        assert_eq!(app.status().vault, "missing");
        rt().block_on(async {
            assert_eq!(app.create("12345").await.unwrap_err().code, "weak_pin");
            assert_eq!(app.create("246810").await.unwrap().vault, "unlocked");
            let key = app.generate_key("phone").unwrap();
            assert!(key.public_openssh.starts_with("ssh-ed25519 "));
            app.lock_now();
            assert_eq!(app.status().vault, "locked");
            assert_eq!(app.overview().unwrap_err().code, "locked");
            for i in 0..5 {
                let e = app.unlock("000000").await.unwrap_err();
                assert_eq!(e.code, "wrong_pin", "attempt {i}");
            }
            // The sixth try is refused before the vault is even read.
            let e = app.unlock("246810").await.unwrap_err();
            assert_eq!(e.code, "throttled");
            assert!(e.wait_ms.unwrap() > 20_000);
        });
        // A restarted app still waits: the throttle lives on disk.
        let again = App::new(dir.to_path_buf(), None);
        assert!(again.status().wait_ms > 0);
        // Once the wait is over the right PIN works and resets the count.
        let mut t = Throttle::load(&dir.join(THROTTLE_FILE));
        t.last_failure_ms -= 3_600_000;
        t.save(&dir.join(THROTTLE_FILE)).unwrap();
        rt().block_on(async {
            assert_eq!(again.unlock("246810").await.unwrap().vault, "unlocked");
            assert_eq!(again.overview().unwrap().keys.len(), 1);
        });
        assert_eq!(Throttle::load(&dir.join(THROTTLE_FILE)).failures, 0);
    }

    #[test]
    fn change_pin_counts_wrong_old_pins() {
        let dir = scratch("change-pin");
        let app = App::new(dir.to_path_buf(), None);
        rt().block_on(async {
            app.create("112233").await.unwrap();
            for i in 0..5 {
                assert_eq!(app.change_pin("000000", "445566").await.unwrap_err().code, "wrong_pin", "attempt {i}");
            }
            // The lock screen's throttle: the sixth try waits, even with the right PIN.
            let e = app.change_pin("112233", "445566").await.unwrap_err();
            assert_eq!(e.code, "throttled");
            assert!(e.wait_ms.unwrap() > 20_000);
            let mut t = Throttle::load(&dir.join(THROTTLE_FILE));
            t.last_failure_ms -= 3_600_000;
            t.save(&dir.join(THROTTLE_FILE)).unwrap();
            // After the wait the right PIN changes it and clears the count.
            app.change_pin("112233", "445566").await.unwrap();
            assert_eq!(Throttle::load(&dir.join(THROTTLE_FILE)).failures, 0);
            app.lock_now();
            assert_eq!(app.unlock("112233").await.unwrap_err().code, "wrong_pin");
            assert_eq!(app.unlock("445566").await.unwrap().vault, "unlocked");
        });
    }

    #[test]
    fn a_failed_edit_leaves_the_vault_unchanged() {
        let dir = scratch("rollback");
        let app = App::new(dir.to_path_buf(), None);
        rt().block_on(async { app.create("135790").await.unwrap() });
        let key = app.generate_key("laptop").unwrap();
        let input = ServerInput {
            name: "web".into(),
            host: "127.0.0.1".into(),
            port: 22,
            user: "deploy".into(),
            key_id: key.id.clone(),
            agent_port: Some(47261),
            log_files: vec![],
            units: vec![],
        };
        let card = app.save_server(None, input.clone()).unwrap();
        assert_eq!(card.link, Link::Idle);
        let bad = ServerInput { host: "bad host;rm".into(), ..input };
        assert_eq!(app.save_server(Some(&card.id), bad).unwrap_err().code, "invalid");
        assert_eq!(app.card(&card.id).unwrap().host, "127.0.0.1");
        assert_eq!(app.delete_key(&key.id).unwrap_err().code, "in_use");
        // Forgetting a pin that does not exist is refused.
        assert_eq!(app.forget_pin(&card.id, "SHA256:x").unwrap_err().code, "pin");
        // Trusting with nothing pending is refused.
        let e = rt().block_on(app.trust(&card.id, "SHA256:x")).unwrap_err();
        assert_eq!(e.code, "pin");
    }

    #[test]
    fn auto_lock_drops_the_vault() {
        let dir = scratch("autolock");
        let app = App::new(dir.to_path_buf(), Some(1000));
        rt().block_on(async { app.create("864200").await.unwrap() });
        assert!(!app.auto_lock_check());
        app.last_activity.store(now_ms() - 5_000, Ordering::Relaxed);
        assert!(app.auto_lock_check());
        assert_eq!(app.status().vault, "locked");
    }

    #[test]
    fn deploy_feed_tracks_unread_and_journal_resets() {
        let dir = scratch("feed");
        let app = App::new(dir.to_path_buf(), None);
        rt().block_on(async { app.create("975310").await.unwrap() });
        let key = app.generate_key("k").unwrap();
        let input = ServerInput {
            name: "api".into(),
            host: "127.0.0.1".into(),
            port: 22,
            user: "u".into(),
            key_id: key.id,
            agent_port: Some(47261),
            log_files: vec![],
            units: vec![],
        };
        let id = app.save_server(None, input).unwrap().id;
        let ev = |seq: u64| DeployEvent {
            seq,
            at: 1000 + seq as i64,
            project: "shop".into(),
            environment: "production".into(),
            version: format!("1.0.{seq}"),
            status: pocket_core::proto::DeployStatus::Succeeded,
            commit: None,
            message: String::new(),
            actor: None,
        };
        app.absorb_deploys(&id, Some(2), vec![ev(1), ev(2)]);
        let f = app.feed().unwrap();
        assert_eq!((f.items.len(), f.unread), (2, 2));
        assert_eq!(f.items[0].event.seq, 2, "newest first");
        app.mark_feed_seen().unwrap();
        assert_eq!(app.feed().unwrap().unread, 0);
        // A repeat of known events is ignored; a new one is unread.
        app.absorb_deploys(&id, Some(3), vec![ev(2), ev(3)]);
        let f = app.feed().unwrap();
        assert_eq!((f.items.len(), f.unread), (3, 1));
        // The agent's journal started over at 1: old items go, the new one is unread.
        app.absorb_deploys(&id, Some(1), vec![ev(1)]);
        let f = app.feed().unwrap();
        assert_eq!((f.items.len(), f.unread), (1, 1));
    }
}
