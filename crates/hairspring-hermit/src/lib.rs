//! Hermit backend: explores a real program (`kind = "process"`) by running it under
//! [Hermit](https://github.com/rrnewton/hermit) with different scheduler seeds.
//!
//! Hermit makes a multithreaded Linux program a deterministic function of its inputs, so a failing
//! seed reproduces the failure exactly. The result is a seed to replay rather than a state tree:
//! there are no snapshots, so "time travel" means re-running the same seed.
//!
//! Verdicts: the guest violates a property if it exits non-zero or prints a line starting with
//! `HAIRSPRING_VIOLATION:`. A trial that hits its time limit is inconclusive (counted separately, never a pass) unless the
//! target sets `hang_is_violation`. When Hermit itself reports a line beginning `Deadlock detected: ` on stderr and the guest exits non-zero, the
//! trial is a deadlock finding of its own (not an exit-code violation and not a timeout), whatever `hang_is_violation`
//! says; a run where every trial timed out is an error. Trials run in batches of `parallelism`
//! seeds, so a cancel takes effect at the next batch boundary. Lines starting with `HAIRSPRING_EVENT ` (the guest event
//! protocol) are captured separately from the capped output and folded into the trial's `events`. Linux x86-64 only; experimental.
mod backend;
mod capture;
mod confirm;
mod env;
mod environment_probe;
mod events;
mod exec;
mod hermit_version;
pub mod host;
pub mod host_identity;
pub mod interrupt;
mod line_scan;
mod pass_env_warning;
mod program;
mod property_verdict;
mod replay_environment;
#[cfg(test)]
mod replay_environment_table_tests;
mod safe_open;
mod schedule_set;
#[cfg(all(test, target_os = "macos"))]
mod spawn_tests;
#[cfg(test)]
mod stream_fuzz_tests;
mod summary;
mod summary_dir;
mod tally;
#[cfg(test)]
mod tally_log_tests;
mod trace;
mod trial_log;
mod trial_tmp;
mod verdict_facts;
#[cfg(test)]
mod verdict_table_tests;
#[cfg(test)]
mod verdict_tests;

pub use backend::HermitBackend;
pub use env::guest_env;
pub use events::{EventsFault, GUEST_EVENTS_FILE};
pub use exec::Trial;
pub use hairspring_engine::head_tail::Omitted;
pub use hermit_version::probe as probe_hermit_version;
pub use tally::TrialObserver;

use hairspring_engine::sweep::{MAX_DIGEST_BYTES_IN_MEMORY, MAX_KEPT_BYTES_IN_MEMORY};
use hairspring_props::limits::DEFAULT_MAX_EVENT_BYTES_PER_TRIAL;
use std::path::PathBuf;
use std::time::Duration;

/// Environment variable naming the hermit executable.
pub const HERMIT_ENV: &str = "HAIRSPRING_HERMIT";

#[derive(Debug, Clone)]
pub struct HermitSettings {
    /// The hermit executable.
    pub bin: PathBuf,
    /// Virtual clock epoch passed to every run; fixed so time is not an input.
    pub epoch: String,
    /// Longest a single trial may run before it is killed and counted as timed out.
    pub trial_timeout: Duration,
    /// Extra environment for the hermit process itself (not the guest's configured env).
    pub extra_env: Vec<(String, String)>,
    /// How many times a violating seed is re-run to confirm it reproduces.
    pub repro_runs: u32,
    /// Ordinary output kept per stream: the first half and the last half of this many bytes. The middle is drained,
    /// counted and hashed but not stored, and a marker with its size stands in for it. Event lines are separate.
    pub max_capture_bytes: usize,
    /// Where Hermit writes each trial's `--summary-json`. It must be outside `/tmp` (Hermit gives the guest its own).
    /// `None` turns schedule fingerprints off; defaults to `/dev/shm` when that exists.
    pub summary_dir: Option<PathBuf>,
    /// Offer the guest an events file (`HAIRSPRING_EVENTS_FILE`) in addition to stdout and stderr. Needs `summary_dir`,
    /// and uses Hermit's `--tmp` for the guest's `/tmp`. Off by default: it changes what the guest's `/tmp` is.
    pub events_file: bool,
    /// Where the events file's per-trial directories go. `None` uses `summary_dir`; set this to a disk-backed
    /// directory when guests may write more than `/dev/shm` can hold.
    pub events_dir: Option<PathBuf>,
    /// Where each trial's private directory goes: Hermit's own temporary files for the trial (see `trial_tmp`), which the
    /// engine removes itself, so that a trial killed at its timeout leaves nothing in the host temporary directory.
    /// Defaults to `/tmp`, where Hermit made them (it is started with a cleared environment, so it never used the
    /// engine's own `TMPDIR`). Not `summary_dir`: `/dev/shm` is
    /// small in some containers and mounted `noexec`, and what Hermit puts here must look to the guest as it always did.
    pub trial_dir: PathBuf,
    /// Most event-line bytes accepted from one trial, shared by stdout, stderr and the events file. Defaults to
    /// 4 MiB (about 4,900 ids at roughly 850 bytes each). The buffer grows as events arrive, so only trials that emit
    /// events spend memory.
    pub max_event_bytes: usize,
    /// Most bytes of kept trial detail and output a sweep holds while it runs; the trials after that keep their records
    /// but not these parts.
    pub sweep_kept_bytes: u64,
    /// Most bytes of trial digests a sweep holds while it runs. A sweep that reaches it ends there, after the batch of
    /// trials in progress (so a run may hold up to one batch more), and the server marks it incomplete: it ran fewer
    /// trials than its budget without having run out of time. The default is the server's own allowance of stored
    /// digests.
    pub sweep_digest_bytes: u64,
}

/// Where Hermit made its temporary files before the engine took them over.
const DEFAULT_TRIAL_DIR: &str = "/tmp";

/// Memory-backed and not `/tmp`, so Hermit accepts it and the files cost nothing.
const DEFAULT_SUMMARY_DIR: &str = "/dev/shm";

impl Default for HermitSettings {
    fn default() -> Self {
        HermitSettings {
            bin: std::env::var_os(HERMIT_ENV)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("hermit")),
            epoch: "2026-01-01T00:00:00Z".to_string(),
            trial_timeout: Duration::from_secs(60),
            extra_env: Vec::new(),
            repro_runs: 3,
            max_capture_bytes: 1024 * 1024,
            summary_dir: std::path::Path::new(DEFAULT_SUMMARY_DIR)
                .is_dir()
                .then(|| PathBuf::from(DEFAULT_SUMMARY_DIR)),
            events_file: false,
            events_dir: None,
            trial_dir: PathBuf::from(DEFAULT_TRIAL_DIR),
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES_PER_TRIAL,
            sweep_kept_bytes: MAX_KEPT_BYTES_IN_MEMORY,
            sweep_digest_bytes: MAX_DIGEST_BYTES_IN_MEMORY,
        }
    }
}
