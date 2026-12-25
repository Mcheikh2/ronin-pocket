//! TEST ONLY. A scripted SSH server for Ronin Pocket's tests and screenshots.
//!
//! It listens on a loopback address only, uses a throwaway host key, accepts public-key login for
//! the keys listed in an authorized_keys file (re-read at every attempt, like sshd), answers a
//! fixed set of commands with canned output (see [`fixture`]) and forwards direct-tcpip channels
//! only to allowed loopback ports (where a locally running pocket-agent listens). Everything it
//! prints is labelled as scripted test data. It is not an SSH server for real use.

pub mod fixture;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use russh::keys::{HashAlg, PrivateKey, PublicKey};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session};
use russh::{Channel, ChannelId, ChannelOpenFailure, MethodKind, MethodSet};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, watch};

pub const SERVER_ID: &str = "SSH-2.0-RoninPocketTestServer_0.1";

#[derive(Clone)]
pub struct TestServerConfig {
    pub listen: SocketAddr,
    pub host_key: PrivateKey,
    /// OpenSSH public key lines; re-read at every login attempt.
    pub authorized_keys_file: PathBuf,
    /// Loopback ports that direct-tcpip channels may reach.
    pub forward_allow: Vec<u16>,
    /// Printed by the scripted `pocket-agent token`.
    pub agent_token_file: Option<PathBuf>,
    /// Interval between new lines of a scripted `tail -F`.
    pub log_interval: Duration,
}

#[derive(Debug, Default)]
pub struct Counters {
    pub logins_accepted: AtomicU64,
    pub logins_refused: AtomicU64,
    pub commands: AtomicU64,
    pub tunnels_opened: AtomicU64,
    pub tunnels_refused: AtomicU64,
}

pub struct RunningTestServer {
    pub addr: SocketAddr,
    pub fingerprint: String,
    pub counters: Arc<Counters>,
    handle: server::RunningServerHandle,
    task: tokio::task::JoinHandle<()>,
}

impl RunningTestServer {
    pub async fn stop(self) {
        self.handle.shutdown("test server stopping".into());
        let _ = tokio::time::timeout(Duration::from_secs(5), self.task).await;
    }
}

struct Shared {
    config: TestServerConfig,
    health_reads: AtomicU64,
    counters: Arc<Counters>,
}

#[derive(Clone)]
struct ScriptServer {
    shared: Arc<Shared>,
}

impl server::Server for ScriptServer {
    type Handler = Connection;
    fn new_client(&mut self, _peer: Option<SocketAddr>) -> Connection {
        Connection { shared: self.shared.clone(), stops: Arc::new(Mutex::new(HashMap::new())) }
    }
}

struct Connection {
    shared: Arc<Shared>,
    stops: Arc<Mutex<HashMap<ChannelId, watch::Sender<bool>>>>,
}

fn authorized(shared: &Shared, offered: &PublicKey) -> bool {
    let Ok(text) = std::fs::read_to_string(&shared.config.authorized_keys_file) else { return false };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| PublicKey::from_openssh(l).ok())
        .any(|k| k.key_data() == offered.key_data())
}

enum Script {
    Output { stdout: String, stderr: String, code: u32 },
    Tail { path: String, backlog: u64 },
}

fn parse_tail(command: &str) -> Option<(u64, String)> {
    let rest = command.strip_prefix("tail -n ")?;
    let (n, rest) = rest.split_once(' ')?;
    let quoted = rest.strip_prefix("-F -- ")?;
    let inner = quoted.strip_prefix('\'')?.strip_suffix('\'')?;
    Some((n.parse().ok()?, inner.replace("'\\''", "'")))
}

