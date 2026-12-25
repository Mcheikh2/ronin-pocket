//! Test folders inside the repository, removed when dropped, also while a failing test unwinds.
//!
//! The workspace's tests write their files under `.scratch/test-tmp/` in the repository (git-ignored),
//! never in the system's temporary folder, which belongs to the user. Wave 2's tests left 301 folders
//! there. Only compiled for tests (`cfg(test)` here, the `test-support` feature for the other crates'
//! dev-dependencies). Set `RONIN_POCKET_KEEP_TEST_DIRS=1` to keep the folders for debugging.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The repository root (this crate lives in `crates/pocket-proto`).
pub fn repository_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().and_then(Path::parent).expect("pocket-proto lives two levels below the repository root").to_path_buf()
}

/// `.scratch/test-tmp` in the repository: the parent of every [`TestDir`].
pub fn root() -> PathBuf {
    repository_root().join(".scratch").join("test-tmp")
}

/// A fresh, empty folder `.scratch/test-tmp/<label>-<process id>-<n>`, removed when dropped.
#[derive(Debug)]
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(label: &str) -> TestDir {
        let path = root().join(format!("{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        // A leftover of an earlier, killed process that had the same id.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("cannot create the test folder {}: {e}", path.display()));
        TestDir { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A path for one file inside a folder of its own; the folder goes away with the returned value.
    pub fn file(label: &str, file_name: &str) -> TestFile {
        let dir = TestDir::new(label);
        let path = dir.path.join(file_name);
        TestFile { _dir: dir, path }
    }
}

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        if std::env::var_os("RONIN_POCKET_KEEP_TEST_DIRS").is_some_and(|v| v == "1") {
            eprintln!("kept the test folder {}", self.path.display());
            return;
        }
        // Windows refuses to delete a file that another handle still holds (a child process that is
        // exiting, a virus scanner), so try for about a second. Never panic here: a panic while a
        // failing test unwinds would abort the whole test binary.
        for attempt in 1..=20 {
            match std::fs::remove_dir_all(&self.path) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) if attempt == 20 => eprintln!("could not remove the test folder {}: {e}", self.path.display()),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

/// A file path inside its own [`TestDir`].
#[derive(Debug)]
pub struct TestFile {
    _dir: TestDir,
    path: PathBuf,
}

impl std::ops::Deref for TestFile {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestFile {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_folder_is_in_the_repository_and_removed_even_when_the_test_panics() {
        let mut seen = None;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let dir = TestDir::new("probe");
            std::fs::create_dir_all(dir.join("nested")).unwrap();
            std::fs::write(dir.join("nested").join("file.txt"), b"probe").unwrap();
            seen = Some(dir.to_path_buf());
            panic!("a failing test (deliberate)");
        }));
        assert!(outcome.is_err());
        let dir = seen.unwrap();
        assert!(dir.starts_with(root()), "{}", dir.display());
        assert!(!dir.exists(), "{} was left behind", dir.display());
    }

    #[test]
    fn folders_are_unique_and_files_get_their_own() {
        let a = TestDir::new("same");
        let b = TestDir::new("same");
        assert_ne!(a.path(), b.path());
        let f = TestDir::file("one-file", "vault.bin");
        std::fs::write(&f, b"x").unwrap();
        let parent = f.parent().unwrap().to_path_buf();
        assert!(parent.starts_with(root()));
        drop(f);
        assert!(!parent.exists());
    }

    /// Every test in the workspace uses [`TestDir`]: no Rust source calls the system temp folder and no
    /// script asks Node for it. Failed before wave 3 on six Rust files.
    #[test]
    fn no_test_or_script_uses_the_system_temp_folder() {
        let rust_needle = concat!("temp", "_dir(");
        let node_needle = concat!("tmp", "dir(");
        let root = repository_root();
        let mut offenders = Vec::new();
        let mut stack: Vec<PathBuf> = ["crates", "src-tauri/src", "src", "tests", "scripts"].iter().map(|d| root.join(d)).collect();
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if !name.starts_with('.') && name != "node_modules" && name != "target" {
                        stack.push(path);
                    }
                    continue;
                }
                let needle = match path.extension().and_then(|e| e.to_str()) {
                    Some("rs") => rust_needle,
                    Some("mjs" | "js" | "ts") => node_needle,
                    _ => continue,
                };
                if std::fs::read_to_string(&path).is_ok_and(|text| text.contains(needle)) {
                    offenders.push(path.strip_prefix(&root).unwrap_or(&path).display().to_string());
                }
            }
        }
        offenders.sort();
        assert!(offenders.is_empty(), "these files use the system temp folder; use pocket_proto::testdir instead: {offenders:?}");
    }
}
