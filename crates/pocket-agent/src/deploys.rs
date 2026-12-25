//! The deploy journal: one JSON event per line in `<data_dir>/deploys.jsonl`, written only by the
//! running agent. `pocket-agent notify` posts to the agent; when the agent is not running it drops
//! the event into `<data_dir>/spool/` (one atomically written file per event), and the agent
//! records spooled events when it starts and every few seconds after.
//!
//! Loading is forgiving: a cut-off last line (a crash mid-write), lines that do not parse, fail
//! validation or break the sequence order are skipped with a warning and the file is rewritten
//! without them.

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use pocket_proto::fsutil::write_atomic;
use pocket_proto::{DeployEvent, DeployInput, ProjectState, ProjectStatus, ServiceState, ServiceStatus, validate};
use serde::{Deserialize, Serialize};

use crate::config::ProjectConfig;

/// Events kept in memory and in the file; older ones are compacted away.
pub const MAX_KEEP: usize = 5000;
const MAX_SPOOL_FILE: u64 = 16 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpoolEntry {
    pub at: i64,
    pub input: DeployInput,
}

pub struct Journal {
    path: PathBuf,
    spool: PathBuf,
    events: VecDeque<DeployEvent>,
    lines_in_file: usize,
    next_seq: u64,
    max_keep: usize,
    pub warnings: Vec<String>,
}

fn event_is_valid(e: &DeployEvent) -> bool {
    let input = DeployInput {
        project: e.project.clone(),
        environment: e.environment.clone(),
        version: e.version.clone(),
        status: e.status,
        commit: e.commit.clone(),
        message: e.message.clone(),
        actor: e.actor.clone(),
    };
    validate::deploy_input(&input).is_ok() && e.seq > 0
}

impl Journal {
    pub fn open(data_dir: &Path) -> std::io::Result<Journal> {
        Self::open_with_limit(data_dir, MAX_KEEP)
    }

