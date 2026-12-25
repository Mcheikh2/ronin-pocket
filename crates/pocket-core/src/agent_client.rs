//! Client of the pocket-agent API. Each request opens its own stream (an SSH direct-tcpip channel
//! in the app, a plain TCP connection in some tests), sends one request and reads one response with
//! the limits of [`pocket_proto::http::Limits::RESPONSE`].

use std::time::Duration;

use pocket_proto::http::{self, HttpError, Limits};
use pocket_proto::{API_VERSION, DeployInput, DeployList, LogChunk, LogSourceInfo, Snapshot};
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
            let msg = serde_json::from_slice::<pocket_proto::ApiError>(&response.body)
                .map(|e| e.error)
                .unwrap_or_else(|_| "no details".into());
            Err(AgentError::Status(status, pocket_proto::validate::make_visible(&msg).chars().take(200).collect()))
        }
    }
}

pub fn decode<T: DeserializeOwned>(response: &http::Response) -> Result<T, AgentError> {
    serde_json::from_slice(&response.body).map_err(|e| AgentError::BadResponse(e.to_string()))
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
        let snapshot: Snapshot = decode(&self.call("GET", "/v1/snapshot", None).await?)?;
        check_snapshot(&snapshot)?;
        Ok(snapshot)
    }

    pub async fn deploys(&self, after: u64, limit: u32) -> Result<DeployList, AgentError> {
        let list: DeployList = decode(&self.call("GET", &deploys_target(after, limit), None).await?)?;
        if list.events.len() > 500 {
            return Err(AgentError::BadResponse("more deploy events than asked for".into()));
        }
        Ok(list)
    }

    pub async fn log_sources(&self) -> Result<Vec<LogSourceInfo>, AgentError> {
        decode(&self.call("GET", "/v1/logs", None).await?)
    }

    pub async fn logs(&self, source: &str, lines: u32, cursor: Option<&str>) -> Result<LogChunk, AgentError> {
        decode(&self.call("GET", &logs_target(source, lines, cursor), None).await?)
    }

    pub async fn record_deploy(&self, input: &DeployInput) -> Result<pocket_proto::DeployEvent, AgentError> {
        let body = serde_json::to_vec(input).map_err(|e| AgentError::BadResponse(e.to_string()))?;
        decode(&self.call("POST", "/v1/deploys", Some(&body)).await?)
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
}
