//! Crash-safe file replacement, used for the vault, the deploy journal and spool files.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically: a temporary file in the same folder is written, flushed
/// to disk and renamed over `path`. A crash at any point leaves either the old or the new file,
/// never a mix. The temporary file is removed if anything fails.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let unique = format!("{}-{}-{nanos}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{file_name}.{unique}.tmp"));
    let result = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_and_leaves_nothing_behind() {
        let dir = crate::testdir::TestDir::new("fsutil");
        let p = dir.join("f.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    const CRASH_TEST_FILE: &str = "POCKET_CRASH_TEST_FILE";
    const CRASH_TEST_SIZE: usize = 2 << 20;

    /// Not a test of its own: the crash test below starts this in a child process, which replaces
    /// the file over and over with 2 MiB of `a`, then of `b`, until it is killed.
    #[test]
    #[ignore = "helper process of a_writer_killed_at_any_moment_leaves_the_old_or_the_new_file"]
    fn crash_test_writer() {
        let Some(path) = std::env::var_os(CRASH_TEST_FILE).map(std::path::PathBuf::from) else { return };
        let started = path.with_extension("started");
        let mut announced = false;
        for i in 0u64.. {
            let byte = if i % 2 == 0 { b'a' } else { b'b' };
            if write_atomic(&path, &vec![byte; CRASH_TEST_SIZE]).is_ok() && !announced {
                fs::write(&started, b"").unwrap();
                announced = true;
            }
        }
    }

    /// Fault injection: the writing process is killed (TerminateProcess on Windows, SIGKILL on Unix)
    /// at a different moment of the write each round. The file must then hold one whole version. This
    /// covers a crash of the app, not a power cut: that would need a machine whose power can be cut.
    #[test]
    fn a_writer_killed_at_any_moment_leaves_the_old_or_the_new_file() {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};
        let dir = crate::testdir::TestDir::new("fsutil-crash");
        let path = dir.join("vault.bin");
        let started = path.with_extension("started");
        write_atomic(&path, &vec![b'0'; CRASH_TEST_SIZE]).unwrap();
        let rounds = 16u64;
        let mut inside_a_write = 0;
        for round in 0..rounds {
            let _ = fs::remove_file(&started);
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["fsutil::tests::crash_test_writer", "--exact", "--ignored", "--test-threads=1"])
                .env(CRASH_TEST_FILE, &path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !started.exists() {
                if let Some(status) = child.try_wait().unwrap() {
                    panic!("round {round}: the writer stopped by itself ({status})");
                }
                assert!(Instant::now() < deadline, "round {round}: the writer did not start");
                std::thread::sleep(Duration::from_millis(2));
            }
            // A different moment of the write cycle each round.
            std::thread::sleep(Duration::from_millis(round * 7 % 31));
            assert!(child.try_wait().unwrap().is_none(), "round {round}: the writer stopped by itself");
            child.kill().unwrap();
            child.wait().unwrap();
            let bytes = fs::read(&path).unwrap();
            assert!(
                bytes.len() == CRASH_TEST_SIZE && bytes.iter().all(|&b| b == bytes[0]),
                "round {round}: the file was cut or mixed ({} bytes)",
                bytes.len()
            );
            // A temporary file left behind means the kill landed between its creation and the rename.
            for entry in fs::read_dir(&dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_name().to_string_lossy().ends_with(".tmp") {
                    inside_a_write += 1;
                    fs::remove_file(entry.path()).unwrap();
                }
            }
        }
        eprintln!("{inside_a_write} of {rounds} kills landed while the temporary file was being written");
    }
}
