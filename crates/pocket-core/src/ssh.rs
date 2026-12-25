//! The SSH client: russh with the host-key policy of [`crate::hostkey`], public-key login only.
//!
//! [`connect`] fails closed: an unknown host key ends the connection attempt and returns the key so
//! the user can confirm it (the app then pins it and connects again); a changed key or a host
//! certificate ends it for good. Password and keyboard-interactive login are never attempted.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, Handle, Msg};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelStream, Disconnect};
use tokio::sync::{mpsc, watch};

use crate::hostkey::{HostPin, PresentedKey, Verdict, verify};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    #[error("first connection to this server: confirm its host key")]
    UnknownHost(PresentedKey),
    #[error("the server's host key changed; the connection was blocked")]
    HostKeyMismatch { pinned: HostPin, presented: PresentedKey },
    #[error("the server presented a host certificate; Ronin Pocket pins plain host keys only")]
    CertificateNotSupported,
    #[error("the server refused the key")]
    AuthRejected,
    #[error("cannot reach the server: {0}")]
    Unreachable(String),
    #[error("timed out while {0}")]
    Timeout(&'static str),
    #[error("SSH error: {0}")]
    Protocol(String),
    #[error("the command printed more than {0} bytes")]
    OutputTooLarge(usize),
    #[error("the server refused the channel: {0}")]
    ChannelRefused(String),
}

impl SshError {
    /// True for failures that mean "no network path", as opposed to a refusal by the server.
    pub fn is_network(&self) -> bool {
        matches!(self, SshError::Unreachable(_) | SshError::Timeout(_))
    }
}

enum Outcome {
    Checked(Verdict),
    Certificate,
}

struct PinCheck {
    host: String,
    port: u16,
    pins: Vec<HostPin>,
    outcome: Arc<Mutex<Option<Outcome>>>,
    presented: Arc<Mutex<Option<PresentedKey>>>,
}

impl client::Handler for PinCheck {
    type Error = russh::Error;

    async fn check_server_key(&mut self, server_public_key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let (outcome, accept) = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                let presented = PresentedKey::from_public_key(key);
                let verdict = verify(&self.pins, &self.host, self.port, &presented);
                let accept = verdict == Verdict::Trusted;
                *self.presented.lock().expect("lock") = Some(presented);
                (Outcome::Checked(verdict), accept)
            }
            PublicKeyOrCertificate::Certificate(_) => (Outcome::Certificate, false),
        };
        *self.outcome.lock().expect("lock") = Some(outcome);
        Ok(accept)
    }
}

/// An authenticated SSH connection.
pub struct SshSession {
    handle: Handle<PinCheck>,
    pub target: Target,
    pub host_key: PresentedKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_status: Option<u32>,
}

impl ExecOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// What a streaming command produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Lines(Vec<String>),
    Stderr(String),
    Exit(Option<u32>),
}

fn client_config() -> client::Config {
    let mut config = client::Config::default();
    // Close a connection nobody uses; keepalives notice a dead peer within about 45 seconds.
    config.inactivity_timeout = Some(Duration::from_secs(600));
    config.keepalive_interval = Some(Duration::from_secs(15));
    config.keepalive_max = 3;
    config.nodelay = true;
    config
}

fn map_connect_error(e: russh::Error, target: &Target) -> SshError {
    match e {
        russh::Error::IO(io) => SshError::Unreachable(format!("{}:{}: {io}", target.host, target.port)),
        russh::Error::ConnectionTimeout | russh::Error::KeepaliveTimeout | russh::Error::InactivityTimeout => {
            SshError::Timeout("connecting")
        }
        other => SshError::Protocol(other.to_string()),
    }
}

/// Connects, checks the host key against `pins`, and logs in with `key`.
pub async fn connect(target: &Target, key: &PrivateKey, pins: &[HostPin], timeout: Duration) -> Result<SshSession, SshError> {
    let outcome = Arc::new(Mutex::new(None));
    let presented = Arc::new(Mutex::new(None));
    let handler = PinCheck {
        host: target.host.clone(),
        port: target.port,
        pins: pins.to_vec(),
        outcome: outcome.clone(),
        presented: presented.clone(),
    };
    let config = Arc::new(client_config());
    let attempt = client::connect(config, (target.host.as_str(), target.port), handler);
    let result = tokio::time::timeout(timeout, attempt).await;
    let checked = outcome.lock().expect("lock").take();
    let mut handle = match (result, checked) {
        (_, Some(Outcome::Certificate)) => return Err(SshError::CertificateNotSupported),
        (_, Some(Outcome::Checked(Verdict::Unknown { presented }))) => return Err(SshError::UnknownHost(presented)),
        (_, Some(Outcome::Checked(Verdict::Mismatch { pinned, presented }))) => {
            return Err(SshError::HostKeyMismatch { pinned, presented });
        }
        (Err(_), _) => return Err(SshError::Timeout("connecting")),
        (Ok(Err(e)), _) => return Err(map_connect_error(e, target)),
        (Ok(Ok(handle)), Some(Outcome::Checked(Verdict::Trusted))) => handle,
        (Ok(Ok(_)), None) => return Err(SshError::Protocol("the host key was never checked".into())),
    };
    let host_key = presented.lock().expect("lock").take().ok_or_else(|| SshError::Protocol("no host key".into()))?;
    let auth = tokio::time::timeout(
        timeout,
        handle.authenticate_publickey(target.user.clone(), PrivateKeyWithHashAlg::new(Arc::new(key.clone()), None)),
    )
    .await
    .map_err(|_| SshError::Timeout("logging in"))?
    .map_err(|e| SshError::Protocol(e.to_string()))?;
    if !auth.success() {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        return Err(SshError::AuthRejected);
    }
    Ok(SshSession { handle, target: target.clone(), host_key })
}

