//! Health, services and logs of a Linux server without an agent, from standard commands run over
//! SSH exec. The commands are fixed strings; the only user-supplied parts (log paths and unit
//! names) are validated by [`crate::store`] and single-quoted here.

use pocket_proto::{Cpu, Disk, Health, LogLine, Memory, ServiceKind, ServiceState, ServiceStatus, Source};

/// The one command run for a health reading. Sections are separated by `@@ronin:<name>` lines.
/// It takes one second because CPU use is the difference of two `/proc/stat` readings.
pub const HEALTH_SCRIPT: &str = "LC_ALL=C; export LC_ALL; \
echo @@ronin:hostname; hostname 2>/dev/null || cat /etc/hostname; \
echo @@ronin:os; uname -sr; \
echo @@ronin:uptime; cat /proc/uptime; \
echo @@ronin:loadavg; cat /proc/loadavg; \
echo @@ronin:nproc; nproc 2>/dev/null || getconf _NPROCESSORS_ONLN; \
echo @@ronin:meminfo; cat /proc/meminfo; \
echo @@ronin:stat1; head -n 1 /proc/stat; sleep 1; \
echo @@ronin:stat2; head -n 1 /proc/stat; \
echo @@ronin:df; df -P -k 2>/dev/null; \
echo @@ronin:end";

/// Section the Ronin Pocket test server adds to its canned answer, so scripted data is labelled.
pub const FIXTURE_SECTION: &str = "fixture";

/// Filesystems that are not disks.
const PSEUDO_FS: &[&str] = &["tmpfs", "devtmpfs", "udev", "overlay", "squashfs", "none", "shm", "efivarfs", "proc", "sysfs"];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("cannot read the health output: {0}")]
pub struct ParseError(pub String);

