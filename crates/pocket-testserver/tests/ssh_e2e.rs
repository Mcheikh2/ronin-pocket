//! SSH end to end: the real client of pocket-core against the scripted test server over TCP on
//! 127.0.0.1:47263 (and 47269, where nothing listens). One test function so the steps share the
//! fixed ports in order.

use std::path::PathBuf;
use std::time::Duration;

use pocket_core::hostkey::{self, HostPin};
use pocket_core::monitor::{self, LogSourceRef, LogVia, TailEvent};
use pocket_core::proto::{ServiceState, Source};
use pocket_core::ssh::{self, SshError, Target};
use pocket_core::store::{LogFile, ServerEntry};
use pocket_testserver::{TestServerConfig, start, throwaway_host_key};
use russh::keys::{Algorithm, PrivateKey};
use tokio::sync::{mpsc, watch};

const PORT: u16 = 47263;
const DEAD_PORT: u16 = 47269;
const TIMEOUT: Duration = Duration::from_secs(10);

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch/ssh-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(dir: &std::path::Path, host_key: PrivateKey) -> TestServerConfig {
    TestServerConfig {
        listen: format!("127.0.0.1:{PORT}").parse().unwrap(),
        host_key,
        authorized_keys_file: dir.join("authorized_keys"),
        forward_allow: vec![],
        agent_token_file: None,
        log_interval: Duration::from_millis(250),
    }
}

fn target() -> Target {
    Target { host: "127.0.0.1".into(), port: PORT, user: "deploy".into() }
}

fn entry() -> ServerEntry {
    ServerEntry {
        id: "s1".into(),
        name: "fixture".into(),
        host: "127.0.0.1".into(),
        port: PORT,
        user: "deploy".into(),
        key_id: "k".into(),
        agent: None,
        log_files: vec![
            LogFile { name: "api".into(), path: "/var/log/demo/api.log".into() },
            LogFile { name: "missing".into(), path: "/var/log/nothing here.log".into() },
        ],
        units: vec!["nginx.service".into(), "worker.service".into()],
        created_at: 0,
    }
}

async fn collect_tail(session: &ssh::SshSession, source: &str, initial: u32, wait: Duration) -> (Vec<TailEvent>, bool) {
    let (tx, mut rx) = mpsc::channel(64);
    let (stop_tx, stop_rx) = watch::channel(false);
    let entry = entry();
    let src = LogSourceRef { name: source.into(), via: LogVia::Ssh };
    let follow = monitor::follow(session, &entry, &src, initial, Duration::from_millis(500), tx, stop_rx);
    let gather = async {
        let mut events = Vec::new();
        let deadline = tokio::time::Instant::now() + wait;
        while let Ok(Some(e)) = tokio::time::timeout_at(deadline, rx.recv()).await {
            let ended = matches!(e, TailEvent::Ended { .. });
            events.push(e);
            if ended {
                break;
            }
        }
        let _ = stop_tx.send(true);
        events
    };
    let (result, events) = tokio::join!(follow, gather);
    (events, result.is_ok())
}

