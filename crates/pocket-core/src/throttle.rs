//! Delay after repeated wrong PINs. This slows guessing through the app's own unlock screen only:
//! someone who copies the vault file can try PINs offline at the speed of Argon2id (see
//! SECURITY.md). The state is a small unencrypted JSON file next to the vault; a damaged or
//! missing file counts as zero failures (deleting it needs the same access as copying the vault).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Wrong PINs allowed before the first delay.
pub const FREE_ATTEMPTS: u32 = 5;
const FIRST_DELAY_MS: i64 = 30_000;
const MAX_DELAY_MS: i64 = 15 * 60_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Throttle {
    pub failures: u32,
    pub last_failure_ms: i64,
}

impl Throttle {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        crate::vault::write_atomic(path, &bytes)
    }

    /// Delay that applies after `failures` wrong PINs.
    pub fn delay_ms(failures: u32) -> i64 {
        if failures < FREE_ATTEMPTS {
            return 0;
        }
        let doublings = (failures - FREE_ATTEMPTS).min(10);
        (FIRST_DELAY_MS << doublings).min(MAX_DELAY_MS)
    }

    /// Milliseconds to wait before the next attempt is allowed (0 = now). A clock that moved
    /// backwards does not shorten the wait below the full delay.
    pub fn wait_ms(&self, now: i64) -> i64 {
        let delay = Self::delay_ms(self.failures);
        if delay == 0 {
            return 0;
        }
        let elapsed = now - self.last_failure_ms;
        if elapsed < 0 {
            return delay;
        }
        (delay - elapsed).max(0)
    }

    pub fn record_failure(&mut self, now: i64) {
        self.failures = self.failures.saturating_add(1);
        self.last_failure_ms = now;
    }

    pub fn reset(&mut self) {
        *self = Throttle::default();
    }

    /// Wrong PINs left before a delay starts.
    pub fn attempts_left(&self) -> u32 {
        FREE_ATTEMPTS.saturating_sub(self.failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_free_attempts_then_doubling_delays_capped() {
        assert_eq!(Throttle::delay_ms(0), 0);
        assert_eq!(Throttle::delay_ms(4), 0);
        assert_eq!(Throttle::delay_ms(5), 30_000);
        assert_eq!(Throttle::delay_ms(6), 60_000);
        assert_eq!(Throttle::delay_ms(9), 480_000);
        assert_eq!(Throttle::delay_ms(10), 900_000);
        assert_eq!(Throttle::delay_ms(500), 900_000);
    }

    #[test]
    fn wait_counts_down_and_resists_clock_rewind() {
        let mut t = Throttle::default();
        for i in 0..5 {
            t.record_failure(1_000 + i);
        }
        assert_eq!(t.attempts_left(), 0);
        assert_eq!(t.wait_ms(1_004), 30_000);
        assert_eq!(t.wait_ms(11_004), 20_000);
        assert_eq!(t.wait_ms(31_004), 0);
        assert_eq!(t.wait_ms(0), 30_000, "clock moved backwards");
        t.reset();
        assert_eq!(t.wait_ms(0), 0);
    }

    #[test]
    fn damaged_state_file_counts_as_fresh() {
        let dir = std::env::temp_dir().join(format!("ronin-pocket-throttle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("unlock-state.json");
        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(Throttle::load(&p), Throttle::default());
        let t = Throttle { failures: 7, last_failure_ms: 42 };
        t.save(&p).unwrap();
        assert_eq!(Throttle::load(&p), t);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
