//! TEST ONLY: runs the scripted Ronin Pocket test server.
//!
//! pocket-testserver --listen 127.0.0.1:47262 --state DIR [--new-host-key] [--forward PORT]...
//!                   [--agent-token-file FILE] [--log-interval-ms MS] [--exit-after-secs N]
//!
//! DIR keeps the throwaway host key (host_key), its fingerprint (fingerprint.txt) and the
//! authorized_keys file the server reads at every login. Prints "ready" when it accepts connections.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use pocket_testserver::{TestServerConfig, start, throwaway_host_key};
use russh::keys::{PrivateKey, ssh_key::LineEnding};

struct Args {
    listen: SocketAddr,
    state: PathBuf,
    new_host_key: bool,
    forward: Vec<u16>,
    agent_token_file: Option<PathBuf>,
    log_interval_ms: u64,
    exit_after_secs: Option<u64>,
}

fn usage() -> ! {
    eprintln!(
        "usage: pocket-testserver --listen 127.0.0.1:PORT --state DIR [--new-host-key] [--forward PORT]... \
[--agent-token-file FILE] [--log-interval-ms MS] [--exit-after-secs N]"
    );
    std::process::exit(2)
}

fn parse_args() -> Args {
    let mut args = std::env::args().skip(1);
    let mut listen = None;
    let mut state = None;
    let mut out = Args {
        listen: "127.0.0.1:0".parse().expect("literal"),
        state: PathBuf::new(),
        new_host_key: false,
        forward: Vec::new(),
        agent_token_file: None,
        log_interval_ms: 700,
        exit_after_secs: None,
    };
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--listen" => listen = Some(value().parse::<SocketAddr>().unwrap_or_else(|_| usage())),
            "--state" => state = Some(PathBuf::from(value())),
            "--new-host-key" => out.new_host_key = true,
            "--forward" => out.forward.push(value().parse().unwrap_or_else(|_| usage())),
            "--agent-token-file" => out.agent_token_file = Some(PathBuf::from(value())),
            "--log-interval-ms" => out.log_interval_ms = value().parse().unwrap_or_else(|_| usage()),
            "--exit-after-secs" => out.exit_after_secs = Some(value().parse().unwrap_or_else(|_| usage())),
            _ => usage(),
        }
    }
    out.listen = listen.unwrap_or_else(|| usage());
    out.state = state.unwrap_or_else(|| usage());
    out
}

fn load_or_create_host_key(state: &std::path::Path, fresh: bool) -> std::io::Result<PrivateKey> {
    std::fs::create_dir_all(state)?;
    let path = state.join("host_key");
    if !fresh && let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(key) = PrivateKey::from_openssh(text.as_bytes()) {
            return Ok(key);
        }
        eprintln!("test server: host_key is unreadable, making a new one");
    }
    let key = throwaway_host_key();
    let text = key.to_openssh(LineEnding::LF).map_err(std::io::Error::other)?;
    std::fs::write(&path, text.as_bytes())?;
    Ok(key)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args = parse_args();
    if !args.listen.ip().is_loopback() {
        eprintln!("test server: refusing {}: loopback addresses only", args.listen);
        std::process::exit(2);
    }
    let host_key = match load_or_create_host_key(&args.state, args.new_host_key) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("test server: cannot prepare {}: {e}", args.state.display());
            std::process::exit(1);
        }
    };
    let authorized = args.state.join("authorized_keys");
    if !authorized.exists() {
        let _ = std::fs::write(&authorized, b"# public keys allowed to log in to the Ronin Pocket test server\n");
    }
    let config = TestServerConfig {
        listen: args.listen,
        host_key,
        authorized_keys_file: authorized,
        forward_allow: args.forward,
        agent_token_file: args.agent_token_file,
        log_interval: Duration::from_millis(args.log_interval_ms.clamp(50, 60_000)),
    };
    let server = match start(config).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("test server: cannot listen on {}: {e}", args.listen);
            std::process::exit(1);
        }
    };
    let _ = std::fs::write(args.state.join("fingerprint.txt"), format!("{}\n", server.fingerprint));
    println!("RONIN POCKET TEST SERVER - scripted data, throwaway keys, not a real machine");
    println!("listening on {}", server.addr);
    println!("host key {}", server.fingerprint);
    println!("ready");
    let deadline = async {
        match args.exit_after_secs {
            Some(s) => tokio::time::sleep(Duration::from_secs(s)).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = deadline => println!("exit-after-secs reached"),
    }
    server.stop().await;
}
