//! The agent's TOML configuration. Relative paths are resolved against the config file's folder.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use pocket_proto::ServiceKind;
use pocket_proto::validate;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    pub name: String,
    pub kind: ServiceKind,
    pub target: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogConfig {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub name: String,
    #[serde(default = "production")]
    pub environment: String,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub logs: Vec<String>,
}

fn production() -> String {
    "production".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default = "default_listen")]
    listen: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default = "default_token_file")]
    token_file: PathBuf,
    #[serde(default = "default_data_dir")]
    data_dir: PathBuf,
    #[serde(default = "default_sample")]
    sample_interval_secs: u64,
    #[serde(default = "default_history")]
    history_samples: usize,
    #[serde(default = "default_check")]
    check_interval_secs: u64,
    #[serde(default, rename = "service")]
    services: Vec<ServiceConfig>,
    #[serde(default, rename = "log")]
    logs: Vec<LogConfig>,
    #[serde(default, rename = "project")]
    projects: Vec<ProjectConfig>,
}

fn default_listen() -> String {
    format!("127.0.0.1:{}", pocket_proto::DEFAULT_AGENT_PORT)
}
fn default_token_file() -> PathBuf {
    PathBuf::from("token")
}
fn default_data_dir() -> PathBuf {
    PathBuf::from("data")
}
fn default_sample() -> u64 {
    5
}
fn default_history() -> usize {
    360
}
fn default_check() -> u64 {
    15
}

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub label: Option<String>,
    /// Reported instead of the machine's own host name, when set.
    pub hostname: Option<String>,
    pub token_file: PathBuf,
    pub data_dir: PathBuf,
    pub sample_interval_secs: u64,
    pub history_samples: usize,
    pub check_interval_secs: u64,
    pub services: Vec<ServiceConfig>,
    pub logs: Vec<LogConfig>,
    pub projects: Vec<ProjectConfig>,
}

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err(msg: impl Into<String>) -> ConfigError {
    ConfigError(msg.into())
}

fn check_service(s: &ServiceConfig) -> Result<(), ConfigError> {
    validate::name("service name", &s.name).map_err(|e| err(e.0))?;
    let t = &s.target;
    if t.is_empty() || t.len() > 256 || t.chars().any(validate::is_forbidden_char) || t.contains(' ') {
        return Err(err(format!("service {}: target must be 1 to 256 printable characters without spaces", s.name)));
    }
    match s.kind {
        ServiceKind::Tcp => {
            let (host, port) = t.rsplit_once(':').ok_or_else(|| err(format!("service {}: tcp target must be host:port", s.name)))?;
            if host.is_empty() || port.parse::<u16>().map_or(true, |p| p == 0) {
                return Err(err(format!("service {}: tcp target must be host:port", s.name)));
            }
        }
        ServiceKind::Http => {
            let rest = t
                .strip_prefix("http://")
                .ok_or_else(|| err(format!("service {}: http target must start with http:// (no TLS)", s.name)))?;
            let authority = rest.split('/').next().unwrap_or("");
            if authority.is_empty() || authority.contains('@') {
                return Err(err(format!("service {}: http target needs a host and no user info", s.name)));
            }
        }
        ServiceKind::Process => {
            if t.contains('/') || t.contains('\\') {
                return Err(err(format!("service {}: process target is a process name, not a path", s.name)));
            }
        }
        ServiceKind::Systemd => {
            if t.starts_with('-') || !t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_' | b'.' | b'@' | b'\\'))
            {
                return Err(err(format!("service {}: not a valid systemd unit name", s.name)));
            }
        }
    }
    Ok(())
}

