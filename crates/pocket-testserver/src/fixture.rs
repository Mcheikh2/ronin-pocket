//! Canned answers of the test server. Everything here is invented, labelled as such, and only ever
//! served by the test server on 127.0.0.1.

use std::time::{SystemTime, UNIX_EPOCH};

pub const HOSTNAME: &str = "fixture-web-01";

/// Log files the scripted `tail -F` knows.
pub const LOG_FILES: &[&str] = &["/var/log/demo/api.log", "/var/log/demo/worker.log"];

/// Answers of the scripted `systemctl is-active`. Units not listed answer "inactive".
pub const UNITS: &[(&str, &str)] = &[
    ("nginx.service", "active"),
    ("api.service", "active"),
    ("worker.service", "failed"),
    ("postgresql.service", "active"),
];

/// A slow, repeating wave so successive health readings differ like a real machine's.
fn wave(n: u64, period: u64, low: f64, high: f64) -> f64 {
    let phase = (n % period) as f64 / period as f64 * std::f64::consts::TAU;
    low + (high - low) * (0.5 + 0.5 * phase.sin())
}

/// Output of the agentless health script for reading number `n`.
pub fn health(n: u64) -> String {
    let cpu = wave(n, 12, 14.0, 46.0) + wave(n * 7, 5, 0.0, 6.0);
    // Two /proc/stat readings 1000 jiffies apart with `cpu` percent busy.
    let base = 9_000_000 + n * 1000;
    let busy = (cpu * 10.0).round() as u64;
    let (u1, s1, i1) = (base / 3, base / 9, base);
    let (u2, s2, i2) = (u1 + busy * 3 / 4, s1 + busy / 4, i1 + (1000 - busy));
    let available_kib = (wave(n, 9, 3_100_000.0, 3_900_000.0)) as u64;
    let load1 = wave(n, 12, 0.4, 1.9);
    let uptime = 1_642_000 + n * 30;
    format!(
        "@@ronin:fixture\nRonin Pocket test server: scripted data, not a real machine\n\
@@ronin:hostname\n{HOSTNAME}\n@@ronin:os\nLinux 6.1.0-fixture (scripted)\n\
@@ronin:uptime\n{uptime}.42 6400000.10\n@@ronin:loadavg\n{load1:.2} {:.2} {:.2} 2/311 4242\n\
@@ronin:nproc\n4\n@@ronin:meminfo\nMemTotal:        8131012 kB\nMemFree:          912344 kB\n\
MemAvailable:    {available_kib} kB\nBuffers:          120000 kB\nCached:          2200000 kB\n\
SwapTotal:       2097148 kB\nSwapFree:        1835000 kB\n\
@@ronin:stat1\ncpu  {u1} 0 {s1} {i1} 300 0 0 0 0 0\n@@ronin:stat2\ncpu  {u2} 0 {s2} {i2} 300 0 0 0 0 0\n\
@@ronin:df\nFilesystem     1024-blocks     Used Available Capacity Mounted on\n\
/dev/vda1         40581564 35310000   5271564      88% /\n\
/dev/vdb1        103081248 41232000  61849248      40% /srv/data\n\
tmpfs              813100     1200    811900       1% /run\n@@ronin:end\n",
        load1 * 0.8,
        load1 * 0.6,
    )
}

fn iso(ms: u64) -> String {
    // Civil-from-days (Howard Hinnant), enough for log timestamps without a date crate.
    let secs = ms / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms % 1000)
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

const API_ROUTES: &[&str] = &["/v1/orders", "/v1/orders/8812", "/v1/customers", "/health", "/v1/invoices"];

/// Log line number `n` of `path`, stamped `at_ms`.
pub fn log_line(path: &str, n: u64, at_ms: u64) -> String {
    let t = iso(at_ms);
    let id = format!("{:04x}", (n * 2_654_435_761) % 65_536);
    if path.ends_with("worker.log") {
        match n % 11 {
            3 => format!("{t} WARN  worker retrying job email.send attempt=2 job={id}"),
            7 => format!("{t} ERROR worker job invoice.render failed: template missing field 'due_date' job={id}"),
            _ => format!("{t} INFO  worker done job=report.daily in {}ms job={id}", 40 + n % 90),
        }
    } else {
        let route = API_ROUTES[(n % API_ROUTES.len() as u64) as usize];
        match n % 13 {
            5 => format!("{t} WARN  api   slow query orders_by_customer {}ms req={id}", 600 + n % 400),
            9 => format!("{t} ERROR api   upstream payments timed out after 5000ms req={id}"),
            _ => format!("{t} INFO  api   GET {route} 200 {}ms req={id}", 6 + n % 40),
        }
    }
}

/// The last `count` lines before now, oldest first, 1.7 s apart.
pub fn log_backlog(path: &str, count: u64) -> Vec<String> {
    let now = now_ms();
    (0..count).map(|i| log_line(path, 1000 + i, now - (count - i) * 1700)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates_are_right() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_766_666_400_123), "2025-12-25T12:40:00.123Z");
    }

    #[test]
    fn health_parses_and_is_labelled() {
        for n in 0..30 {
            let h = pocket_core::agentless::parse_health(&health(n), 0).unwrap();
            assert_eq!(h.source, pocket_core::proto::Source::Fixture);
            let cpu = h.cpu.usage_pct.unwrap();
            assert!((10.0..60.0).contains(&cpu), "{cpu}");
            assert_eq!(h.disks[0].mount, "/");
        }
    }
}