fn sections(output: &str) -> Vec<(&str, Vec<&str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in output.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(name) = line.strip_prefix("@@ronin:") {
            out.push((name.trim(), Vec::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

fn section<'a>(all: &'a [(&str, Vec<&'a str>)], name: &str) -> Option<&'a [&'a str]> {
    all.iter().find(|(n, _)| *n == name).map(|(_, b)| b.as_slice())
}

pub fn parse_uptime(line: &str) -> Option<u64> {
    let first = line.split_whitespace().next()?;
    let secs: f64 = first.parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then_some(secs as u64)
}

pub fn parse_loadavg(line: &str) -> Option<[f32; 3]> {
    let mut it = line.split_whitespace().map(|v| v.parse::<f32>().ok().filter(|f| f.is_finite() && *f >= 0.0));
    Some([it.next()??, it.next()??, it.next()??])
}

/// Returns (total, available, swap total, swap free) in bytes.
pub fn parse_meminfo(lines: &[&str]) -> Option<(u64, u64, u64, u64)> {
    let mut total = None;
    let mut available = None;
    let mut free = None;
    let mut buffers = 0;
    let mut cached = 0;
    let mut swap_total = 0;
    let mut swap_free = 0;
    for line in lines {
        let mut parts = line.split_whitespace();
        let (Some(key), Some(value)) = (parts.next(), parts.next()) else { continue };
        let Ok(kib) = value.parse::<u64>() else { continue };
        let bytes = kib.saturating_mul(1024);
        match key {
            "MemTotal:" => total = Some(bytes),
            "MemAvailable:" => available = Some(bytes),
            "MemFree:" => free = Some(bytes),
            "Buffers:" => buffers = bytes,
            "Cached:" => cached = bytes,
            "SwapTotal:" => swap_total = bytes,
            "SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }
    let total = total?;
    // Kernels before 3.14 have no MemAvailable; free + buffers + cache is the old estimate.
    let available = available.or_else(|| free.map(|f| f.saturating_add(buffers).saturating_add(cached)))?.min(total);
    Some((total, available, swap_total, swap_free.min(swap_total)))
}

/// `cpu  user nice system idle iowait irq softirq steal ...` -> (busy, total) jiffies.
pub fn parse_stat(line: &str) -> Option<(u64, u64)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let values: Vec<u64> = parts.take(8).map(|v| v.parse().ok()).collect::<Option<Vec<_>>>()?;
    if values.len() < 4 {
        return None;
    }
    let total = values.iter().fold(0u64, |sum, v| sum.saturating_add(*v));
    let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
    Some((total.saturating_sub(idle), total))
}

pub fn cpu_usage(first: (u64, u64), second: (u64, u64)) -> Option<f32> {
    let busy = second.0.checked_sub(first.0)?;
    let total = second.1.checked_sub(first.1)?;
    if total == 0 {
        return None;
    }
    Some(((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32)
}

/// `df -P -k` output -> disks, pseudo filesystems and repeated mounts left out, `/` first.
pub fn parse_df(lines: &[&str]) -> Vec<Disk> {
    let mut disks: Vec<Disk> = Vec::new();
    for line in lines.iter().skip_while(|l| !l.starts_with("Filesystem")).skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 {
            continue;
        }
        let fs = parts[0];
        let (Ok(total), Ok(used)) = (parts[1].parse::<u64>(), parts[2].parse::<u64>()) else { continue };
        let mount: String = pocket_proto::validate::make_visible(&parts[5..].join(" ")).chars().take(256).collect();
        if PSEUDO_FS.contains(&fs) || total == 0 || !mount.starts_with('/') || disks.iter().any(|d| d.mount == mount) {
            continue;
        }
        disks.push(Disk {
            mount,
            filesystem: pocket_proto::validate::make_visible(fs).chars().take(120).collect(),
            total_bytes: total.saturating_mul(1024),
            used_bytes: used.min(total).saturating_mul(1024),
        });
        if disks.len() >= 16 {
            break;
        }
    }
    disks.sort_by_key(|d| (d.mount != "/", d.mount.clone()));
    disks
}

fn first_line<'a>(s: Option<&'a [&'a str]>) -> Option<&'a str> {
    s.and_then(|b| b.iter().find(|l| !l.trim().is_empty()).copied())
}

/// Parses the output of [`HEALTH_SCRIPT`]. Missing sections give empty values, not errors; a
/// response without any section at all is an error.
pub fn parse_health(output: &str, collected_at: i64) -> Result<Health, ParseError> {
    let all = sections(output);
    if all.is_empty() {
        return Err(ParseError("no @@ronin sections in the output (is this a Linux shell?)".into()));
    }
    let fixture = section(&all, FIXTURE_SECTION).is_some();
    let clip = |s: &str| pocket_proto::validate::make_visible(s.trim()).chars().take(120).collect::<String>();
    let hostname = first_line(section(&all, "hostname")).map(clip).unwrap_or_default();
    let os = first_line(section(&all, "os")).map(clip).unwrap_or_default();
    let uptime_s = first_line(section(&all, "uptime")).and_then(parse_uptime).unwrap_or(0);
    let load = first_line(section(&all, "loadavg")).and_then(parse_loadavg);
    let cores = first_line(section(&all, "nproc")).and_then(|l| l.trim().parse::<u32>().ok()).unwrap_or(0).min(4096);
    let (total, available, swap_total, swap_free) = section(&all, "meminfo").and_then(parse_meminfo).unwrap_or((0, 0, 0, 0));
    let s1 = first_line(section(&all, "stat1")).and_then(parse_stat);
    let s2 = first_line(section(&all, "stat2")).and_then(parse_stat);
    let usage_pct = match (s1, s2) {
        (Some(a), Some(b)) => cpu_usage(a, b),
        _ => None,
    };
    let disks = section(&all, "df").map(parse_df).unwrap_or_default();
    Ok(Health {
        hostname,
        os,
        uptime_s,
        cpu: Cpu { usage_pct, cores, load },
        memory: Memory {
            total_bytes: total,
            used_bytes: total - available,
            swap_total_bytes: swap_total,
            swap_used_bytes: swap_total - swap_free,
        },
        disks,
        collected_at,
        source: if fixture { Source::Fixture } else { Source::SshCommands },
    })
}

/// Quotes a string for a POSIX shell: `'...'` with each `'` written as `'\''`.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `tail -n <lines> -F -- '<path>'` for a validated absolute path.
pub fn tail_command(path: &str, lines: u32) -> Result<String, crate::store::StoreError> {
    crate::store::check_log_path(path)?;
    Ok(format!("tail -n {} -F -- {}", lines.clamp(1, 2000), shell_quote(path)))
}

/// `systemctl is-active -- '<unit>'...` for validated unit names.
pub fn systemctl_command(units: &[String]) -> Result<String, crate::store::StoreError> {
    let mut cmd = String::from("systemctl is-active --");
    for unit in units {
        crate::store::check_unit(unit)?;
        cmd.push(' ');
        cmd.push_str(&shell_quote(unit));
    }
    Ok(cmd)
}

/// One output line per unit, in order. Missing lines are unknown.
pub fn parse_systemctl(units: &[String], output: &str, checked_at: i64) -> Vec<ServiceStatus> {
    let mut lines = output.lines().map(str::trim);
    units
        .iter()
        .map(|unit| {
            let answer = lines.next().unwrap_or("");
            let state = match answer {
                "active" => ServiceState::Up,
                "inactive" | "failed" | "deactivating" => ServiceState::Down,
                _ => ServiceState::Unknown,
            };
            let detail = if answer.is_empty() {
                "no answer".to_string()
            } else {
                pocket_proto::validate::make_visible(answer).chars().take(40).collect()
            };
            ServiceStatus {
                name: unit.trim_end_matches(".service").to_string(),
                kind: ServiceKind::Systemd,
                target: unit.clone(),
                state,
                detail,
                latency_ms: None,
                checked_at,
            }
        })
        .collect()
}

pub use pocket_proto::logtext::classify;

/// Turns raw bytes from a log into display-safe lines (at most 2,000 characters each).
pub fn to_log_lines(text: &str) -> Vec<LogLine> {
    text.lines()
        .map(|l| {
            let visible: String = pocket_proto::validate::make_visible(l.trim_end_matches('\r')).chars().take(2000).collect();
            LogLine { level: classify(&visible), text: visible }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocket_proto::LogLevel;

    const REAL_LIKE: &str = "@@ronin:hostname\nweb-01\n@@ronin:os\nLinux 6.1.0-28-amd64\n@@ronin:uptime\n356012.55 1400000.10\n\
@@ronin:loadavg\n0.52 0.58 0.59 1/389 12345\n@@ronin:nproc\n4\n@@ronin:meminfo\nMemTotal:        8000000 kB\nMemFree:          500000 kB\n\
MemAvailable:    6000000 kB\nBuffers:          100000 kB\nCached:          2000000 kB\nSwapTotal:       1000000 kB\nSwapFree:         750000 kB\n\
@@ronin:stat1\ncpu  1000 0 500 8000 500 0 0 0 0 0\n@@ronin:stat2\ncpu  1100 0 550 8300 550 0 0 0 0 0\n\
@@ronin:df\nFilesystem     1024-blocks     Used Available Capacity Mounted on\nudev               4000000        0   4000000       0% /dev\n\
tmpfs                800000     1000    799000       1% /run\n/dev/sda1         41000000 30750000   8000000      80% /\n\
/dev/sdb1        100000000 10000000  90000000      10% /srv/My Data\n/dev/sda1         41000000 30750000   8000000      80% /\n@@ronin:end\n";

    #[test]
    fn parses_a_full_health_reading() {
        let h = parse_health(REAL_LIKE, 99).unwrap();
        assert_eq!(h.hostname, "web-01");
        assert_eq!(h.os, "Linux 6.1.0-28-amd64");
        assert_eq!(h.uptime_s, 356012);
        assert_eq!(h.cpu.cores, 4);
        assert_eq!(h.cpu.load, Some([0.52, 0.58, 0.59]));
        // 150 busy jiffies of 500 between the two readings (iowait counts as idle)
        assert!((h.cpu.usage_pct.unwrap() - 30.0).abs() < 0.01);
        assert_eq!(h.memory.total_bytes, 8_000_000 * 1024);
        assert_eq!(h.memory.used_bytes, 2_000_000 * 1024);
        assert_eq!(h.memory.swap_used_bytes, 250_000 * 1024);
        assert_eq!(h.disks.len(), 2, "{:?}", h.disks);
        assert_eq!(h.disks[0].mount, "/");
        assert_eq!(h.disks[1].mount, "/srv/My Data");
        assert_eq!(h.source, Source::SshCommands);
    }

    #[test]
    fn fixture_output_is_labelled() {
        let out = format!("@@ronin:{FIXTURE_SECTION}\nRonin Pocket test server\n{REAL_LIKE}");
        assert_eq!(parse_health(&out, 0).unwrap().source, Source::Fixture);
    }

    #[test]
    fn partial_output_degrades_instead_of_failing() {
        let h = parse_health("@@ronin:hostname\nbox\n@@ronin:meminfo\ngarbage\n", 0).unwrap();
        assert_eq!(h.hostname, "box");
        assert_eq!(h.memory.total_bytes, 0);
        assert_eq!(h.cpu.usage_pct, None);
        assert!(h.disks.is_empty());
    }

    #[test]
    fn non_linux_output_is_an_error() {
        assert!(parse_health("'cat' is not recognized as an internal or external command", 0).is_err());
        assert!(parse_health("", 0).is_err());
    }

    #[test]
    fn hostile_text_is_made_visible_and_clipped() {
        let out = format!("@@ronin:hostname\nevil\u{1b}]0;pwned\u{7}{}\n", "x".repeat(500));
        let h = parse_health(&out, 0).unwrap();
        assert!(h.hostname.starts_with("evil\\u{001B}]0;pwned"));
        assert_eq!(h.hostname.chars().count(), 120);
    }

    #[test]
    fn small_parsers_reject_garbage() {
        assert_eq!(parse_uptime("abc"), None);
        assert_eq!(parse_uptime("-5 1"), None);
        assert_eq!(parse_loadavg("0.1 0.2"), None);
        assert_eq!(parse_loadavg("0.1 NaN 0.3"), None);
        assert_eq!(parse_stat("intr 1 2 3"), None);
        assert_eq!(parse_stat("cpu 1 2"), None);
        assert_eq!(cpu_usage((10, 100), (5, 90)), None, "counters went backwards");
        assert_eq!(cpu_usage((10, 100), (10, 100)), None);
        assert_eq!(parse_meminfo(&["MemFree: 10 kB"]), None);
    }

    /// A hostile server can print numbers near u64::MAX; the parsers saturate instead of
    /// overflowing (a panic in debug builds, a wrapped value in release builds).
    #[test]
    fn huge_numbers_saturate_instead_of_overflowing() {
        let max = u64::MAX;
        assert_eq!(parse_stat(&format!("cpu {max} {max} {max} {max} {max}")), Some((0, max)));
        assert_eq!(parse_stat(&format!("cpu 1 0 0 {max} {max}")), Some((0, max)));
        let lines = [format!("MemTotal: {max} kB"), format!("MemFree: {max} kB"), format!("Buffers: {max} kB")];
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(parse_meminfo(&lines), Some((max, max, 0, 0)));
        let df = ["Filesystem 1024-blocks Used Available Capacity Mounted on".to_string(), format!("/dev/sda1 {max} {max} 0 100% /")];
        let df: Vec<&str> = df.iter().map(String::as_str).collect();
        let disks = parse_df(&df);
        assert_eq!((disks[0].total_bytes, disks[0].used_bytes), (max, max));
    }

    #[test]
    fn hostile_mount_names_are_made_visible() {
        let df = ["Filesystem 1024-blocks Used Available Capacity Mounted on", "/dev/sd\u{1b}[2J 100 50 50 50% /data\u{202E}gol"];
        let disks = parse_df(&df);
        assert_eq!(disks[0].mount, "/data\\u{202E}gol");
        assert_eq!(disks[0].filesystem, "/dev/sd\\u{001B}[2J");
    }

    #[test]
    fn meminfo_without_memavailable_uses_the_old_estimate() {
        let lines = ["MemTotal: 1000 kB", "MemFree: 100 kB", "Buffers: 50 kB", "Cached: 250 kB"];
        let (total, avail, _, _) = parse_meminfo(&lines).unwrap();
        assert_eq!(total, 1000 * 1024);
        assert_eq!(avail, 400 * 1024);
    }

    #[test]
    fn quoting_survives_hostile_paths() {
        assert_eq!(shell_quote("/var/log/it's.log"), "'/var/log/it'\\''s.log'");
        assert_eq!(tail_command("/var/log/a b;rm -rf ~", 100).unwrap(), "tail -n 100 -F -- '/var/log/a b;rm -rf ~'");
        assert!(tail_command("/var/log/x\n; id", 10).is_err());
        assert!(tail_command("relative", 10).is_err());
        assert_eq!(tail_command("/x", 999_999).unwrap(), "tail -n 2000 -F -- '/x'");
    }

    #[test]
    fn systemctl_command_and_answers() {
        let units = vec!["nginx.service".to_string(), "worker.service".to_string(), "db.service".to_string()];
        assert_eq!(systemctl_command(&units).unwrap(), "systemctl is-active -- 'nginx.service' 'worker.service' 'db.service'");
        assert!(systemctl_command(&["$(id)".to_string()]).is_err());
        let s = parse_systemctl(&units, "active\nfailed\n", 5);
        assert_eq!(s[0].state, ServiceState::Up);
        assert_eq!(s[0].name, "nginx");
        assert_eq!(s[1].state, ServiceState::Down);
        assert_eq!(s[2].state, ServiceState::Unknown);
        assert_eq!(s[2].detail, "no answer");
    }

    #[test]
    fn classifies_common_log_levels() {
        assert_eq!(classify("2026-12-25T10:00:00Z ERROR db timeout"), Some(LogLevel::Error));
        let lines = to_log_lines("a\tb\r\n\u{1b}[31mred\n");
        assert_eq!(lines[0].text, "a    b");
        assert_eq!(lines[1].text, "\\u{001B}[31mred");
    }
}
