//! Asks the Hermit executable for its version, without ever waiting on it for long.
//!
//! The child writes to a private temporary file instead of a pipe, so no thread ever blocks reading from it: when the
//! deadline passes the child is killed, and anything it left holding the file open cannot hold up the run.
use crate::exec::spawn_with_retry;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A real `hermit --version` answers at once; anything slower is not worth holding a run for.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(10);
const MAX_VERSION_BYTES: u64 = 512;
const OWNER_ONLY: u32 = 0o600;
/// Enough for a wrapper script to find its tools; the probe does not inherit the caller's environment.
const PROBE_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

static PROBES: AtomicU64 = AtomicU64::new(0);

/// A new file in the temporary directory that only this user can read; removed when dropped.
struct Output {
    path: PathBuf,
}

impl Output {
    fn create() -> std::io::Result<(Output, std::fs::File)> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = PROBES.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "hairspring-version-{}-{n}-{nanos}",
            std::process::id()
        ));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(OWNER_ONLY)
            .open(&path)?;
        Ok((Output { path }, file))
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What came of asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// The first line it printed.
    Version(String),
    /// It ran, and failed, printed nothing, or did not finish in time: this program is not worth asking again.
    NoAnswer,
    /// Nothing is known about it, for a reason of ours that can pass: no process could be made, or no file for its answer.
    NotKnown,
}

/// The first line `hermit --version` prints, or `None` when there is none, whatever the reason.
pub fn probe(bin: &Path) -> Option<String> {
    match ask(bin) {
        Asked::Version(line) => Some(line),
        Asked::NoAnswer | Asked::NotKnown => None,
    }
}

/// Runs `hermit --version`. A program that is busy for a moment is tried again, as for a run.
pub fn ask(bin: &Path) -> Asked {
    let Ok((output, file)) = Output::create() else {
        return Asked::NotKnown;
    };
    let mut command = Command::new(bin);
    command
        .arg("--version")
        .env_clear()
        .env("PATH", PROBE_PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::null());
    let Ok(mut child) = spawn_with_retry(&mut command) else {
        return Asked::NotKnown;
    };
    // From here on, so that a slow start does not count as the program's silence.
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let succeeded = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => break false,
        }
    };
    if !succeeded {
        let _ = child.kill();
        let _ = child.wait();
        return Asked::NoAnswer;
    }
    match read_answer(&output.path) {
        Ok(bytes) => first_line(&bytes).map_or(Asked::NoAnswer, Asked::Version),
        Err(_) => Asked::NotKnown,
    }
}

fn read_answer(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_VERSION_BYTES)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn first_line(bytes: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(bytes).ok()?.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}
