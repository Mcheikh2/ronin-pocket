//! Client of the pocket-agent API. Each request opens its own stream (an SSH direct-tcpip channel
//! in the app, a plain TCP connection in some tests), sends one request and reads one response with
//! the limits of [`pocket_proto::http::Limits::RESPONSE`].

use std::time::Duration;

use pocket_proto::http::{self, HttpError, Limits};
use pocket_proto::validate::{self, MAX_MESSAGE_LEN, MAX_NAME_LEN};
use pocket_proto::{API_VERSION, DeployEvent, DeployInput, DeployList, LogChunk, LogSourceInfo, Snapshot};
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::ssh::{SshError, SshSession};

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("the agent refused the token")]
    Unauthorized,
    #[error("the agent has no {0}")]
    NotFound(String),
    #[error("the agent answered HTTP {0}: {1}")]
    Status(u16, String),
    #[error("the agent's answer is not valid: {0}")]
    BadResponse(String),
    #[error("the agent speaks API version {0}; this app understands version {API_VERSION}")]
    VersionTooNew(u32),
    #[error("the agent did not answer in time")]
    Timeout,
    #[error("no token for this agent yet")]
    NoToken,
    #[error(transparent)]
    Ssh(#[from] SshError),
}

impl From<HttpError> for AgentError {
    fn from(e: HttpError) -> Self {
        AgentError::BadResponse(e.to_string())
    }
}

/// Sends one request on `stream` and returns the response.
pub async fn request<S>(mut stream: S, method: &str, target: &str, token: &str, body: Option<&[u8]>) -> Result<http::Response, AgentError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let exchange = async {
        stream.write_all(&http::encode_request(method, target, token, body)).await.map_err(HttpError::Io)?;
        stream.flush().await.map_err(HttpError::Io)?;
        http::read_response(&mut stream, Limits::RESPONSE).await
    };
    let response = tokio::time::timeout(REQUEST_TIMEOUT, exchange).await.map_err(|_| AgentError::Timeout)??;
    let _ = stream.shutdown().await;
    match response.status {
        200 | 201 => Ok(response),
        401 => Err(AgentError::Unauthorized),
        404 => Err(AgentError::NotFound(target.split('?').next().unwrap_or(target).to_string())),
        status => {
            let msg =
                serde_json::from_slice::<pocket_proto::ApiError>(&response.body).map(|e| e.error).unwrap_or_else(|_| "no details".into());
            Err(AgentError::Status(status, pocket_proto::validate::make_visible(&msg).chars().take(200).collect()))
        }
    }
}

pub fn decode<T: DeserializeOwned>(response: &http::Response) -> Result<T, AgentError> {
    // serde_json quotes the offending value in its message, so the message is agent text too.
    serde_json::from_slice(&response.body).map_err(|e| AgentError::BadResponse(visible(&e.to_string(), 200)))
}

/// Agent text as the interface may show it: control and bidirectional characters made visible
/// (`\u{...}`), at most `max` characters.
fn visible(value: &str, max: usize) -> String {
    validate::make_visible(value).chars().take(max).collect()
}

fn clean(value: &mut String, max: usize) {
    if value.chars().count() > max || value.chars().any(validate::is_forbidden_char) {
        *value = visible(value, max);
    }
}

fn clean_opt(value: &mut Option<String>, max: usize) {
    if let Some(v) = value {
        clean(v, max);
    }
}

/// Makes the text of a deploy event safe to show. The agent refuses such text when it records an
/// event, but a modified agent on a compromised server can send anything.
pub fn clean_deploy(event: &mut DeployEvent) {
    clean(&mut event.project, MAX_NAME_LEN);
    clean(&mut event.environment, MAX_NAME_LEN);
    clean(&mut event.version, MAX_NAME_LEN);
    clean_opt(&mut event.commit, MAX_NAME_LEN);
    clean(&mut event.message, MAX_MESSAGE_LEN);
    clean_opt(&mut event.actor, MAX_NAME_LEN);
}