fn count_lines(events: &[TailEvent]) -> usize {
    events.iter().map(|e| if let TailEvent::Lines { lines } = e { lines.len() } else { 0 }).sum()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ssh_end_to_end_against_the_test_server() {
    let dir = scratch();
    let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    std::fs::write(dir.join("authorized_keys"), client_key.public_key().to_openssh().unwrap()).unwrap();

    // 1. First contact: unknown host, nothing pinned, the key is returned for confirmation.
    let host_key_a = throwaway_host_key();
    let server = start(config(&dir, host_key_a)).await.expect("test server starts");
    let mut pins: Vec<HostPin> = Vec::new();
    let presented = match ssh::connect(&target(), &client_key, &pins, TIMEOUT).await {
        Err(SshError::UnknownHost(k)) => k,
        Err(e) => panic!("expected an unknown host, got {e}"),
        Ok(_) => panic!("connected without confirming the host key"),
    };
    assert_eq!(presented.fingerprint, server.fingerprint, "the app shows the server's real fingerprint");
    assert_eq!(server.counters.logins_accepted.load(std::sync::atomic::Ordering::Relaxed), 0, "no login before confirmation");

    // 2. The user confirms: pin, connect again, now trusted and logged in.
    hostkey::pin(&mut pins, "127.0.0.1", PORT, &presented, &server.fingerprint, 1).unwrap();
    let session = ssh::connect(&target(), &client_key, &pins, TIMEOUT).await.expect("trusted connect");
    assert_eq!(session.host_key.fingerprint, server.fingerprint);

    // 3. Health checks over exec: parsed, labelled as fixture data; systemctl services.
    let report = monitor::refresh(&session, &entry(), None).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    let health = report.health.expect("health");
    assert_eq!(health.source, Source::Fixture);
    assert_eq!(health.hostname, "fixture-web-01");
    assert!(health.cpu.usage_pct.is_some());
    assert_eq!(health.disks[0].mount, "/");
    assert_eq!(report.services.len(), 2);
    assert_eq!(report.services[0].state, ServiceState::Up);
    assert_eq!(report.services[1].state, ServiceState::Down);

    // 4. A command outside the script fails visibly.
    let out = session.exec("cat /etc/shadow", 4096, TIMEOUT).await.unwrap();
    assert_eq!(out.exit_status, Some(127));
    assert!(out.stderr_text().contains("not in the script"));

    // 5. Log tail: a backlog, then live lines, then a clean stop.
    let (events, ok) = collect_tail(&session, "api", 20, Duration::from_millis(1800)).await;
    assert!(ok, "follow returned an error");
    let n = count_lines(&events);
    assert!(n >= 22, "expected 20 backlog lines and live lines, got {n}: {events:?}");

    // 6. Tail of a file that does not exist ends with the reason.
    let (events, _) = collect_tail(&session, "missing", 5, Duration::from_secs(5)).await;
    assert!(events.iter().any(|e| matches!(e, TailEvent::Notice { text } if text.contains("cannot open"))), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, TailEvent::Ended { reason } if reason.contains("status 1"))), "{events:?}");

    // 7. A tunnel to a port the server does not allow is refused.
    match session.open_loopback_tunnel(5432, TIMEOUT).await {
        Err(SshError::ChannelRefused(_)) => {}
        Err(e) => panic!("expected a refused channel, got {e}"),
        Ok(_) => panic!("tunnel to a forbidden port opened"),
    }
    session.close().await;

    // 8. A key the server does not know is rejected.
    let stranger = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    assert!(matches!(ssh::connect(&target(), &stranger, &pins, TIMEOUT).await, Err(SshError::AuthRejected)));
    server.stop().await;

    // 9. Same address, new host key: blocked before any login, both fingerprints reported.
    let host_key_b = throwaway_host_key();
    let server_b = start(config(&dir, host_key_b)).await.expect("second test server starts");
    match ssh::connect(&target(), &client_key, &pins, TIMEOUT).await {
        Err(SshError::HostKeyMismatch { pinned, presented }) => {
            assert_eq!(pinned.fingerprint, presented_a_fingerprint(&pins));
            assert_eq!(presented.fingerprint, server_b.fingerprint);
            assert_ne!(pinned.fingerprint, presented.fingerprint);
        }
        Err(e) => panic!("expected a host key mismatch, got {e}"),
        Ok(_) => panic!("connected to a server whose host key changed"),
    }
    assert_eq!(server_b.counters.logins_accepted.load(std::sync::atomic::Ordering::Relaxed), 0, "no login after a mismatch");
    assert_eq!(server_b.counters.commands.load(std::sync::atomic::Ordering::Relaxed), 0);
    server_b.stop().await;

    // 10. Nothing listening: a network error, not a key problem.
    let dead = Target { host: "127.0.0.1".into(), port: DEAD_PORT, user: "deploy".into() };
    match ssh::connect(&dead, &client_key, &pins, TIMEOUT).await {
        Err(e) => assert!(e.is_network(), "expected a network error, got {e}"),
        Ok(_) => panic!("connected to a closed port"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn presented_a_fingerprint(pins: &[HostPin]) -> String {
    pins[0].fingerprint.clone()
}
