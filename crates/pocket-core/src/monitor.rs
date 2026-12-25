//! One refresh of a connected server, and following one of its logs.
//!
//! With an enrolled agent, everything comes from its API through the SSH tunnel. Without one (or
//! when the agent fails), health comes from [`crate::agentless::HEALTH_SCRIPT`] and services from
//! `systemctl`. Partial failures are reported in `problems`, never hidden.

use std::time::Duration;

use pocket_proto::{AgentInfo, DeployEvent, Health, LogLine, ProjectStatus, Sample, ServiceStatus, now_ms};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::agent_client::{AgentError, AgentOverSsh};
use crate::agentless;
use crate::ssh::{SshError, SshSession, StreamEvent};
use crate::store::ServerEntry;

const EXEC_LIMIT: usize = 512 * 1024;
const EXEC_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServerReport {
    pub health: Option<Health>,
    pub history: Vec<Sample>,
    pub services: Vec<ServiceStatus>,
    pub projects: Vec<ProjectStatus>,
    pub agent: Option<AgentInfo>,
    /// Deploy events newer than the `deploys_after` given to [`refresh`].
    pub new_deploys: Vec<DeployEvent>,
    pub latest_deploy_seq: Option<u64>,
    pub problems: Vec<String>,
    pub refreshed_at: i64,
}

async fn agentless_health(session: &SshSession) -> Result<Health, String> {
    let out = session
        .exec(agentless::HEALTH_SCRIPT, EXEC_LIMIT, EXEC_TIMEOUT)
        .await
        .map_err(|e| format!("health commands: {e}"))?;
    agentless::parse_health(&out.stdout_text(), now_ms()).map_err(|e| e.to_string())
}

async fn agentless_services(session: &SshSession, entry: &ServerEntry) -> Result<Vec<ServiceStatus>, String> {
    if entry.units.is_empty() {
        return Ok(Vec::new());
    }
    let command = agentless::systemctl_command(&entry.units).map_err(|e| e.to_string())?;
    let out = session.exec(&command, EXEC_LIMIT, EXEC_TIMEOUT).await.map_err(|e| format!("systemctl: {e}"))?;
    Ok(agentless::parse_systemctl(&entry.units, &out.stdout_text(), now_ms()))
}

/// How many past deploy events a first refresh fetches when the app has none of a server's yet.
pub const RECENT_DEPLOYS: u64 = 30;