fn unique<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> Result<HashSet<&'a str>, ConfigError> {
    let mut seen = HashSet::new();
    for n in names {
        if !seen.insert(n) {
            return Err(err(format!("two {what} entries are named {n}")));
        }
    }
    Ok(seen)
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|e| err(format!("cannot read {}: {e}", path.display())))?;
        Self::parse(&text, path)
    }

    pub fn parse(text: &str, path: &Path) -> Result<Config, ConfigError> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| err(format!("{}: {e}", path.display())))?;
        let listen: SocketAddr =
            raw.listen.parse().map_err(|_| err(format!("listen = {:?} is not an address like 127.0.0.1:47261", raw.listen)))?;
        if !listen.ip().is_loopback() {
            return Err(err(format!("listen = {listen}: pocket-agent listens on a loopback address only; the app reaches it through SSH")));
        }
        if let Some(label) = &raw.label {
            validate::text("label", label, 40).map_err(|e| err(e.0))?;
        }
        if let Some(hostname) = &raw.hostname {
            validate::name("hostname", hostname).map_err(|e| err(e.0))?;
        }
        if !(1..=3600).contains(&raw.sample_interval_secs) || !(5..=3600).contains(&raw.check_interval_secs) {
            return Err(err("sample_interval_secs must be 1-3600 and check_interval_secs 5-3600"));
        }
        if !(10..=10_000).contains(&raw.history_samples) {
            return Err(err("history_samples must be 10-10000"));
        }
        if raw.services.len() > 128 || raw.logs.len() > 64 || raw.projects.len() > 64 {
            return Err(err("at most 128 services, 64 logs and 64 projects"));
        }
        for s in &raw.services {
            check_service(s)?;
        }
        for l in &raw.logs {
            validate::name("log name", &l.name).map_err(|e| err(e.0))?;
        }
        let services = unique("service", raw.services.iter().map(|s| s.name.as_str()))?;
        let logs = unique("log", raw.logs.iter().map(|l| l.name.as_str()))?;
        unique("project", raw.projects.iter().map(|p| p.name.as_str()))?;
        for p in &raw.projects {
            validate::name("project name", &p.name).map_err(|e| err(e.0))?;
            validate::name("environment", &p.environment).map_err(|e| err(e.0))?;
            for s in &p.services {
                if !services.contains(s.as_str()) {
                    return Err(err(format!("project {} names service {s}, which is not configured", p.name)));
                }
            }
            for l in &p.logs {
                if !logs.contains(l.as_str()) {
                    return Err(err(format!("project {} names log {l}, which is not configured", p.name)));
                }
            }
        }
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let resolve = |p: &Path| if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
        Ok(Config {
            listen,
            label: raw.label,
            hostname: raw.hostname,
            token_file: resolve(&raw.token_file),
            data_dir: resolve(&raw.data_dir),
            sample_interval_secs: raw.sample_interval_secs,
            history_samples: raw.history_samples,
            check_interval_secs: raw.check_interval_secs,
            services: raw.services,
            logs: raw.logs.into_iter().map(|l| LogConfig { path: resolve(&l.path), name: l.name }).collect(),
            projects: raw.projects,
        })
    }

    /// Where to look when no --config is given: $POCKET_AGENT_CONFIG, then the platform default.
    pub fn default_path() -> PathBuf {
        if let Ok(p) = std::env::var("POCKET_AGENT_CONFIG") {
            return PathBuf::from(p);
        }
        if cfg!(windows) { PathBuf::from("pocket-agent.toml") } else { PathBuf::from("/etc/ronin-pocket/agent.toml") }
    }
}

