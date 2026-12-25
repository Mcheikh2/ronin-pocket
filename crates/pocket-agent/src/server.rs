//! The status API: one request per connection, every route behind the bearer token.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use pocket_proto::http::{self, Limits, Request};
use pocket_proto::{API_VERSION, AgentInfo, ApiError, DeployInput, DeployList, Health, LogSourceInfo, ServiceStatus, Snapshot, now_ms};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, RwLock, Semaphore, watch};

use crate::collect::{Collector, History};
use crate::config::Config;
use crate::deploys::Journal;
use crate::{checks, logs, token};

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 32;

pub struct State {
    pub config: Config,
    pub token: String,
    pub collector: Arc<Mutex<Collector>>,
    pub health: RwLock<Option<Health>>,
    pub history: Mutex<History>,
    pub services: RwLock<Vec<ServiceStatus>>,
    pub journal: Mutex<Journal>,
}

impl State {
    pub fn new(config: Config, token: String, journal: Journal) -> Result<State, String> {
        let history = History::new(config.history_samples);
        Ok(State {
            collector: Arc::new(Mutex::new(Collector::new()?)),
            config,
            token,
            health: RwLock::new(None),
            history: Mutex::new(history),
            services: RwLock::new(Vec::new()),
            journal: Mutex::new(journal),
        })
    }

    pub async fn sample(&self) {
        let mut h = self.collector.lock().await.read();
        if let Some(name) = &self.config.hostname {
            h.hostname = name.clone();
        }
        self.history.lock().await.push_health(&h);
        *self.health.write().await = Some(h);
    }

    pub async fn run_checks(&self) {
        let results = checks::check_all(&self.config.services, &self.collector).await;
        *self.services.write().await = results;
    }

    fn info(&self, hostname: &str) -> AgentInfo {
        AgentInfo {
            agent_version: env!("CARGO_PKG_VERSION").to_string(),
            api_version: API_VERSION,
            hostname: hostname.to_string(),
            label: self.config.label.clone(),
        }
    }

    pub async fn snapshot(&self) -> Option<Snapshot> {
        let health = self.health.read().await.clone()?;
        let services = self.services.read().await.clone();
        let journal = self.journal.lock().await;
        Some(Snapshot {
            agent: self.info(&health.hostname),
            projects: journal.projects(&self.config.projects, &services),
            latest_deploy_seq: journal.latest_seq(),
            history: self.history.lock().await.to_vec(),
            health,
            services,
        })
    }
}

/// Starts the sampler, the service checker and the spool reader.
pub fn spawn_background(state: Arc<State>, shutdown: watch::Receiver<bool>) {
    let s = state.clone();
    let mut stop = shutdown.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(s.config.sample_interval_secs));
        loop {
            tokio::select! { _ = tick.tick() => s.sample().await, _ = stop.changed() => return }
        }
    });
    let s = state.clone();
    let mut stop = shutdown.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(s.config.check_interval_secs));
        loop {
            tokio::select! { _ = tick.tick() => s.run_checks().await, _ = stop.changed() => return }
        }
    });
    let s = state;
    let mut stop = shutdown;
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let mut j = s.journal.lock().await;
                    if j.ingest_spool() > 0 || !j.warnings.is_empty() {
                        for w in j.warnings.drain(..) {
                            eprintln!("pocket-agent: {w}");
                        }
                    }
                }
                _ = stop.changed() => return,
            }
        }
    });
}

fn json<T: Serialize>(status: u16, value: &T) -> (u16, Vec<u8>) {
    (status, serde_json::to_vec(value).unwrap_or_else(|_| b"{\"error\":\"encoding failed\"}".to_vec()))
}

fn error(status: u16, message: &str) -> (u16, Vec<u8>) {
    json(status, &ApiError { error: message.to_string() })
}

fn number<T: std::str::FromStr>(req: &Request, name: &str, default: T) -> Result<T, (u16, Vec<u8>)> {
    match req.query_param(name) {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| error(400, &format!("{name} must be a number"))),
    }
}