/// Refreshes one server over an open session. `deploys_after` is the last deploy event the app
/// already holds; `None` fetches the most recent [`RECENT_DEPLOYS`] events instead.
pub async fn refresh(session: &SshSession, entry: &ServerEntry, deploys_after: Option<u64>) -> ServerReport {
    let mut report = ServerReport { refreshed_at: now_ms(), ..Default::default() };
    let mut agent_ok = false;
    if let Some(link) = &entry.agent {
        match &link.token {
            None => report.problems.push("agent: no token yet (enrol it from the server screen)".into()),
            Some(token) => {
                let agent = AgentOverSsh { session, port: link.port, token };
                match agent.snapshot().await {
                    Ok(s) => {
                        agent_ok = true;
                        report.latest_deploy_seq = Some(s.latest_deploy_seq);
                        report.health = Some(s.health);
                        report.history = s.history;
                        report.services = s.services;
                        report.projects = s.projects;
                        report.agent = Some(s.agent);
                        let after = deploys_after.unwrap_or(s.latest_deploy_seq.saturating_sub(RECENT_DEPLOYS));
                        if s.latest_deploy_seq > after {
                            match agent.deploys(after, 50).await {
                                Ok(list) => report.new_deploys = list.events,
                                Err(e) => report.problems.push(format!("agent deploys: {e}")),
                            }
                        }
                    }
                    Err(e) => report.problems.push(format!("agent: {e}")),
                }
            }
        }
    }
    if !agent_ok {
        match agentless_health(session).await {
            Ok(h) => report.health = Some(h),
            Err(e) => report.problems.push(e),
        }
        match agentless_services(session, entry).await {
            Ok(s) => report.services = s,
            Err(e) => report.problems.push(e),
        }
    }
    report
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogVia {
    /// Read by pocket-agent from its configured files.
    Agent,
    /// `tail -F` over SSH exec.
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogSourceRef {
    pub name: String,
    pub via: LogVia,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TailEvent {
    Lines { lines: Vec<LogLine> },
    Notice { text: String },
    Ended { reason: String },
}

/// Log sources of a server: the agent's (when enrolled) followed by the SSH-tailed files.
pub async fn log_sources(session: &SshSession, entry: &ServerEntry) -> (Vec<LogSourceRef>, Option<String>) {
    let mut out = Vec::new();
    let mut problem = None;
    if let Some(link) = &entry.agent
        && let Some(token) = &link.token
    {
        let agent = AgentOverSsh { session, port: link.port, token };
        match agent.log_sources().await {
            Ok(list) => out.extend(list.into_iter().take(64).map(|s| LogSourceRef { name: s.name, via: LogVia::Agent })),
            Err(e) => problem = Some(format!("agent log list: {e}")),
        }
    }
    for f in &entry.log_files {
        if !out.iter().any(|s| s.name == f.name) {
            out.push(LogSourceRef { name: f.name.clone(), via: LogVia::Ssh });
        }
    }
    (out, problem)
}

/// Follows a log until `stop` turns true or `sink` is dropped. The first batch holds the last
/// `initial_lines` lines.
pub async fn follow(
    session: &SshSession,
    entry: &ServerEntry,
    source: &LogSourceRef,
    initial_lines: u32,
    poll: Duration,
    sink: mpsc::Sender<TailEvent>,
    stop: watch::Receiver<bool>,
) -> Result<(), SshError> {
    match source.via {
        LogVia::Ssh => follow_ssh(session, entry, &source.name, initial_lines, sink, stop).await,
        LogVia::Agent => follow_agent(session, entry, &source.name, initial_lines, poll, sink, stop).await,
    }
}

async fn follow_ssh(
    session: &SshSession,
    entry: &ServerEntry,
    name: &str,
    initial_lines: u32,
    sink: mpsc::Sender<TailEvent>,
    stop: watch::Receiver<bool>,
) -> Result<(), SshError> {
    let Some(file) = entry.log_files.iter().find(|f| f.name == name) else {
        let _ = sink.send(TailEvent::Ended { reason: format!("no log named {name} on this server") }).await;
        return Ok(());
    };
    let command = match agentless::tail_command(&file.path, initial_lines) {
        Ok(c) => c,
        Err(e) => {
            let _ = sink.send(TailEvent::Ended { reason: e.to_string() }).await;
            return Ok(());
        }
    };
    let (tx, mut rx) = mpsc::channel::<StreamEvent>(64);
    let forward = async {
        while let Some(event) = rx.recv().await {
            let mapped = match event {
                StreamEvent::Lines(lines) => TailEvent::Lines { lines: agentless::to_log_lines(&lines.join("\n")) },
                StreamEvent::Stderr(text) => TailEvent::Notice { text: pocket_proto::validate::make_visible(text.trim()) },
                StreamEvent::Exit(code) => TailEvent::Ended {
                    reason: match code {
                        Some(0) | None => "the log command ended".into(),
                        Some(c) => format!("the log command ended with status {c}"),
                    },
                },
            };
            if sink.send(mapped).await.is_err() {
                break;
            }
        }
    };
    let (result, ()) = tokio::join!(session.stream_lines(&command, tx, stop), forward);
    result
}

async fn follow_agent(
    session: &SshSession,
    entry: &ServerEntry,
    name: &str,
    initial_lines: u32,
    poll: Duration,
    sink: mpsc::Sender<TailEvent>,
    mut stop: watch::Receiver<bool>,
) -> Result<(), SshError> {
    let Some((port, token)) = entry.agent.as_ref().and_then(|a| a.token.as_ref().map(|t| (a.port, t.clone()))) else {
        let _ = sink.send(TailEvent::Ended { reason: "this server has no enrolled agent".into() }).await;
        return Ok(());
    };
    let agent = AgentOverSsh { session, port, token: &token };
    let mut cursor: Option<String> = None;
    loop {
        match agent.logs(name, initial_lines, cursor.as_deref()).await {
            Ok(chunk) => {
                if chunk.rotated {
                    let _ = sink.send(TailEvent::Notice { text: "the log was rotated or truncated; reading from its start".into() }).await;
                }
                if chunk.skipped_bytes > 0 {
                    let kib = chunk.skipped_bytes.div_ceil(1024);
                    let _ = sink.send(TailEvent::Notice { text: format!("{kib} KiB of log skipped (it grew faster than it was read)") }).await;
                }
                cursor = Some(chunk.cursor);
                let lines: Vec<LogLine> = chunk
                    .lines
                    .into_iter()
                    .take(2000)
                    .map(|l| {
                        let text: String = pocket_proto::validate::make_visible(&l.text).chars().take(2000).collect();
                        LogLine { level: l.level.or_else(|| agentless::classify(&text)), text }
                    })
                    .collect();
                if !lines.is_empty() && sink.send(TailEvent::Lines { lines }).await.is_err() {
                    return Ok(());
                }
            }
            Err(AgentError::Ssh(e)) => return Err(e),
            Err(e) => {
                let _ = sink.send(TailEvent::Ended { reason: e.to_string() }).await;
                return Ok(());
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(poll) => {}
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    return Ok(());
                }
            }
        }
        if sink.is_closed() {
            return Ok(());
        }
    }
}