/// Makes every text of a snapshot safe to show, as the agentless parsers do for command output.
pub fn clean_snapshot(snapshot: &mut Snapshot) {
    let agent = &mut snapshot.agent;
    clean(&mut agent.agent_version, MAX_NAME_LEN);
    clean(&mut agent.hostname, 120);
    clean_opt(&mut agent.label, 120);
    let health = &mut snapshot.health;
    clean(&mut health.hostname, 120);
    clean(&mut health.os, 120);
    for disk in &mut health.disks {
        clean(&mut disk.mount, 256);
        clean(&mut disk.filesystem, 120);
    }
    for service in &mut snapshot.services {
        clean(&mut service.name, MAX_NAME_LEN);
        clean(&mut service.target, 256);
        clean(&mut service.detail, 200);
    }
    for project in &mut snapshot.projects {
        clean(&mut project.name, MAX_NAME_LEN);
        clean(&mut project.environment, MAX_NAME_LEN);
        clean_opt(&mut project.version, MAX_NAME_LEN);
        clean_opt(&mut project.commit, MAX_NAME_LEN);
        if let Some(event) = &mut project.last_deploy {
            clean_deploy(event);
        }
        project.services.truncate(64);
        project.services.iter_mut().for_each(|s| clean(s, MAX_NAME_LEN));
        project.logs.truncate(64);
        project.logs.iter_mut().for_each(|s| clean(s, MAX_NAME_LEN));
    }
}

/// Decodes a snapshot response, checks it with [`check_snapshot`] and cleans its text.
pub fn read_snapshot(response: &http::Response) -> Result<Snapshot, AgentError> {
    let mut snapshot: Snapshot = decode(response)?;
    check_snapshot(&snapshot)?;
    clean_snapshot(&mut snapshot);
    Ok(snapshot)
}

/// Decodes a deploy list response, refusing more events than any request asks for.
pub fn read_deploys(response: &http::Response) -> Result<DeployList, AgentError> {
    let mut list: DeployList = decode(response)?;
    if list.events.len() > 500 {
        return Err(AgentError::BadResponse("more deploy events than asked for".into()));
    }
    list.events.iter_mut().for_each(clean_deploy);
    Ok(list)
}

/// Decodes the agent's log list. The agent's names follow [`validate::name`]; any other name is
/// dropped, because the app sends it back in a request path.
pub fn read_log_sources(response: &http::Response) -> Result<Vec<LogSourceInfo>, AgentError> {
    let list: Vec<LogSourceInfo> = decode(response)?;
    Ok(list.into_iter().filter(|s| validate::name("log name", &s.name).is_ok()).take(64).collect())
}

pub fn deploys_target(after: u64, limit: u32) -> String {
    format!("/v1/deploys?after={after}&limit={}", limit.clamp(1, 500))
}

pub fn logs_target(source: &str, lines: u32, cursor: Option<&str>) -> String {
    let mut t = format!("/v1/logs/{}?lines={}", http::encode_query_value(source), lines.clamp(1, 2000));
    if let Some(c) = cursor {
        t.push_str("&cursor=");
        t.push_str(&http::encode_query_value(c));
    }
    t
}

/// Checks the agent's API version and the size of what it sends before the app uses a snapshot.
pub fn check_snapshot(snapshot: &Snapshot) -> Result<(), AgentError> {
    if snapshot.agent.api_version > API_VERSION {
        return Err(AgentError::VersionTooNew(snapshot.agent.api_version));
    }
    if snapshot.services.len() > 256 || snapshot.projects.len() > 256 || snapshot.health.disks.len() > 64 || snapshot.history.len() > 2000 {
        return Err(AgentError::BadResponse("the snapshot has more entries than allowed".into()));
    }
    Ok(())
}

/// The agent API reached through an SSH connection.
pub struct AgentOverSsh<'a> {
    pub session: &'a SshSession,
    pub port: u16,
    pub token: &'a str,
}

impl AgentOverSsh<'_> {
    async fn call(&self, method: &str, target: &str, body: Option<&[u8]>) -> Result<http::Response, AgentError> {
        let stream = self.session.open_loopback_tunnel(self.port, REQUEST_TIMEOUT).await?;
        request(stream, method, target, self.token, body).await
    }

    pub async fn snapshot(&self) -> Result<Snapshot, AgentError> {
        read_snapshot(&self.call("GET", "/v1/snapshot", None).await?)
    }

    pub async fn deploys(&self, after: u64, limit: u32) -> Result<DeployList, AgentError> {
        read_deploys(&self.call("GET", &deploys_target(after, limit), None).await?)
    }

    pub async fn log_sources(&self) -> Result<Vec<LogSourceInfo>, AgentError> {
        read_log_sources(&self.call("GET", "/v1/logs", None).await?)
    }

    pub async fn logs(&self, source: &str, lines: u32, cursor: Option<&str>) -> Result<LogChunk, AgentError> {
        decode(&self.call("GET", &logs_target(source, lines, cursor), None).await?)
    }

    pub async fn record_deploy(&self, input: &DeployInput) -> Result<DeployEvent, AgentError> {
        let body = serde_json::to_vec(input).map_err(|e| AgentError::BadResponse(e.to_string()))?;
        let mut event: DeployEvent = decode(&self.call("POST", "/v1/deploys", Some(&body)).await?)?;
        clean_deploy(&mut event);
        Ok(event)
    }
}

