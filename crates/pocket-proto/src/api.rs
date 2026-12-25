//! Types of the pocket-agent status API (version 1), shared by the agent, the app core and the tests.
//!
//! Every value that reaches the phone from a server is untrusted: the app validates sizes and renders
//! text without interpreting it. Timestamps are Unix milliseconds (UTC).

use serde::{Deserialize, Serialize};

/// Version of this API. The agent reports it in [`AgentInfo`]; the app refuses newer major versions.
pub const API_VERSION: u32 = 1;

/// Where a health reading came from. Shown in the app, so scripted test data is always labelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Collected by pocket-agent on the server.
    Agent,
    /// Parsed from standard commands run over SSH (no agent installed).
    SshCommands,
    /// Canned output of the Ronin Pocket test server: not a real machine.
    Fixture,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    /// Busy share of all cores over the last sample window, 0 to 100. None until two samples exist.
    pub usage_pct: Option<f32>,
    pub cores: u32,
    /// 1, 5 and 15 minute load averages; None where the OS has none (Windows).
    pub load: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    pub mount: String,
    pub filesystem: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub hostname: String,
    pub os: String,
    pub uptime_s: u64,
    pub cpu: Cpu,
    pub memory: Memory,
    pub disks: Vec<Disk>,
    pub collected_at: i64,
    pub source: Source,
}

/// One point of the agent's short metric history (for the live charts).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub at: i64,
    pub cpu_pct: f32,
    pub mem_pct: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// A TCP connect to host:port succeeds.
    Tcp,
    /// An HTTP GET to a plain http:// URL answers 2xx or 3xx.
    Http,
    /// A process with this exact name is running.
    Process,
    /// `systemctl is-active <unit>` answers "active" (Linux with systemd only).
    Systemd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Up,
    Down,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub name: String,
    pub kind: ServiceKind,
    pub target: String,
    pub state: ServiceState,
    /// Short reason, for example "connection refused" or "HTTP 503".
    pub detail: String,
    pub latency_ms: Option<u32>,
    pub checked_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployStatus {
    Started,
    Succeeded,
    Failed,
    RolledBack,
}

impl DeployStatus {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "started" => Some(Self::Started),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "rolled_back" | "rolled-back" => Some(Self::RolledBack),
            _ => None,
        }
    }
}

/// What a deploy script sends (`pocket-agent notify deploy ...` or POST /v1/deploys).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployInput {
    pub project: String,
    #[serde(default = "default_environment")]
    pub environment: String,
    pub version: String,
    pub status: DeployStatus,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub actor: Option<String>,
}

fn default_environment() -> String {
    "production".to_string()
}

/// A recorded deploy event. `seq` grows by one per event on one agent and never repeats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeployEvent {
    pub seq: u64,
    pub at: i64,
    pub project: String,
    pub environment: String,
    pub version: String,
    pub status: DeployStatus,
    pub commit: Option<String>,
    pub message: String,
    pub actor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    /// Last deploy succeeded and every linked service is up.
    Live,
    /// A deploy has started and not finished.
    Deploying,
    /// The last deploy failed or was rolled back.
    Failed,
    /// Deployed, but a linked service is down or unknown.
    Degraded,
    /// No deploy recorded yet.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectStatus {
    pub name: String,
    pub environment: String,
    pub state: ProjectState,
    /// Version of the last successful deploy.
    pub version: Option<String>,
    pub commit: Option<String>,
    pub last_deploy: Option<DeployEvent>,
    pub services: Vec<String>,
    pub logs: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub text: String,
    pub level: Option<LogLevel>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogSourceInfo {
    pub name: String,
    pub exists: bool,
    pub size_bytes: Option<u64>,
}

/// A piece of a log file. `cursor` is opaque to the app: pass it back to read what came after.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogChunk {
    pub source: String,
    pub lines: Vec<LogLine>,
    pub cursor: String,
    /// The file shrank or was replaced since the cursor was issued; reading restarted at its start.
    pub rotated: bool,
    /// Bytes jumped over because the log grew faster than it was read.
    pub skipped_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub agent_version: String,
    pub api_version: u32,
    pub hostname: String,
    /// Free text from the agent's config, for example "staging" or "local test agent".
    pub label: Option<String>,
}

/// Everything the phone needs for one refresh, in one round trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub agent: AgentInfo,
    pub health: Health,
    pub history: Vec<Sample>,
    pub services: Vec<ServiceStatus>,
    pub projects: Vec<ProjectStatus>,
    pub latest_deploy_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeployList {
    pub events: Vec<DeployEvent>,
    pub latest_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
