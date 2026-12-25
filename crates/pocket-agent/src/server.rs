//! The status API: one request per connection, every route behind the bearer token.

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

/// Accepts connections until `shutdown` turns true. Connections over the limit are closed at once.
pub async fn serve(state: Arc<State>, listener: TcpListener, mut shutdown: watch::Receiver<bool>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { continue };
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