fn script(shared: &Shared, command: &str) -> Script {
    let out = |stdout: String| Script::Output { stdout, stderr: String::new(), code: 0 };
    if command == pocket_core::agentless::HEALTH_SCRIPT {
        let n = shared.health_reads.fetch_add(1, Ordering::Relaxed);
        return out(fixture::health(n));
    }
    if let Some(units) = command.strip_prefix("systemctl is-active -- ") {
        let answers: Vec<&str> = units
            .split(' ')
            .map(|u| u.trim_matches('\''))
            // Like systemctl, a unit name without a type means a .service unit.
            .map(|u| if u.contains('.') { u.to_string() } else { format!("{u}.service") })
            .map(|u| fixture::UNITS.iter().find(|(name, _)| *name == u).map(|(_, a)| *a).unwrap_or("inactive"))
            .collect();
        let code = if answers.iter().all(|a| *a == "active") { 0 } else { 3 };
        return Script::Output { stdout: answers.join("\n") + "\n", stderr: String::new(), code };
    }
    if let Some((backlog, path)) = parse_tail(command) {
        if fixture::LOG_FILES.contains(&path.as_str()) {
            return Script::Tail { path, backlog: backlog.min(2000) };
        }
        return Script::Output {
            stdout: String::new(),
            stderr: format!("tail: cannot open '{path}' for reading: No such file or directory (ronin-pocket test server)\n"),
            code: 1,
        };
    }
    if command == "pocket-agent token" {
        if let Some(file) = &shared.config.agent_token_file
            && let Ok(token) = std::fs::read_to_string(file)
        {
            return out(format!("{}\n", token.trim()));
        }
        return Script::Output { stdout: String::new(), stderr: "sh: pocket-agent: not found\n".into(), code: 127 };
    }
    Script::Output {
        stdout: String::new(),
        stderr: "ronin-pocket test server: this command is not in the script\n".into(),
        code: 127,
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_publickey_offered(&mut self, _user: &str, offer: server::PublicKeyOffer<'_>) -> Result<Auth, Self::Error> {
        if authorized(&self.shared, offer.public_key) {
            Ok(Auth::Accept)
        } else {
            self.shared.counters.logins_refused.fetch_add(1, Ordering::Relaxed);
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey(&mut self, _user: &str, key: server::VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        if authorized(&self.shared, key.public_key) {
            self.shared.counters.logins_accepted.fetch_add(1, Ordering::Relaxed);
            Ok(Auth::Accept)
        } else {
            self.shared.counters.logins_refused.fetch_add(1, Ordering::Relaxed);
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(&mut self, _channel: Channel<Msg>, reply: ChannelOpenHandle, _session: &mut Session) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        // No interactive shell: the test server only answers scripted commands.
        session.channel_failure(channel)?;
        Ok(())
    }

    async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        self.shared.counters.commands.fetch_add(1, Ordering::Relaxed);
        let command = String::from_utf8_lossy(data).into_owned();
        session.channel_success(channel)?;
        let handle = session.handle();
        let (stop_tx, mut stop_rx) = watch::channel(false);
        self.stops.lock().await.insert(channel, stop_tx);
        let interval = self.shared.config.log_interval;
        let action = script(&self.shared, &command);
        tokio::spawn(async move {
            match action {
                Script::Output { stdout, stderr, code } => {
                    if !stdout.is_empty() {
                        let _ = handle.data(channel, stdout.into_bytes()).await;
                    }
                    if !stderr.is_empty() {
                        let _ = handle.extended_data(channel, 1, stderr.into_bytes()).await;
                    }
                    let _ = handle.exit_status_request(channel, code).await;
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                }
                Script::Tail { path, backlog } => {
                    let first = fixture::log_backlog(&path, backlog).join("\n") + "\n";
                    if handle.data(channel, first.into_bytes()).await.is_err() {
                        return;
                    }
                    let mut n = 5000u64;
                    loop {
                        tokio::select! {
                            _ = tokio::time::sleep(interval) => {}
                            _ = stop_rx.changed() => return,
                        }
                        n += 1;
                        let line = fixture::log_line(&path, n, fixture::now_ms()) + "\n";
                        if handle.data(channel, line.into_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Ok(())
    }

    async fn channel_eof(&mut self, channel: ChannelId, _session: &mut Session) -> Result<(), Self::Error> {
        if let Some(stop) = self.stops.lock().await.remove(&channel) {
            let _ = stop.send(true);
        }
        Ok(())
    }

    async fn channel_close(&mut self, channel: ChannelId, _session: &mut Session) -> Result<(), Self::Error> {
        if let Some(stop) = self.stops.lock().await.remove(&channel) {
            let _ = stop.send(true);
        }
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let allowed = matches!(host_to_connect, "127.0.0.1" | "localhost")
            && u16::try_from(port_to_connect).is_ok_and(|p| self.shared.config.forward_allow.contains(&p));
        if !allowed {
            self.shared.counters.tunnels_refused.fetch_add(1, Ordering::Relaxed);
            reply.reject(ChannelOpenFailure::AdministrativelyProhibited).await;
            return Ok(());
        }
        match TcpStream::connect(("127.0.0.1", port_to_connect as u16)).await {
            Ok(mut tcp) => {
                self.shared.counters.tunnels_opened.fetch_add(1, Ordering::Relaxed);
                reply.accept().await;
                tokio::spawn(async move {
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut tcp).await;
                });
            }
            Err(_) => {
                self.shared.counters.tunnels_refused.fetch_add(1, Ordering::Relaxed);
                reply.reject(ChannelOpenFailure::ConnectFailed).await;
            }
        }
        Ok(())
    }
}

/// Starts the server. Refuses any address that is not loopback.
pub async fn start(config: TestServerConfig) -> std::io::Result<RunningTestServer> {
    if !config.listen.ip().is_loopback() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "the test server listens on loopback addresses only"));
    }
    let mut ssh_config = server::Config::default();
    ssh_config.server_id = russh::SshId::Standard(SERVER_ID.into());
    let mut methods = MethodSet::empty();
    methods.push(MethodKind::PublicKey);
    ssh_config.methods = methods;
    ssh_config.auth_rejection_time = Duration::from_millis(200);
    ssh_config.auth_rejection_time_initial = Some(Duration::from_millis(0));
    ssh_config.inactivity_timeout = Some(Duration::from_secs(900));
    ssh_config.keys = vec![config.host_key.clone()];
    let fingerprint = config.host_key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let listener = TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    let counters = Arc::new(Counters::default());
    let mut server = ScriptServer {
        shared: Arc::new(Shared { config, health_reads: AtomicU64::new(0), counters: counters.clone() }),
    };
    // The running server borrows the listener and the server value, so both live in the task.
    let (handle_tx, handle_rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let running = server.run_on_socket(Arc::new(ssh_config), &listener);
        let _ = handle_tx.send(running.handle());
        let _ = running.await;
    });
    let handle = handle_rx.await.map_err(|_| std::io::Error::other("the test server task ended at start"))?;
    Ok(RunningTestServer { addr, fingerprint, counters, handle, task })
}

/// A new throwaway ed25519 host key.
pub fn throwaway_host_key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).expect("ed25519 key generation")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_commands_round_trip_through_the_quoting() {
        let cmd = pocket_core::agentless::tail_command("/var/log/it's here.log", 50).unwrap();
        assert_eq!(parse_tail(&cmd), Some((50, "/var/log/it's here.log".to_string())));
        assert_eq!(parse_tail("tail -n x -F -- '/a'"), None);
        assert_eq!(parse_tail("cat /etc/passwd"), None);
    }
}
