//! pocket-agent: the server side of Ronin Pocket.
//!
//!   pocket-agent init [--dir DIR] [--port PORT] [--label TEXT]
//!   pocket-agent serve [--config FILE]
//!   pocket-agent notify deploy --project NAME --version V [--status started|succeeded|failed|rolled_back]
//!                       [--environment ENV] [--commit SHA] [--message TEXT] [--actor NAME] [--config FILE]
//!   pocket-agent token [--config FILE]
//!   pocket-agent check [--config FILE]
//!   pocket-agent version
//!
//! Exit status: 0 done, 1 runtime error, 2 invalid command line, configuration or input.

mod checks;
mod collect;
mod config;
mod deploys;
mod logs;
mod server;
mod token;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use config::Config;
use pocket_proto::http::{self, Limits};
use pocket_proto::{DeployInput, DeployStatus, now_ms};
use tokio::io::AsyncWriteExt;

const USAGE: &str = "usage:
  pocket-agent init [--dir DIR] [--port PORT] [--label TEXT]
  pocket-agent serve [--config FILE]
  pocket-agent notify deploy --project NAME --version V [--status started|succeeded|failed|rolled_back]
                      [--environment ENV] [--commit SHA] [--message TEXT] [--actor NAME] [--config FILE]
  pocket-agent token [--config FILE]
  pocket-agent check [--config FILE]
  pocket-agent version";

fn fail(code: i32, message: impl std::fmt::Display) -> ! {
    eprintln!("pocket-agent: {message}");
    std::process::exit(code)
}

/// `--name value` pairs; every flag takes exactly one value.
fn flags(args: &[String], allowed: &[&str]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--").filter(|n| allowed.contains(n)) else {
            fail(2, format!("unexpected argument {a:?}\n{USAGE}"));
        };
        let Some(value) = it.next() else { fail(2, format!("--{name} needs a value")) };
        if out.insert(name.to_string(), value.clone()).is_some() {
            fail(2, format!("--{name} given twice"));
        }
    }
    out
}

fn load_config(f: &HashMap<String, String>) -> Config {
    let path = f.get("config").map(PathBuf::from).unwrap_or_else(Config::default_path);
    Config::load(&path).unwrap_or_else(|e| fail(2, e))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else { fail(2, USAGE) };
    let rest = &args[1..];
    match command.as_str() {
        "init" => init(&flags(rest, &["dir", "port", "label"])),
        "serve" => serve(load_config(&flags(rest, &["config"]))),
        "notify" => {
            if rest.first().map(String::as_str) != Some("deploy") {
                fail(2, format!("only 'notify deploy' exists\n{USAGE}"));
            }
            notify(&flags(&rest[1..], &["project", "version", "status", "environment", "commit", "message", "actor", "config"]))
        }
        "token" => {
            let config = load_config(&flags(rest, &["config"]));
            match token::load(&config.token_file) {
                Ok(t) => println!("{t}"),
                Err(e) => fail(1, e),
            }
        }
        "check" => check(load_config(&flags(rest, &["config"]))),
        "version" | "--version" => println!("pocket-agent {} (API {})", env!("CARGO_PKG_VERSION"), pocket_proto::API_VERSION),
        "help" | "--help" | "-h" => println!("{USAGE}"),
        other => fail(2, format!("unknown command {other:?}\n{USAGE}")),
    }
}

fn init(f: &HashMap<String, String>) {
    let dir = PathBuf::from(f.get("dir").cloned().unwrap_or_else(|| ".".into()));
    let port: u16 = f
        .get("port")
        .map_or(Ok(pocket_proto::DEFAULT_AGENT_PORT), |p| p.parse())
        .unwrap_or_else(|_| fail(2, "--port must be a number"));
    let label = f.get("label").cloned().unwrap_or_else(|| "server".into());
    if pocket_proto::validate::text("label", &label, 40).is_err() || label.contains('"') || label.contains('\\') {
        fail(2, "--label must be up to 40 printable characters without quotes or backslashes");
    }
    let config_path = dir.join("agent.toml");
    if config_path.exists() {
        fail(1, format!("{} exists already; not replacing it", config_path.display()));
    }
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| fail(1, format!("cannot create {}: {e}", dir.display())));
    let text = config::starter(port, &label);
    Config::parse(&text, &config_path).unwrap_or_else(|e| fail(1, format!("internal: starter config invalid: {e}")));
    std::fs::write(&config_path, text).unwrap_or_else(|e| fail(1, format!("cannot write {}: {e}", config_path.display())));
    let token_path = dir.join("token");
    token::write_new(&token_path, false).unwrap_or_else(|e| fail(1, format!("cannot write {}: {e}", token_path.display())));
    println!("wrote {} and {}", config_path.display(), token_path.display());
    println!("next: edit the services, logs and projects in agent.toml, then run: pocket-agent serve --config {}", config_path.display());
}

