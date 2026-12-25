//! Service checks. Each has a short timeout; none runs a shell. The only program ever started is
//! `systemctl is-active -- <unit>` for systemd checks, with the unit name validated by the config.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pocket_proto::{ServiceKind, ServiceState, ServiceStatus, now_ms};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::collect::Collector;
use crate::config::ServiceConfig;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const HTTP_TIMEOUT: Duration = Duration::from_secs(3);

struct Outcome {
    state: ServiceState,
    detail: String,
    latency_ms: Option<u32>,
}

fn down(detail: impl Into<String>) -> Outcome {
    Outcome { state: ServiceState::Down, detail: detail.into(), latency_ms: None }
}

fn io_reason(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::ConnectionRefused => "connection refused".into(),
        std::io::ErrorKind::TimedOut => "timed out".into(),
        std::io::ErrorKind::ConnectionReset => "connection reset".into(),
        other => format!("{other}").to_lowercase(),
    }
}

async fn tcp(target: &str) -> Outcome {
    let started = Instant::now();
    match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target)).await {
        Ok(Ok(_)) => Outcome {
            state: ServiceState::Up,
            detail: "accepting connections".into(),
            latency_ms: Some(started.elapsed().as_millis() as u32),
        },
        Ok(Err(e)) => down(io_reason(&e)),
        Err(_) => down("timed out"),
    }
}

/// Splits `http://host[:port]/path` (validated by the config) into (host, port, path).
fn split_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse().ok()?),
        _ => (authority, 80),
    };
    Some((host.trim_start_matches('[').trim_end_matches(']').to_string(), port, path.to_string()))
}

async fn http(target: &str) -> Outcome {
    let Some((host, port, path)) = split_url(target) else { return down("invalid URL") };
    let started = Instant::now();
    let attempt = async {
        let mut stream = TcpStream::connect((host.as_str(), port)).await?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: pocket-agent\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut buf = [0u8; 64];
        let mut got = 0;
        while got < 12 {
            let n = stream.read(&mut buf[got..]).await?;
            if n == 0 {
                break;
            }
            got += n;
        }
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&buf[..got]).into_owned())
    };
    match tokio::time::timeout(HTTP_TIMEOUT, attempt).await {
        Err(_) => down("timed out"),
        Ok(Err(e)) => down(io_reason(&e)),
        Ok(Ok(head)) => {
            let code = head.strip_prefix("HTTP/1.").and_then(|r| r.get(2..5)).and_then(|c| c.parse::<u16>().ok());
            let latency = Some(started.elapsed().as_millis() as u32);
            match code {
                Some(c) if (200..400).contains(&c) => Outcome { state: ServiceState::Up, detail: format!("HTTP {c}"), latency_ms: latency },
                Some(c) => Outcome { state: ServiceState::Down, detail: format!("HTTP {c}"), latency_ms: latency },
                None => down("not an HTTP answer"),
            }
        }
    }
}

async fn systemd(unit: &str) -> Outcome {
    if !cfg!(unix) {
        return Outcome { state: ServiceState::Unknown, detail: "systemd is not available on this system".into(), latency_ms: None };
    }
    let child = tokio::process::Command::new("systemctl").args(["is-active", "--", unit]).kill_on_drop(true).output();
    match tokio::time::timeout(Duration::from_secs(3), child).await {
        Err(_) => Outcome { state: ServiceState::Unknown, detail: "systemctl timed out".into(), latency_ms: None },
        Ok(Err(e)) => {
            Outcome { state: ServiceState::Unknown, detail: format!("cannot run systemctl: {}", io_reason(&e)), latency_ms: None }
        }
        Ok(Ok(out)) => {
            let answer = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let state = match answer.as_str() {
                "active" => ServiceState::Up,
                "inactive" | "failed" | "deactivating" => ServiceState::Down,
                _ => ServiceState::Unknown,
            };
            Outcome { state, detail: pocket_proto::validate::make_visible(&answer).chars().take(40).collect(), latency_ms: None }
        }
    }
}

async fn process(name: &str, collector: &Mutex<Collector>) -> Outcome {
    if collector.lock().await.process_running(name) {
        Outcome { state: ServiceState::Up, detail: "running".into(), latency_ms: None }
    } else {
        down("not running")
    }
}

pub async fn check(service: &ServiceConfig, collector: &Mutex<Collector>) -> ServiceStatus {
    let outcome = match service.kind {
        ServiceKind::Tcp => tcp(&service.target).await,
        ServiceKind::Http => http(&service.target).await,
        ServiceKind::Process => process(&service.target, collector).await,
        ServiceKind::Systemd => systemd(&service.target).await,
    };
    ServiceStatus {
        name: service.name.clone(),
        kind: service.kind,
        target: service.target.clone(),
        state: outcome.state,
        detail: outcome.detail,
        latency_ms: outcome.latency_ms,
        checked_at: now_ms(),
    }
}

/// Runs every check at once and returns the results in configuration order.
pub async fn check_all(services: &[ServiceConfig], collector: &Arc<Mutex<Collector>>) -> Vec<ServiceStatus> {
    let mut set = tokio::task::JoinSet::new();
    for (i, service) in services.iter().cloned().enumerate() {
        let collector = collector.clone();
        set.spawn(async move { (i, check(&service, &collector).await) });
    }
    let mut results: Vec<(usize, ServiceStatus)> = Vec::with_capacity(services.len());
    while let Some(joined) = set.join_next().await {
        if let Ok(r) = joined {
            results.push(r);
        }
    }
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_split() {
        assert_eq!(split_url("http://127.0.0.1:8080/health"), Some(("127.0.0.1".into(), 8080, "/health".into())));
        assert_eq!(split_url("http://example.org"), Some(("example.org".into(), 80, "/".into())));
        assert_eq!(split_url("http://[::1]:9000/x"), Some(("::1".into(), 9000, "/x".into())));
        assert_eq!(split_url("https://x"), None);
    }

    #[tokio::test]
    async fn tcp_and_http_checks_against_local_listeners() {
        // Ports from Ronin Pocket's block: 47268 for this listener, 47269 where nothing listens.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:47268").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for status in ["200 OK", "503 Service Unavailable"] {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).await;
            }
        });
        let ok = http(&format!("http://{addr}/health")).await;
        assert_eq!(ok.state, ServiceState::Up);
        assert_eq!(ok.detail, "HTTP 200");
        let bad = http(&format!("http://{addr}/health")).await;
        assert_eq!(bad.state, ServiceState::Down);
        assert_eq!(bad.detail, "HTTP 503");
        let closed = tcp("127.0.0.1:47269").await;
        assert_eq!(closed.state, ServiceState::Down);
    }

    #[tokio::test]
    async fn systemd_is_unknown_where_there_is_none() {
        if cfg!(windows) {
            assert_eq!(systemd("nginx.service").await.state, ServiceState::Unknown);
        }
    }
}