/// Reads the agent's token over SSH by running `pocket-agent token` as the logged-in user, so the
/// token never has to be typed or pasted. Works only if that user may read the token file.
pub async fn enroll_token(session: &SshSession, config_path: Option<&str>) -> Result<String, AgentError> {
    let command = match config_path {
        Some(p) => {
            crate::store::check_log_path(p).map_err(|e| AgentError::BadResponse(e.to_string()))?;
            format!("pocket-agent token --config {}", crate::agentless::shell_quote(p))
        }
        None => "pocket-agent token".to_string(),
    };
    let out = session.exec(&command, 4096, REQUEST_TIMEOUT).await?;
    if out.exit_status != Some(0) {
        let reason: String = pocket_proto::validate::make_visible(out.stderr_text().trim()).chars().take(200).collect();
        return Err(AgentError::BadResponse(format!("pocket-agent token failed: {reason}")));
    }
    let token = out.stdout_text().trim().to_string();
    if token.len() < 32 || token.len() > 128 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(AgentError::BadResponse("pocket-agent token printed something that is not a token".into()));
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_encoded_and_clamped() {
        assert_eq!(deploys_target(5, 0), "/v1/deploys?after=5&limit=1");
        assert_eq!(deploys_target(5, 9999), "/v1/deploys?after=5&limit=500");
        assert_eq!(logs_target("api", 50, Some("1:2")), "/v1/logs/api?lines=50&cursor=1%3A2");
        assert_eq!(logs_target("a/b", 0, None), "/v1/logs/a%2Fb?lines=1");
    }

    #[tokio::test]
    async fn request_maps_status_codes() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let answer = tokio::spawn(async move {
            let _ = http::read_request(&mut server, Limits::REQUEST).await.unwrap();
            server.write_all(&http::encode_response(401, b"{\"error\":\"bad token\"}")).await.unwrap();
        });
        let r = request(client, "GET", "/v1/snapshot", "t", None).await;
        assert!(matches!(r, Err(AgentError::Unauthorized)));
        answer.await.unwrap();
    }

    #[tokio::test]
    async fn request_shows_server_errors_safely() {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let _ = http::read_request(&mut server, Limits::REQUEST).await.unwrap();
            server.write_all(&http::encode_response(500, br#"{"error":"boom\u001b[2J"}"#)).await.unwrap();
        });
        match request(client, "GET", "/v1/snapshot", "t", None).await {
            Err(AgentError::Status(500, msg)) => assert_eq!(msg, "boom\\u{001B}[2J"),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_silent_agent_times_out() {
        let (client, _server) = tokio::io::duplex(1024);
        tokio::time::pause();
        let r = request(client, "GET", "/v1/snapshot", "t", None);
        let r = tokio::spawn(r);
        tokio::time::advance(REQUEST_TIMEOUT + Duration::from_secs(1)).await;
        assert!(matches!(r.await.unwrap(), Err(AgentError::Timeout)));
    }

    fn ok(body: Vec<u8>) -> http::Response {
        http::Response { status: 200, headers: Vec::new(), body }
    }

    fn hostile_deploy(seq: u64) -> DeployEvent {
        DeployEvent {
            seq,
            at: 0,
            project: "shop\u{202E}ipa".into(),
            environment: "prod\u{1b}[2J".into(),
            version: "1.4.2\u{2066}".into(),
            status: pocket_proto::DeployStatus::Succeeded,
            commit: Some("9f8e\u{0}7d6".into()),
            message: format!("all good\u{202E}{}", "x".repeat(900)),
            actor: Some("ci\u{7}".into()),
        }
    }

    /// A modified agent on a compromised server answers with control and bidirectional characters
    /// and over-long text in every field; what the app keeps is visible and bounded.
    #[test]
    fn hostile_agent_text_is_made_visible_and_clipped() {
        use pocket_proto::*;
        let evil = |s: &str| format!("{s}\u{202E}\u{1b}]0;pwned\u{7}{}", "y".repeat(400));
        let snapshot = Snapshot {
            agent: AgentInfo {
                agent_version: evil("0.1.0"),
                api_version: API_VERSION,
                hostname: evil("web"),
                label: Some(evil("staging")),
            },
            health: Health {
                hostname: evil("web-01"),
                os: evil("Linux"),
                uptime_s: 1,
                cpu: Cpu { usage_pct: Some(1.0), cores: 1, load: None },
                memory: Memory { total_bytes: 1, used_bytes: 0, swap_total_bytes: 0, swap_used_bytes: 0 },
                disks: vec![Disk { mount: evil("/"), filesystem: evil("ext4"), total_bytes: 1, used_bytes: 0 }],
                collected_at: 0,
                source: Source::Agent,
            },
            history: Vec::new(),
            services: vec![ServiceStatus {
                name: evil("web"),
                kind: ServiceKind::Tcp,
                target: evil("127.0.0.1:80"),
                state: ServiceState::Up,
                detail: evil("ok"),
                latency_ms: None,
                checked_at: 0,
            }],
            projects: vec![ProjectStatus {
                name: evil("shop"),
                environment: evil("production"),
                state: ProjectState::Live,
                version: Some(evil("1.4.2")),
                commit: Some(evil("9f8e7d6")),
                last_deploy: Some(hostile_deploy(1)),
                services: vec![evil("web"); 100],
                logs: vec![evil("app"); 100],
            }],
            latest_deploy_seq: 1,
        };
        let s = read_snapshot(&ok(serde_json::to_vec(&snapshot).unwrap())).unwrap();
        let p = &s.projects[0];
        let d = p.last_deploy.as_ref().unwrap();
        let texts: Vec<&str> = [
            &s.agent.agent_version,
            &s.agent.hostname,
            s.agent.label.as_ref().unwrap(),
            &s.health.hostname,
            &s.health.os,
            &s.health.disks[0].mount,
            &s.health.disks[0].filesystem,
            &s.services[0].name,
            &s.services[0].target,
            &s.services[0].detail,
            &p.name,
            &p.environment,
            p.version.as_ref().unwrap(),
            p.commit.as_ref().unwrap(),
            &p.services[0],
            &p.logs[0],
            &d.project,
            &d.environment,
            &d.version,
            d.commit.as_ref().unwrap(),
            &d.message,
            d.actor.as_ref().unwrap(),
        ]
        .into_iter()
        .map(String::as_str)
        .collect();
        for t in &texts {
            assert!(!t.chars().any(validate::is_forbidden_char), "{t:?}");
            assert!(t.chars().count() <= MAX_MESSAGE_LEN, "{} characters", t.chars().count());
        }
        assert!(s.health.hostname.starts_with("web-01\\u{202E}\\u{001B}]0;pwned\\u{0007}"), "{}", s.health.hostname);
        assert_eq!(s.health.hostname.chars().count(), 120);
        assert_eq!(p.name.chars().count(), MAX_NAME_LEN);
        assert_eq!(d.message.chars().count(), MAX_MESSAGE_LEN);
        assert_eq!((p.services.len(), p.logs.len()), (64, 64));

        // Ordinary text is left exactly as sent.
        let plain = DeployList {
            events: vec![DeployEvent {
                project: "shop-api".into(),
                environment: "production".into(),
                version: "1.4.2+build.7".into(),
                commit: Some("9f8e7d6".into()),
                message: "Ship the new billing endpoint (café)".into(),
                actor: Some("ci".into()),
                ..hostile_deploy(2)
            }],
            latest_seq: 2,
        };
        assert_eq!(read_deploys(&ok(serde_json::to_vec(&plain).unwrap())).unwrap(), plain);

        let list = read_deploys(&ok(serde_json::to_vec(&DeployList { events: vec![hostile_deploy(3)], latest_seq: 3 }).unwrap())).unwrap();
        let e = &list.events[0];
        assert_eq!(e.project, "shop\\u{202E}ipa");
        assert_eq!(e.environment, "prod\\u{001B}[2J");
        assert_eq!(e.actor.as_deref(), Some("ci\\u{0007}"));
        assert_eq!(e.message.chars().count(), MAX_MESSAGE_LEN);

        // Log names travel back in a request path: anything that is not a plain name is dropped.
        let sources = vec![
            LogSourceInfo { name: "app".into(), exists: true, size_bytes: Some(1) },
            LogSourceInfo { name: "../../etc/passwd".into(), exists: true, size_bytes: None },
            LogSourceInfo { name: "a\u{202E}b".into(), exists: true, size_bytes: None },
        ];
        let kept = read_log_sources(&ok(serde_json::to_vec(&sources).unwrap())).unwrap();
        assert_eq!(kept.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["app"]);

        // A decoding error quotes the offending value: it is made visible too.
        let bad = br#"{"events":[{"seq":1,"at":0,"project":"a","environment":"b","version":"1","status":"ok\u202Eyes"}],"latest_seq":1}"#;
        match read_deploys(&ok(bad.to_vec())) {
            Err(AgentError::BadResponse(msg)) => {
                assert!(!msg.chars().any(validate::is_forbidden_char), "{msg:?}");
                assert!(msg.contains("\\u{202E}"), "{msg}");
            }
            other => panic!("{other:?}"),
        }
    }
}