pub async fn route(state: &State, req: &Request) -> (u16, Vec<u8>) {
    if !token::authorized(&state.token, req.header("authorization")) {
        return error(401, "unauthorized");
    }
    let path = req.path.as_str();
    match (req.method.as_str(), path) {
        ("GET", "/v1/snapshot") => match state.snapshot().await {
            Some(s) => json(200, &s),
            None => error(503, "the first reading is not ready yet"),
        },
        ("GET", "/v1/health") => match state.health.read().await.clone() {
            Some(h) => json(200, &h),
            None => error(503, "the first reading is not ready yet"),
        },
        ("GET", "/v1/history") => json(200, &state.history.lock().await.to_vec()),
        ("GET", "/v1/services") => json(200, &*state.services.read().await),
        ("GET", "/v1/projects") => {
            let services = state.services.read().await.clone();
            json(200, &state.journal.lock().await.projects(&state.config.projects, &services))
        }
        ("GET", "/v1/deploys") => {
            let after = match number(req, "after", 0u64) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let limit = match number(req, "limit", 100usize) {
                Ok(v) => v.clamp(1, 500),
                Err(e) => return e,
            };
            let j = state.journal.lock().await;
            json(200, &DeployList { events: j.after(after, limit), latest_seq: j.latest_seq() })
        }
        ("POST", "/v1/deploys") => {
            let input: DeployInput = match serde_json::from_slice(&req.body) {
                Ok(i) => i,
                Err(e) => return error(400, &format!("not a deploy event: {e}")),
            };
            match state.journal.lock().await.record(input, now_ms()) {
                Ok(event) => json(201, &event),
                Err(e) => error(400, &e),
            }
        }
        ("GET", "/v1/logs") => {
            let list: Vec<LogSourceInfo> = state
                .config
                .logs
                .iter()
                .map(|l| {
                    let meta = std::fs::metadata(&l.path).ok();
                    LogSourceInfo { name: l.name.clone(), exists: meta.is_some(), size_bytes: meta.map(|m| m.len()) }
                })
                .collect();
            json(200, &list)
        }
        ("GET", p) if p.starts_with("/v1/logs/") => {
            let name = &p["/v1/logs/".len()..];
            let Some(log) = state.config.logs.iter().find(|l| l.name == name) else {
                return error(404, "no log with that name");
            };
            let lines = match number(req, "lines", 200u32) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let path = log.path.clone();
            let name = log.name.clone();
            let cursor = req.query_param("cursor").map(str::to_string);
            let read = tokio::task::spawn_blocking(move || logs::read(&name, &path, lines, cursor.as_deref())).await;
            match read {
                Ok(Ok(chunk)) => json(200, &chunk),
                Ok(Err(logs::LogError::BadCursor)) => error(400, "invalid cursor"),
                Ok(Err(logs::LogError::Io(e))) if e.kind() == std::io::ErrorKind::NotFound => {
                    error(404, "the log file does not exist (yet)")
                }
                Ok(Err(logs::LogError::Io(_))) => error(500, "cannot read the log file"),
                Err(_) => error(500, "log reader failed"),
            }
        }
        ("GET", "/v1/info") => {
            let host = state.health.read().await.as_ref().map(|h| h.hostname.clone()).unwrap_or_default();
            json(200, &state.info(&host))
        }
        (_, "/v1/snapshot" | "/v1/health" | "/v1/history" | "/v1/services" | "/v1/projects" | "/v1/deploys" | "/v1/logs" | "/v1/info") => {
            error(405, "method not allowed")
        }
        _ => error(404, "no such endpoint"),
    }
}

async fn connection(state: Arc<State>, mut stream: TcpStream) {
    let request = tokio::time::timeout(READ_TIMEOUT, http::read_request(&mut stream, Limits::REQUEST)).await;
    let (status, body) = match request {
        Err(_) => error(400, "request timed out"),
        Ok(Err(http::HttpError::TooLarge(what))) => error(413, &format!("{what} too large")),
        Ok(Err(http::HttpError::Incomplete | http::HttpError::Io(_))) => return,
        Ok(Err(e)) => error(400, &e.to_string()),
        Ok(Ok(req)) => route(&state, &req).await,
    };
    let _ = tokio::time::timeout(READ_TIMEOUT, stream.write_all(&http::encode_response(status, &body))).await;
    let _ = stream.shutdown().await;
}

/// Where the accept loop takes connections from: the TCP listener, or a stand-in in tests.
pub(crate) trait Accept {
    fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send;
}