    /// Like [`Journal::open`] with another bound on the kept events (tests use a small one).
    pub fn open_with_limit(data_dir: &Path, max_keep: usize) -> std::io::Result<Journal> {
        fs::create_dir_all(data_dir)?;
        let spool = data_dir.join("spool");
        fs::create_dir_all(&spool)?;
        let path = data_dir.join("deploys.jsonl");
        let mut journal = Journal {
            path,
            spool,
            events: VecDeque::new(),
            lines_in_file: 0,
            next_seq: 1,
            max_keep: max_keep.max(1),
            warnings: Vec::new(),
        };
        let bytes = match fs::read(&journal.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(journal),
            Err(e) => return Err(e),
        };
        let mut rewrite = false;
        let complete_len = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        if complete_len < bytes.len() {
            journal.warnings.push(format!("deploys.jsonl ended in a cut-off line ({} bytes); it was dropped", bytes.len() - complete_len));
            rewrite = true;
        }
        let text = String::from_utf8_lossy(&bytes[..complete_len]);
        let mut last_seq = 0;
        let mut skipped = 0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<DeployEvent>(line) {
                Ok(e) if event_is_valid(&e) && e.seq > last_seq => {
                    last_seq = e.seq;
                    journal.events.push_back(e);
                    if journal.events.len() > journal.max_keep {
                        journal.events.pop_front();
                        rewrite = true;
                    }
                }
                _ => skipped += 1,
            }
        }
        if skipped > 0 {
            journal.warnings.push(format!("deploys.jsonl had {skipped} damaged or out-of-order lines; they were dropped"));
            rewrite = true;
        }
        journal.next_seq = last_seq + 1;
        journal.lines_in_file = journal.events.len();
        if rewrite {
            journal.rewrite()?;
        }
        Ok(journal)
    }

    fn rewrite(&mut self) -> std::io::Result<()> {
        let mut out = Vec::new();
        for e in &self.events {
            serde_json::to_writer(&mut out, e).map_err(std::io::Error::other)?;
            out.push(b'\n');
        }
        write_atomic(&self.path, &out)?;
        self.lines_in_file = self.events.len();
        Ok(())
    }

    /// Validates and appends one event. Returns the recorded event.
    pub fn record(&mut self, input: DeployInput, at: i64) -> Result<DeployEvent, String> {
        validate::deploy_input(&input).map_err(|e| e.0)?;
        let event = DeployEvent {
            seq: self.next_seq,
            at,
            project: input.project,
            environment: input.environment,
            version: input.version,
            status: input.status,
            commit: input.commit,
            message: input.message,
            actor: input.actor,
        };
        let mut line = serde_json::to_vec(&event).map_err(|e| e.to_string())?;
        line.push(b'\n');
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| e.to_string())?;
        f.write_all(&line).map_err(|e| e.to_string())?;
        f.sync_data().map_err(|e| e.to_string())?;
        self.next_seq += 1;
        self.lines_in_file += 1;
        self.events.push_back(event.clone());
        if self.events.len() > self.max_keep {
            self.events.pop_front();
        }
        if self.lines_in_file > self.max_keep * 2 {
            self.rewrite().map_err(|e| e.to_string())?;
        }
        Ok(event)
    }

    /// Records spooled events in file-name order and deletes their files. Returns how many.
    pub fn ingest_spool(&mut self) -> usize {
        let Ok(dir) = fs::read_dir(&self.spool) else { return 0 };
        let mut files: Vec<PathBuf> =
            dir.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        let mut recorded = 0;
        for file in files {
            let parsed = fs::metadata(&file)
                .ok()
                .filter(|m| m.len() <= MAX_SPOOL_FILE)
                .and_then(|_| fs::read(&file).ok())
                .and_then(|b| serde_json::from_slice::<SpoolEntry>(&b).ok());
            match parsed {
                Some(entry) => match self.record(entry.input, entry.at) {
                    Ok(_) => recorded += 1,
                    Err(e) => self.warnings.push(format!("spool file {} refused: {e}", file.display())),
                },
                None => self.warnings.push(format!("spool file {} is not a deploy event; removed", file.display())),
            }
            let _ = fs::remove_file(&file);
        }
        recorded
    }

    pub fn after(&self, seq: u64, limit: usize) -> Vec<DeployEvent> {
        self.events.iter().filter(|e| e.seq > seq).take(limit).cloned().collect()
    }

    pub fn latest_seq(&self) -> u64 {
        self.next_seq - 1
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Status of every configured project plus any project that only appears in deploy events.
    pub fn projects(&self, configured: &[ProjectConfig], services: &[ServiceStatus]) -> Vec<ProjectStatus> {
        let mut names: Vec<(String, String, Vec<String>, Vec<String>)> =
            configured.iter().map(|p| (p.name.clone(), p.environment.clone(), p.services.clone(), p.logs.clone())).collect();
        for e in &self.events {
            if !names.iter().any(|(n, env, _, _)| *n == e.project && *env == e.environment) {
                names.push((e.project.clone(), e.environment.clone(), Vec::new(), Vec::new()));
            }
        }
        names
            .into_iter()
            .map(|(name, environment, svc, logs)| {
                let mine = || self.events.iter().rev().filter(|e| e.project == name && e.environment == environment);
                let last = mine().next().cloned();
                let last_ok = mine().find(|e| e.status == pocket_proto::DeployStatus::Succeeded).cloned();
                let any_down = svc.iter().any(|s| services.iter().find(|x| &x.name == s).is_none_or(|x| x.state != ServiceState::Up));
                let state = match &last {
                    None => ProjectState::Unknown,
                    Some(e) => match e.status {
                        pocket_proto::DeployStatus::Started => ProjectState::Deploying,
                        pocket_proto::DeployStatus::Failed | pocket_proto::DeployStatus::RolledBack => ProjectState::Failed,
                        pocket_proto::DeployStatus::Succeeded if any_down => ProjectState::Degraded,
                        pocket_proto::DeployStatus::Succeeded => ProjectState::Live,
                    },
                };
                ProjectStatus {
                    version: last_ok.as_ref().map(|e| e.version.clone()),
                    commit: last_ok.as_ref().and_then(|e| e.commit.clone()),
                    name,
                    environment,
                    state,
                    last_deploy: last,
                    services: svc,
                    logs,
                }
            })
            .collect()
    }
}