impl SshSession {
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Runs one command and collects its output, at most `max_output` bytes of stdout+stderr.
    pub async fn exec(&self, command: &str, max_output: usize, timeout: Duration) -> Result<ExecOutput, SshError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut channel = tokio::time::timeout_at(deadline, self.handle.channel_open_session())
            .await
            .map_err(|_| SshError::Timeout("opening a channel"))?
            .map_err(|e| SshError::ChannelRefused(e.to_string()))?;
        channel.exec(true, command).await.map_err(|e| SshError::Protocol(e.to_string()))?;
        let mut out = ExecOutput { stdout: Vec::new(), stderr: Vec::new(), exit_status: None };
        loop {
            let msg = match tokio::time::timeout_at(deadline, channel.wait()).await {
                Ok(m) => m,
                Err(_) => {
                    let _ = channel.close().await;
                    return Err(SshError::Timeout("running a command"));
                }
            };
            match msg {
                Some(ChannelMsg::Data { data }) => out.stdout.extend_from_slice(&data),
                Some(ChannelMsg::ExtendedData { data, ext: 1 }) => out.stderr.extend_from_slice(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => out.exit_status = Some(exit_status),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            }
            if out.stdout.len() + out.stderr.len() > max_output {
                let _ = channel.close().await;
                return Err(SshError::OutputTooLarge(max_output));
            }
        }
        Ok(out)
    }

    /// Starts a long-running command (such as `tail -F`) and forwards complete lines to `sink`
    /// until the command ends, `stop` turns true, or the receiver is dropped. Partial lines longer
    /// than 64 KiB are flushed as a line of their own.
    pub async fn stream_lines(
        &self,
        command: &str,
        sink: mpsc::Sender<StreamEvent>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<(), SshError> {
        let mut channel = self.handle.channel_open_session().await.map_err(|e| SshError::ChannelRefused(e.to_string()))?;
        channel.exec(true, command).await.map_err(|e| SshError::Protocol(e.to_string()))?;
        let mut pending: Vec<u8> = Vec::new();
        let mut exit = None;
        loop {
            tokio::select! {
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow() {
                        let _ = channel.close().await;
                        return Ok(());
                    }
                }
                msg = channel.wait() => match msg {
                    Some(ChannelMsg::Data { data }) => {
                        pending.extend_from_slice(&data);
                        let mut lines = Vec::new();
                        while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
                            let line: Vec<u8> = pending.drain(..=pos).collect();
                            lines.push(String::from_utf8_lossy(&line[..line.len() - 1]).into_owned());
                        }
                        if pending.len() > 64 * 1024 {
                            lines.push(String::from_utf8_lossy(&pending).into_owned());
                            pending.clear();
                        }
                        if !lines.is_empty() && sink.send(StreamEvent::Lines(lines)).await.is_err() {
                            let _ = channel.close().await;
                            return Ok(());
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        let text = String::from_utf8_lossy(&data).chars().take(2000).collect();
                        if sink.send(StreamEvent::Stderr(text)).await.is_err() {
                            let _ = channel.close().await;
                            return Ok(());
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => exit = Some(exit_status),
                    Some(ChannelMsg::Close) | None => {
                        if !pending.is_empty() {
                            let _ = sink.send(StreamEvent::Lines(vec![String::from_utf8_lossy(&pending).into_owned()])).await;
                        }
                        let _ = sink.send(StreamEvent::Exit(exit)).await;
                        return Ok(());
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// Opens a direct-tcpip channel to `127.0.0.1:port` on the server: a byte stream to a service
    /// that listens only on the server's loopback (pocket-agent).
    pub async fn open_loopback_tunnel(&self, port: u16, timeout: Duration) -> Result<ChannelStream<Msg>, SshError> {
        let channel = tokio::time::timeout(timeout, self.handle.channel_open_direct_tcpip("127.0.0.1", port as u32, "127.0.0.1", 0))
            .await
            .map_err(|_| SshError::Timeout("opening the tunnel"))?
            .map_err(|e| SshError::ChannelRefused(e.to_string()))?;
        Ok(channel.into_stream())
    }

    pub async fn close(&self) {
        let _ = self.handle.disconnect(Disconnect::ByApplication, "", "en").await;
    }
}