impl Accept for TcpListener {
    fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send {
        TcpListener::accept(self)
    }
}

/// How long to wait after a failed accept. An error that concerns only the one connection (it was
/// reset or aborted before it was taken) is retried at once. Anything else, such as running out of
/// file handles, fails again at once, so retrying without a pause would keep a core busy: the loop
/// waits 50 ms, doubling with every failure in a row up to 1 s.
fn accept_pause(e: &io::Error, failures_in_a_row: u32) -> Duration {
    use io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset, Interrupted};
    if matches!(e.kind(), ConnectionAborted | ConnectionReset | ConnectionRefused | Interrupted) {
        return Duration::ZERO;
    }
    Duration::from_millis(50u64 << failures_in_a_row.min(5)).min(Duration::from_secs(1))
}

/// Accepts connections until `shutdown` turns true. Connections over the limit are closed at once.
pub async fn serve(state: Arc<State>, listener: TcpListener, shutdown: watch::Receiver<bool>) {
    serve_from(state, &listener, shutdown).await
}

pub(crate) async fn serve_from<A: Accept>(state: Arc<State>, listener: &A, mut shutdown: watch::Receiver<bool>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut failures_in_a_row = 0u32;
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, peer) = match accepted {
                    Ok(connection) => {
                        failures_in_a_row = 0;
                        connection
                    }
                    Err(e) => {
                        let pause = accept_pause(&e, failures_in_a_row);
                        if pause.is_zero() {
                            continue;
                        }
                        if failures_in_a_row == 0 {
                            eprintln!("pocket-agent: cannot accept connections ({e}); retrying with pauses of up to 1 s");
                        }
                        failures_in_a_row = failures_in_a_row.saturating_add(1);
                        tokio::select! {
                            _ = tokio::time::sleep(pause) => continue,
                            _ = shutdown.changed() => return,
                        }
                    }
                };
                if !peer.ip().is_loopback() {
                    continue;
                }
                let Ok(permit) = slots.clone().try_acquire_owned() else { continue };
                let state = state.clone();
                tokio::spawn(async move {
                    connection(state, stream).await;
                    drop(permit);
                });
            }
            _ = shutdown.changed() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Fails every accept, as a listener does when the process has run out of file handles.
    struct FailingListener {
        calls: AtomicUsize,
    }

    impl Accept for FailingListener {
        fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send {
            self.calls.fetch_add(1, Ordering::Relaxed);
            async {
                // A real listener hands control back to the scheduler now and then; so does this one,
                // so the test's own timer can run even while the loop retries.
                tokio::task::yield_now().await;
                Err(io::Error::other("too many open files (test)"))
            }
        }
    }

    fn test_state(dir: &std::path::Path) -> Arc<State> {
        let config = Config::parse("", &dir.join("agent.toml")).unwrap();
        let journal = Journal::open(&dir.join("data")).unwrap();
        Arc::new(State::new(config, "a".repeat(64), journal).unwrap())
    }

    #[tokio::test]
    async fn a_failing_accept_is_retried_after_a_pause_not_in_a_tight_loop() {
        let dir = pocket_proto::testdir::TestDir::new("agent-accept");
        let state = test_state(&dir);
        let listener = Arc::new(FailingListener { calls: AtomicUsize::new(0) });
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn({
            let listener = listener.clone();
            async move { serve_from(state, &*listener, stopped).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("the loop stops on shutdown, also while it waits").unwrap();
        let calls = listener.calls.load(Ordering::Relaxed);
        eprintln!("accept attempts in 300 ms: {calls}");
        assert!(calls <= 5, "the accept loop tried {calls} times in 300 ms");
    }

    #[test]
    fn pauses_grow_to_a_second_and_connection_errors_retry_at_once() {
        let other = io::Error::other("out of handles");
        let pauses: Vec<u128> = (0..8).map(|n| accept_pause(&other, n).as_millis()).collect();
        assert_eq!(pauses, [50, 100, 200, 400, 800, 1000, 1000, 1000]);
        let reset = io::Error::from(io::ErrorKind::ConnectionReset);
        assert_eq!(accept_pause(&reset, 7), Duration::ZERO);
    }
}