/// Writes one event into the spool folder (used by `notify` when the agent cannot be reached).
pub fn write_spool(data_dir: &Path, entry: &SpoolEntry) -> std::io::Result<PathBuf> {
    validate::deploy_input(&entry.input).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.0))?;
    let dir = data_dir.join("spool");
    fs::create_dir_all(&dir)?;
    let mut suffix = [0u8; 4];
    rand::fill(&mut suffix);
    let name = format!("{:016}-{}.json", entry.at.max(0), suffix.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let path = dir.join(name);
    write_atomic(&path, &serde_json::to_vec(entry).map_err(std::io::Error::other)?)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocket_proto::DeployStatus;

    /// A fresh folder under the repository's `.scratch/test-tmp`, removed with the returned value.
    fn dir(name: &str) -> pocket_proto::testdir::TestDir {
        pocket_proto::testdir::TestDir::new(&format!("agent-deploys-{name}"))
    }

    fn input(project: &str, version: &str, status: DeployStatus) -> DeployInput {
        DeployInput {
            project: project.into(),
            environment: "production".into(),
            version: version.into(),
            status,
            commit: Some("abc1234".into()),
            message: "test deploy".into(),
            actor: None,
        }
    }

    #[test]
    fn records_and_reloads_in_order() {
        let d = dir("reload");
        let mut j = Journal::open(&d).unwrap();
        assert_eq!(j.record(input("api", "1.0.0", DeployStatus::Started), 10).unwrap().seq, 1);
        assert_eq!(j.record(input("api", "1.0.0", DeployStatus::Succeeded), 20).unwrap().seq, 2);
        let j = Journal::open(&d).unwrap();
        assert_eq!(j.latest_seq(), 2);
        assert_eq!(j.after(1, 10).len(), 1);
        assert!(j.warnings.is_empty());
    }

    #[test]
    fn refuses_invalid_input() {
        let d = dir("invalid");
        let mut j = Journal::open(&d).unwrap();
        assert!(j.record(input("../etc", "1", DeployStatus::Started), 1).is_err());
        let mut i = input("api", "1", DeployStatus::Started);
        i.message = "\u{1b}[2Jcleared".into();
        assert!(j.record(i, 1).is_err());
        assert_eq!(j.latest_seq(), 0);
    }

    #[test]
    fn a_cut_off_last_line_is_dropped_and_the_next_write_is_clean() {
        let d = dir("cut");
        let mut j = Journal::open(&d).unwrap();
        j.record(input("api", "1.0.0", DeployStatus::Succeeded), 10).unwrap();
        let path = d.join("deploys.jsonl");
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"{\"seq\":2,\"at\":11,\"proj");
        fs::write(&path, &bytes).unwrap();
        let mut j = Journal::open(&d).unwrap();
        assert_eq!(j.warnings.len(), 1, "{:?}", j.warnings);
        assert_eq!(j.record(input("api", "1.0.1", DeployStatus::Succeeded), 12).unwrap().seq, 2);
        let j = Journal::open(&d).unwrap();
        assert!(j.warnings.is_empty(), "{:?}", j.warnings);
        assert_eq!(j.latest_seq(), 2);
    }

    #[test]
    fn damaged_and_out_of_order_lines_are_dropped() {
        let d = dir("damaged");
        fs::create_dir_all(&d).unwrap();
        let good = |seq: u64| {
            serde_json::to_string(&DeployEvent {
                seq,
                at: 1,
                project: "api".into(),
                environment: "production".into(),
                version: "1".into(),
                status: DeployStatus::Succeeded,
                commit: None,
                message: String::new(),
                actor: None,
            })
            .unwrap()
        };
        let text = format!("{}\nnot json\n{}\n{}\n{{\"seq\":\"wrong type\"}}\n{}\n", good(1), good(5), good(3), good(6));
        fs::write(d.join("deploys.jsonl"), text).unwrap();
        let j = Journal::open(&d).unwrap();
        assert_eq!(j.len(), 3);
        assert_eq!(j.latest_seq(), 6);
        assert_eq!(j.warnings.len(), 1);
        let again = Journal::open(&d).unwrap();
        assert!(again.warnings.is_empty(), "the file was rewritten clean");
    }

    #[test]
    fn spool_is_ingested_in_order_and_bad_files_removed() {
        let d = dir("spool");
        let mut j = Journal::open(&d).unwrap();
        write_spool(&d, &SpoolEntry { at: 200, input: input("web", "2.0.0", DeployStatus::Succeeded) }).unwrap();
        write_spool(&d, &SpoolEntry { at: 100, input: input("web", "2.0.0", DeployStatus::Started) }).unwrap();
        fs::write(d.join("spool").join("0000000000000300-bad.json"), b"{\"at\":1}").unwrap();
        fs::write(d.join("spool").join("big.json"), vec![b' '; 20_000]).unwrap();
        assert_eq!(j.ingest_spool(), 2);
        let events = j.after(0, 10);
        assert_eq!(events[0].status, DeployStatus::Started, "older spool file first");
        assert_eq!(events[1].status, DeployStatus::Succeeded);
        assert_eq!(fs::read_dir(d.join("spool")).unwrap().count(), 0);
        assert_eq!(j.warnings.len(), 2);
    }

    #[test]
    fn project_states_follow_deploys_and_services() {
        let d = dir("projects");
        let mut j = Journal::open(&d).unwrap();
        let cfg = vec![ProjectConfig { name: "api".into(), environment: "production".into(), services: vec!["api".into()], logs: vec![] }];
        let up = vec![ServiceStatus {
            name: "api".into(),
            kind: pocket_proto::ServiceKind::Tcp,
            target: "x:1".into(),
            state: ServiceState::Up,
            detail: String::new(),
            latency_ms: None,
            checked_at: 0,
        }];
        assert_eq!(j.projects(&cfg, &up)[0].state, ProjectState::Unknown);
        j.record(input("api", "1.0.0", DeployStatus::Succeeded), 1).unwrap();
        assert_eq!(j.projects(&cfg, &up)[0].state, ProjectState::Live);
        assert_eq!(j.projects(&cfg, &[])[0].state, ProjectState::Degraded, "linked service unknown");
        j.record(input("api", "1.1.0", DeployStatus::Started), 2).unwrap();
        assert_eq!(j.projects(&cfg, &up)[0].state, ProjectState::Deploying);
        j.record(input("api", "1.1.0", DeployStatus::Failed), 3).unwrap();
        let p = &j.projects(&cfg, &up)[0];
        assert_eq!(p.state, ProjectState::Failed);
        assert_eq!(p.version.as_deref(), Some("1.0.0"), "the live version is the last good one");
        j.record(input("worker", "0.3.0", DeployStatus::Succeeded), 4).unwrap();
        assert_eq!(j.projects(&cfg, &up).len(), 2, "projects seen only in deploys appear too");
    }

    #[test]
    fn keeps_a_bounded_history() {
        let d = dir("bounded");
        let mut j = Journal::open_with_limit(&d, 10).unwrap();
        for i in 0..25 {
            j.record(input("api", "1.0.0", DeployStatus::Succeeded), i).unwrap();
        }
        assert_eq!(j.len(), 10);
        let lines = fs::read_to_string(d.join("deploys.jsonl")).unwrap().lines().count();
        assert!(lines <= 20, "the file was compacted ({lines} lines)");
        let reopened = Journal::open_with_limit(&d, 10).unwrap();
        assert_eq!(reopened.len(), 10);
        assert_eq!(reopened.latest_seq(), 25);
    }
}