/// The config `pocket-agent init` writes: commented, with examples that are off by default.
pub fn starter(listen_port: u16, label: &str) -> String {
    format!(
        "# pocket-agent configuration. Relative paths are relative to this file.\n\
# The agent listens on loopback only; Ronin Pocket reaches it through your SSH connection.\n\
listen = \"127.0.0.1:{listen_port}\"\n\
label = \"{label}\"\n\
# hostname = \"web-01\"     # reported instead of the machine's host name\n\
token_file = \"token\"\n\
data_dir = \"data\"\n\
sample_interval_secs = 5\n\
history_samples = 360\n\
check_interval_secs = 15\n\
\n\
# [[service]]\n\
# name = \"api\"\n\
# kind = \"tcp\"            # tcp | http | process | systemd\n\
# target = \"127.0.0.1:8080\"\n\
\n\
# [[log]]\n\
# name = \"api\"\n\
# path = \"/var/log/api/app.log\"\n\
\n\
# [[project]]\n\
# name = \"api\"\n\
# environment = \"production\"\n\
# services = [\"api\"]\n\
# logs = [\"api\"]\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse(text, Path::new("/etc/ronin-pocket/agent.toml"))
    }

    #[test]
    fn hostname_override_is_checked() {
        let c = parse("hostname = \"web-01\"").unwrap();
        assert_eq!(c.hostname.as_deref(), Some("web-01"));
        assert!(parse("hostname = \"web 01; rm\"").is_err());
        assert!(parse("").unwrap().hostname.is_none());
    }

    #[test]
    fn the_example_config_parses() {
        let c = parse(include_str!("../../../examples/pocket-agent.example.toml")).unwrap();
        assert_eq!(c.listen.port(), 47261);
        assert_eq!(c.services.len(), 4);
        assert_eq!(c.logs.len(), 2);
        assert_eq!(c.projects.len(), 2);
        assert!(c.token_file.ends_with("token"));
        assert_eq!(c.data_dir, PathBuf::from("/var/lib/ronin-pocket"));
    }

    #[test]
    fn starter_config_parses() {
        let c = parse(&starter(47261, "staging")).unwrap();
        assert_eq!(c.listen.port(), 47261);
        assert_eq!(c.label.as_deref(), Some("staging"));
        assert!(c.token_file.ends_with("token"));
        assert!(c.services.is_empty());
    }

    #[test]
    fn a_full_config_parses_and_resolves_paths() {
        let c = parse(
            r#"
            listen = "127.0.0.1:47261"
            [[service]]
            name = "api"
            kind = "http"
            target = "http://127.0.0.1:8080/health"
            [[service]]
            name = "db"
            kind = "systemd"
            target = "postgresql.service"
            [[log]]
            name = "api"
            path = "logs/api.log"
            [[project]]
            name = "api"
            services = ["api", "db"]
            logs = ["api"]
            "#,
        )
        .unwrap();
        assert_eq!(c.services.len(), 2);
        assert_eq!(c.logs[0].path, Path::new("/etc/ronin-pocket/logs/api.log"));
        assert_eq!(c.projects[0].environment, "production");
    }

    #[test]
    fn refuses_non_loopback_listen() {
        for addr in ["0.0.0.0:47261", "192.168.1.5:47261", "[::]:47261"] {
            let e = parse(&format!("listen = \"{addr}\"")).unwrap_err();
            assert!(e.0.contains("loopback"), "{addr}: {e}");
        }
        assert!(parse("listen = \"[::1]:47261\"").is_ok());
    }

    #[test]
    fn refuses_bad_entries() {
        let cases = [
            "unknown_key = 1",
            "[[service]]\nname = \"a\"\nkind = \"tcp\"\ntarget = \"nohostport\"",
            "[[service]]\nname = \"a\"\nkind = \"http\"\ntarget = \"https://x/\"",
            "[[service]]\nname = \"a\"\nkind = \"http\"\ntarget = \"http://user@x/\"",
            "[[service]]\nname = \"a\"\nkind = \"systemd\"\ntarget = \"--help\"",
            "[[service]]\nname = \"a\"\nkind = \"process\"\ntarget = \"/usr/bin/x\"",
            "[[service]]\nname = \"../a\"\nkind = \"tcp\"\ntarget = \"h:1\"",
            "[[service]]\nname = \"a\"\nkind = \"shell\"\ntarget = \"rm -rf /\"",
            "[[log]]\nname = \"a\"\npath = \"/x\"\n[[log]]\nname = \"a\"\npath = \"/y\"",
            "[[project]]\nname = \"p\"\nservices = [\"ghost\"]",
            "label = \"bad\\u0007bell\"",
            "history_samples = 1",
        ];
        for text in cases {
            assert!(parse(text).is_err(), "should refuse:\n{text}");
        }
    }
}
