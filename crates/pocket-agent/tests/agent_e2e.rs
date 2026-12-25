//! pocket-agent end to end: the real binary, its CLI, its HTTP API over TCP, and the same API through
//! an SSH direct-tcpip tunnel of the scripted test server (the way the app reaches it).
//! Ports: agent 47264, test server 47265, a listener for a TCP check 47268, nothing on 47269.

#![allow(clippy::result_large_err)] // pocket-core's SshError holds host keys on purpose

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use pocket_core::agent_client::{self, AgentError, AgentOverSsh};
use pocket_core::hostkey;
use pocket_core::monitor::{self, LogSourceRef, LogVia, TailEvent};
use pocket_core::proto::{DeployList, LogChunk, ProjectState, ServiceState, Snapshot, Source};
use pocket_core::ssh::{self, Target};
use pocket_core::store::{AgentLink, ServerEntry};
use pocket_testserver::{TestServerConfig, start, throwaway_host_key};
use russh::keys::{Algorithm, PrivateKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const AGENT: &str = "127.0.0.1:47264";
const SSH_PORT: u16 = 47265;
const BIN: &str = env!("CARGO_BIN_EXE_pocket-agent");

/// A fresh folder under the repository's `.scratch/test-tmp`, removed when the test ends or fails.
/// Declared before any agent process, so the agent is stopped (dropped) before its folder is removed.
fn scratch() -> pocket_proto::testdir::TestDir {
    pocket_proto::testdir::TestDir::new("agent-e2e")
}

fn write_config(dir: &Path, listen: &str) -> PathBuf {
    let log = dir.join("app.log");
    std::fs::write(&log, "2026-12-25T10:00:00Z INFO boot\n2026-12-25T10:00:01Z WARN cache cold\n2026-12-25T10:00:02Z ERROR db refused\n")
        .unwrap();
    let text = format!(
        r#"listen = "{listen}"
label = "local test agent"
token_file = "token"
data_dir = "data"
sample_interval_secs = 1
check_interval_secs = 5
[[service]]
name = "web"
kind = "tcp"
target = "127.0.0.1:47268"
[[service]]
name = "ghost"
kind = "tcp"
target = "127.0.0.1:47269"
[[service]]
name = "agent-process"
kind = "process"
target = "pocket-agent"
[[log]]
name = "app"
path = "app.log"
[[project]]
name = "demo-api"
services = ["web"]
logs = ["app"]
"#
    );
    let path = dir.join("agent.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(BIN).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_agent(config: &Path) -> Agent {
    let mut child = Command::new(BIN)
        .args(["serve", "--config", config.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut line = String::new();
    loop {
        line.clear();
        assert!(Instant::now() < deadline, "agent did not start");
        if reader.read_line(&mut line).unwrap() == 0 {
            panic!("agent exited during start");
        }
        if line.contains("listening on") {
            break;
        }
    }
    std::thread::spawn(move || for _ in reader.lines() {});
    Agent(child)
}

async fn call(method: &str, target: &str, token: &str, body: Option<&[u8]>) -> Result<pocket_core::proto::http::Response, AgentError> {
    let stream = TcpStream::connect(AGENT).await.unwrap();
    agent_client::request(stream, method, target, token, body).await
}

async fn raw(bytes: &[u8]) -> String {
    let mut s = TcpStream::connect(AGENT).await.unwrap();
    s.write_all(bytes).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(8), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

fn notify(config: &Path, extra: &[&str]) -> (i32, String, String) {
    let mut args = vec!["notify", "deploy", "--config", config.to_str().unwrap()];
    args.extend_from_slice(extra);
    run(&args)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_end_to_end() {
    let dir = scratch();

    // init writes a config and a token, and never overwrites.
    let init_dir = dir.join("init");
    let (code, out, _) = run(&["init", "--dir", init_dir.to_str().unwrap(), "--label", "staging"]);
    assert_eq!(code, 0, "{out}");
    assert!(init_dir.join("agent.toml").exists() && init_dir.join("token").exists());
    assert_eq!(run(&["init", "--dir", init_dir.to_str().unwrap()]).0, 1, "init must refuse to overwrite");

    // A config that listens beyond loopback is refused before anything starts.
    let bad = dir.join("bad");
    std::fs::create_dir_all(&bad).unwrap();
    let bad_config = write_config(&bad, "0.0.0.0:47264");
    let (code, _, err) = run(&["serve", "--config", bad_config.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(err.contains("loopback"), "{err}");

    let config = write_config(&dir, AGENT);
    let token = {
        let token_path = dir.join("token");
        let mut f = std::fs::File::create(&token_path).unwrap();
        let t: String = (0..64).map(|i| char::from(b"0123456789abcdef"[(i * 7 + 3) % 16])).collect();
        writeln!(f, "{t}").unwrap();
        t
    };
    let web = tokio::net::TcpListener::bind("127.0.0.1:47268").await.unwrap();
    tokio::spawn(async move {
        loop {
            let _ = web.accept().await;
        }
    });
    let agent = start_agent(&config);

    // Every route needs the token.
    assert!(matches!(call("GET", "/v1/snapshot", "", None).await, Err(AgentError::Unauthorized)));
    assert!(matches!(call("GET", "/v1/snapshot", &"0".repeat(64), None).await, Err(AgentError::Unauthorized)));
    assert!(matches!(call("GET", "/v1/info", &token[..63], None).await, Err(AgentError::Unauthorized)));

    // Snapshot of this machine: health, services, projects.
    let snap: Snapshot = agent_client::decode(&call("GET", "/v1/snapshot", &token, None).await.unwrap()).unwrap();
    assert_eq!(snap.health.source, Source::Agent);
    assert!(snap.health.cpu.usage_pct.is_some());
    assert!(snap.health.memory.total_bytes > 0);
    assert_eq!(snap.agent.label.as_deref(), Some("local test agent"));
    let state = |name: &str| snap.services.iter().find(|s| s.name == name).map(|s| s.state);
    assert_eq!(state("web"), Some(ServiceState::Up));
    assert_eq!(state("ghost"), Some(ServiceState::Down));
    assert_eq!(state("agent-process"), Some(ServiceState::Up));
    assert_eq!(snap.projects[0].state, ProjectState::Unknown);

    // Deploy notifications from the CLI.
    let (code, out, err) = notify(&config, &["--project", "demo-api", "--version", "1.4.2", "--status", "started", "--commit", "9f8e7d6"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("recorded deploy #1"), "{out}");
    let (code, out, _) = notify(&config, &["--project", "demo-api", "--version", "1.4.2", "--message", "test deploy from agent_e2e"]);
    assert_eq!(code, 0);
    assert!(out.contains("#2"), "{out}");
    assert_eq!(notify(&config, &["--project", "../x", "--version", "1"]).0, 2);
    assert_eq!(notify(&config, &["--project", "a", "--version", "1", "--message", "\u{1b}[2Jwiped"]).0, 2);
    assert_eq!(notify(&config, &["--project", "a", "--version", "1", "--status", "maybe"]).0, 2);
    let list: DeployList = agent_client::decode(&call("GET", "/v1/deploys?after=0", &token, None).await.unwrap()).unwrap();
    assert_eq!(list.events.len(), 2);
    assert_eq!(list.latest_seq, 2);
    let list: DeployList = agent_client::decode(&call("GET", "/v1/deploys?after=1&limit=5", &token, None).await.unwrap()).unwrap();
    assert_eq!(list.events.len(), 1);
    let snap: Snapshot = agent_client::decode(&call("GET", "/v1/snapshot", &token, None).await.unwrap()).unwrap();
    assert_eq!(snap.projects[0].state, ProjectState::Live);
    assert_eq!(snap.projects[0].version.as_deref(), Some("1.4.2"));

    // Logs: the last lines, then only what came after the cursor.
    let chunk: LogChunk = agent_client::decode(&call("GET", "/v1/logs/app?lines=2", &token, None).await.unwrap()).unwrap();
    assert_eq!(chunk.lines.len(), 2);
    assert_eq!(chunk.lines[1].level, Some(pocket_core::proto::LogLevel::Error));
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join("app.log"))
        .unwrap()
        .write_all(b"2026-12-25T10:00:03Z INFO recovered\n")
        .unwrap();
    let next: LogChunk =
        agent_client::decode(&call("GET", &agent_client::logs_target("app", 50, Some(&chunk.cursor)), &token, None).await.unwrap())
            .unwrap();
    assert_eq!(next.lines.len(), 1);
    assert!(next.lines[0].text.ends_with("recovered"));

    // Refusals: traversal, unknown names and routes, wrong methods, bad bodies, bad cursors.
    assert!(
        raw(format!("GET /v1/logs/..%2F..%2Fetc%2Fpasswd HTTP/1.1\r\nAuthorization: Bearer {token}\r\n\r\n").as_bytes())
            .await
            .starts_with("HTTP/1.1 400")
    );
    assert!(matches!(call("GET", "/v1/logs/nope", &token, None).await, Err(AgentError::NotFound(_))));
    assert!(matches!(call("GET", "/v1/shell", &token, None).await, Err(AgentError::NotFound(_))));
    assert!(matches!(call("DELETE", "/v1/deploys", &token, None).await, Err(AgentError::Status(405, _))));
    assert!(matches!(call("POST", "/v1/deploys", &token, Some(b"{not json")).await, Err(AgentError::Status(400, _))));
    let sneaky = br#"{"project":"a","version":"1","status":"succeeded","extra":"field"}"#;
    assert!(matches!(call("POST", "/v1/deploys", &token, Some(sneaky)).await, Err(AgentError::Status(400, _))));
    assert!(matches!(call("GET", "/v1/logs/app?cursor=zzz", &token, None).await, Err(AgentError::Status(400, _))));
    assert!(matches!(call("GET", "/v1/deploys?after=-1", &token, None).await, Err(AgentError::Status(400, _))));
    let big = vec![b'x'; 20_000];
    assert!(matches!(call("POST", "/v1/deploys", &token, Some(&big)).await, Err(AgentError::Status(413, _))));
    assert!(raw(b"\x16\x03\x01garbage\r\n\r\n").await.starts_with("HTTP/1.1 400"));
    let started = Instant::now();
    let silent = raw(b"GET /v1/info HTTP/1.1\r\n").await;
    assert!(silent.starts_with("HTTP/1.1 400"), "a client that never finishes its request is cut off: {silent:?}");
    assert!(started.elapsed() < Duration::from_secs(8));

    // The same API through SSH, the way the app reaches it.
    let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let ts_dir = dir.join("testserver");
    std::fs::create_dir_all(&ts_dir).unwrap();
    std::fs::write(ts_dir.join("authorized_keys"), client_key.public_key().to_openssh().unwrap()).unwrap();
    let server = start(TestServerConfig {
        listen: format!("127.0.0.1:{SSH_PORT}").parse().unwrap(),
        host_key: throwaway_host_key(),
        authorized_keys_file: ts_dir.join("authorized_keys"),
        forward_allow: vec![47264],
        agent_token_file: Some(dir.join("token")),
        log_interval: Duration::from_millis(500),
    })
    .await
    .unwrap();
    let target = Target { host: "127.0.0.1".into(), port: SSH_PORT, user: "deploy".into() };
    let mut pins = Vec::new();
    let presented = match ssh::connect(&target, &client_key, &pins, Duration::from_secs(10)).await {
        Err(ssh::SshError::UnknownHost(k)) => k,
        other => panic!("expected first-contact confirmation, got {:?}", other.map(|_| ())),
    };
    hostkey::pin(&mut pins, "127.0.0.1", SSH_PORT, &presented, &server.fingerprint, 0).unwrap();
    let session = ssh::connect(&target, &client_key, &pins, Duration::from_secs(10)).await.unwrap();

    let enrolled = agent_client::enroll_token(&session, None).await.unwrap();
    assert_eq!(enrolled, token, "the token was read over SSH");
    let over_ssh = AgentOverSsh { session: &session, port: 47264, token: &enrolled };
    let snap = over_ssh.snapshot().await.unwrap();
    assert_eq!(snap.latest_deploy_seq, 2);
    let wrong = AgentOverSsh { session: &session, port: 47264, token: &"1".repeat(64) };
    assert!(matches!(wrong.snapshot().await, Err(AgentError::Unauthorized)));
    let other_port = AgentOverSsh { session: &session, port: 47263, token: &enrolled };
    assert!(matches!(other_port.snapshot().await, Err(AgentError::Ssh(ssh::SshError::ChannelRefused(_)))));

    let entry = ServerEntry {
        id: "s".into(),
        name: "local".into(),
        host: "127.0.0.1".into(),
        port: SSH_PORT,
        user: "deploy".into(),
        key_id: "k".into(),
        agent: Some(AgentLink { port: 47264, token: Some(enrolled.clone().into()) }),
        log_files: vec![],
        units: vec![],
        created_at: 0,
    };
    let report = monitor::refresh(&session, &entry, Some(0)).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.new_deploys.len(), 2);
    assert_eq!(report.agent.as_ref().unwrap().label.as_deref(), Some("local test agent"));
    let report = monitor::refresh(&session, &entry, Some(2)).await;
    assert!(report.new_deploys.is_empty(), "nothing newer than #2");

    // Following a log through the agent: backlog, then an appended line.
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let source = LogSourceRef { name: "app".into(), via: LogVia::Agent };
    let log_path = dir.join("app.log");
    let follow = monitor::follow(&session, &entry, &source, 10, Duration::from_millis(300), tx, stop_rx);
    let watch = async {
        let mut got = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut appended = false;
        while let Ok(Some(TailEvent::Lines { lines })) = tokio::time::timeout_at(deadline, rx.recv()).await {
            got.extend(lines.into_iter().map(|l| l.text));
            if !appended {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&log_path)
                    .unwrap()
                    .write_all(b"2026-12-25T10:00:09Z INFO live line\n")
                    .unwrap();
                appended = true;
            } else if got.iter().any(|l| l.ends_with("live line")) {
                break;
            }
        }
        let _ = stop_tx.send(true);
        got
    };
    let (followed, lines) = tokio::join!(follow, watch);
    followed.unwrap();
    assert!(lines.len() >= 5, "{lines:?}");
    assert!(lines.iter().any(|l| l.ends_with("live line")), "{lines:?}");
    session.close().await;
    server.stop().await;

    // Agent stopped: notify queues the event; the restarted agent records it.
    drop(agent);
    let (code, out, _) = notify(&config, &["--project", "demo-api", "--version", "1.4.3", "--status", "failed"]);
    assert_eq!(code, 0);
    assert!(out.contains("queued"), "{out}");
    let _agent = start_agent(&config);
    let list: DeployList = agent_client::decode(&call("GET", "/v1/deploys?after=2", &token, None).await.unwrap()).unwrap();
    assert_eq!(list.events.len(), 1);
    assert_eq!(list.events[0].version, "1.4.3");
    let snap: Snapshot = agent_client::decode(&call("GET", "/v1/snapshot", &token, None).await.unwrap()).unwrap();
    assert_eq!(snap.projects[0].state, ProjectState::Failed);
    assert_eq!(snap.projects[0].version.as_deref(), Some("1.4.2"), "still running the last good version");
}