fn check(config: Config) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap_or_else(|e| fail(1, e));
    rt.block_on(async {
        match token::load(&config.token_file) {
            Ok(_) => println!("token: ok"),
            Err(e) => println!("token: PROBLEM: {e}"),
        }
        let collector = Arc::new(tokio::sync::Mutex::new(collect::Collector::new().unwrap_or_else(|e| fail(1, e))));
        for s in checks::check_all(&config.services, &collector).await {
            println!("service {:<20} {:?} {}", s.name, s.state, s.detail);
        }
        for l in &config.logs {
            println!("log {:<24} {}", l.name, if l.path.exists() { "found" } else { "missing" });
        }
    });
}

fn serve(config: Config) {
    let token = token::load(&config.token_file).unwrap_or_else(|e| fail(2, format!("{e}\nrun 'pocket-agent init' to create one")));
    let journal = deploys::Journal::open(&config.data_dir).unwrap_or_else(|e| fail(1, format!("cannot open {}: {e}", config.data_dir.display())));
    for w in &journal.warnings {
        eprintln!("pocket-agent: {w}");
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap_or_else(|e| fail(1, e));
    rt.block_on(async move {
        let listen = config.listen;
        let state = Arc::new(server::State::new(config, token, journal).unwrap_or_else(|e| fail(1, e)));
        // Two readings so the first snapshot already has CPU use; then the first service checks.
        state.sample().await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        state.sample().await;
        state.run_checks().await;
        let recorded = state.journal.lock().await.ingest_spool();
        if recorded > 0 {
            println!("recorded {recorded} spooled deploy events");
        }
        let listener = tokio::net::TcpListener::bind(listen).await.unwrap_or_else(|e| fail(1, format!("cannot listen on {listen}: {e}")));
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        server::spawn_background(state.clone(), stop_rx.clone());
        println!("pocket-agent {} listening on {listen} (loopback only)", env!("CARGO_PKG_VERSION"));
        tokio::select! {
            _ = server::serve(state, listener, stop_rx) => {}
            _ = tokio::signal::ctrl_c() => {
                let _ = stop_tx.send(true);
                println!("pocket-agent stopping");
            }
        }
    });
}

fn notify(f: &HashMap<String, String>) {
    let config = load_config(f);
    let need = |k: &str| f.get(k).cloned().unwrap_or_else(|| fail(2, format!("--{k} is required\n{USAGE}")));
    let status_text = f.get("status").cloned().unwrap_or_else(|| "succeeded".into());
    let status = DeployStatus::parse(&status_text).unwrap_or_else(|| fail(2, "--status must be started, succeeded, failed or rolled_back"));
    let input = DeployInput {
        project: need("project"),
        environment: f.get("environment").cloned().unwrap_or_else(|| "production".into()),
        version: need("version"),
        status,
        commit: f.get("commit").cloned(),
        message: f.get("message").cloned().unwrap_or_default(),
        actor: f.get("actor").cloned(),
    };
    pocket_proto::validate::deploy_input(&input).unwrap_or_else(|e| fail(2, e));
    let token = token::load(&config.token_file).unwrap_or_else(|e| fail(1, e));
    let body = serde_json::to_vec(&input).unwrap_or_else(|e| fail(1, e));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap_or_else(|e| fail(1, e));
    let sent = rt.block_on(async {
        let exchange = async {
            let mut stream = tokio::net::TcpStream::connect(config.listen).await?;
            stream.write_all(&http::encode_request("POST", "/v1/deploys", &token, Some(&body))).await?;
            http::read_response(&mut stream, Limits::RESPONSE).await.map_err(std::io::Error::other)
        };
        tokio::time::timeout(Duration::from_secs(5), exchange).await
    });
    match sent {
        Ok(Ok(resp)) if resp.status == 201 => {
            let event: pocket_proto::DeployEvent = serde_json::from_slice(&resp.body).unwrap_or_else(|e| fail(1, e));
            println!("recorded deploy #{} {} {} {:?}", event.seq, event.project, event.version, event.status);
        }
        Ok(Ok(resp)) => {
            let msg = serde_json::from_slice::<pocket_proto::ApiError>(&resp.body).map(|e| e.error).unwrap_or_default();
            fail(if resp.status == 400 { 2 } else { 1 }, format!("the agent refused the event (HTTP {}): {msg}", resp.status));
        }
        Ok(Err(_)) | Err(_) => {
            let entry = deploys::SpoolEntry { at: now_ms(), input };
            match deploys::write_spool(&config.data_dir, &entry) {
                Ok(path) => println!(
                    "the agent is not reachable at {}; queued {} (recorded when the agent runs)",
                    config.listen,
                    path.display()
                ),
                Err(e) => fail(1, format!("the agent is not reachable and the spool cannot be written: {e}")),
            }
        }
    }
}
