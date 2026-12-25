//! Health readings from the operating system (sysinfo) and the short history behind the live charts.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use pocket_proto::{Cpu, Disk, Health, Memory, Sample, Source, now_ms};
use sysinfo::{Disks, ProcessesToUpdate, System};

pub struct Collector {
    sys: System,
    disks: Vec<Disk>,
    disks_read_at: Option<Instant>,
    cpu_refreshes: u32,
    processes_read_at: Option<Instant>,
}

fn clip(s: &str, n: usize) -> String {
    pocket_proto::validate::make_visible(s).chars().take(n).collect()
}

impl Collector {
    pub fn new() -> Result<Self, String> {
        let sys = System::new().map_err(|e| format!("cannot read system information: {e:?}"))?;
        Ok(Collector { sys, disks: Vec::new(), disks_read_at: None, cpu_refreshes: 0, processes_read_at: None })
    }

    fn refresh_disks(&mut self) {
        if self.disks_read_at.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.disks_read_at = Some(Instant::now());
        let Ok(list) = Disks::new_with_refreshed_list() else { return };
        let mut out: Vec<Disk> = Vec::new();
        for d in &list {
            let mount = d.mount_point().to_string_lossy().replace('\\', "/");
            let total = d.total_space();
            if total == 0 || out.iter().any(|o| o.mount == mount) {
                continue;
            }
            out.push(Disk {
                mount: clip(&mount, 120),
                filesystem: clip(&d.file_system().to_string_lossy(), 24),
                total_bytes: total,
                used_bytes: total.saturating_sub(d.available_space()),
            });
            if out.len() >= 16 {
                break;
            }
        }
        out.sort_by_key(|d| (d.mount != "/", d.mount.clone()));
        self.disks = out;
    }

    /// Takes a reading. CPU use needs two readings, so the first one reports none.
    pub fn read(&mut self) -> Health {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.cpu_refreshes = self.cpu_refreshes.saturating_add(1);
        self.refresh_disks();
        let usage = (self.cpu_refreshes > 1).then(|| self.sys.global_cpu_usage().clamp(0.0, 100.0));
        let load = System::load_average()
            .ok()
            .filter(|l| !cfg!(windows) && l.one.is_finite())
            .map(|l| [l.one as f32, l.five as f32, l.fifteen as f32]);
        Health {
            hostname: clip(&System::host_name().unwrap_or_default(), 120),
            os: clip(&System::long_os_version().unwrap_or_default(), 120),
            uptime_s: System::uptime().unwrap_or(0),
            cpu: Cpu { usage_pct: usage, cores: self.sys.cpus().len() as u32, load },
            memory: Memory {
                total_bytes: self.sys.total_memory(),
                used_bytes: self.sys.used_memory().min(self.sys.total_memory()),
                swap_total_bytes: self.sys.total_swap(),
                swap_used_bytes: self.sys.used_swap().min(self.sys.total_swap()),
            },
            disks: self.disks.clone(),
            collected_at: now_ms(),
            source: Source::Agent,
        }
    }

    /// Whether a process with exactly this name runs (`.exe` may be left out on Windows).
    pub fn process_running(&mut self, name: &str) -> bool {
        if self.processes_read_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.sys.refresh_processes(ProcessesToUpdate::All, true);
            self.processes_read_at = Some(Instant::now());
        }
        let found = self.sys.processes_by_exact_name(name.as_ref()).next().is_some();
        found || (cfg!(windows) && self.sys.processes_by_exact_name(format!("{name}.exe").as_ref()).next().is_some())
    }
}

/// The last `capacity` samples, oldest first.
pub struct History {
    capacity: usize,
    samples: VecDeque<Sample>,
}

impl History {
    pub fn new(capacity: usize) -> Self {
        History { capacity, samples: VecDeque::with_capacity(capacity) }
    }

    pub fn push_health(&mut self, h: &Health) {
        let Some(cpu) = h.cpu.usage_pct else { return };
        let mem = if h.memory.total_bytes == 0 { 0.0 } else { h.memory.used_bytes as f64 / h.memory.total_bytes as f64 * 100.0 };
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { at: h.collected_at, cpu_pct: cpu, mem_pct: mem as f32 });
    }

    pub fn to_vec(&self) -> Vec<Sample> {
        self.samples.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_machine() {
        let mut c = Collector::new().unwrap();
        let first = c.read();
        assert!(first.cpu.usage_pct.is_none(), "one reading cannot give CPU use");
        std::thread::sleep(Duration::from_millis(300));
        let h = c.read();
        assert!(h.cpu.usage_pct.is_some());
        assert!(h.cpu.cores >= 1);
        assert!(h.memory.total_bytes > 0);
        assert!(h.memory.used_bytes <= h.memory.total_bytes);
        assert!(!h.disks.is_empty());
        assert_eq!(h.source, Source::Agent);
    }

    #[test]
    fn history_is_bounded_and_skips_readings_without_cpu() {
        let mut hist = History::new(3);
        let mut h = Collector::new().unwrap().read();
        hist.push_health(&h);
        assert!(hist.to_vec().is_empty());
        for i in 0..5 {
            h.cpu.usage_pct = Some(i as f32);
            hist.push_health(&h);
        }
        let v = hist.to_vec();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].cpu_pct, 2.0);
    }

    #[test]
    fn finds_its_own_process() {
        let mut c = Collector::new().unwrap();
        let me = std::env::current_exe().unwrap();
        let name = me.file_stem().unwrap().to_string_lossy().to_string();
        assert!(c.process_running(&name), "{name}");
        assert!(!c.process_running("no-such-process-ronin-pocket"));
    }
}
