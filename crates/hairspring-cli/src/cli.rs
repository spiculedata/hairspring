use crate::seed_range::SeedRange;
use clap::{Args, Parser, Subcommand, ValueEnum};
use hairspring_core::faults::{FaultKind, Level};
use hairspring_engine::config::MAX_TRIALS_CAP;
use std::path::PathBuf;

/// What `hairspring --version` prints after the program name: the crate version, then the commit it was built from and
/// that commit's date, for example `0.1.0 (f819c1a 2026-10-24)`, or `0.1.0 (unknown)`. See build.rs.
pub const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("HAIRSPRING_BUILD_ID"),
    ")"
);

fn fault_level(word: &str) -> Result<Level, String> {
    let known = || Level::ALL.map(Level::as_str).join(", ");
    Level::parse(word).ok_or_else(|| format!("a level is one of {}", known()))
}

fn fault_kind(word: &str) -> Result<FaultKind, String> {
    let known = || FaultKind::ALL.map(FaultKind::as_str).join(", ");
    FaultKind::parse(word).ok_or_else(|| format!("a kind is one of {}", known()))
}

#[derive(Parser)]
#[command(
    name = "hairspring",
    version = VERSION,
    about = "Deterministic simulation testing: explore, shrink, replay."
)]
pub struct Cli {
    /// Path to the target configuration.
    #[arg(long, global = true, default_value = "hairspring.toml")]
    pub config: PathBuf,
    /// Path to the local results database.
    #[arg(long, global = true, default_value = ".hairspring/hairspring.db")]
    pub db: PathBuf,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Write a starter hairspring.toml.
    Init,
    /// List the available targets.
    Targets(crate::commands::targets::TargetsArgs),
    /// Explore targets for property violations; exit 1 if any is found.
    Test(TestArgs),
    /// Experimental: run other seeds from a chosen moment of a stored trial (targets of the dhyve backend with
    /// `branch_points = true`).
    Branch(BranchArgs),
    /// Experimental, off unless HAIRSPRING_ALLOW_EXEC=1: run one command in a copy of a stored trial's machine, at a chosen moment (targets of
    /// the dhyve backend with `branch_points = true`).
    Exec(ExecArgs),
    /// Experimental, off unless HAIRSPRING_ALLOW_EXEC=1: read one file out of a copy of a stored trial's machine, at a chosen moment.
    Copy(CopyArgs),
    /// Visit every reachable state of a simulation target within stated limits; exit 1 if one violates.
    Check(CheckArgs),
    /// Replay a bundle (file, `-` for stdin, or stored hash); exit 1 if it still fails.
    Replay(ReplayArgs),
    /// Confirm a failing seed: same-seed reruns, a bundle replay and optional controls, each recorded.
    Confirm(ConfirmArgs),
    /// Check that targets are deterministic (same seed, same trace).
    Doctor(DoctorArgs),
    /// List stored runs, newest first.
    Results(ResultsArgs),
    /// Show one stored run.
    Show(ShowArgs),
    /// Experimental: the failures of a stored run, each way of failing shown once.
    Bugs(BugsArgs),
    /// List a stored run's trials, with filters.
    Trials(crate::commands::trials::TrialsArgs),
    /// Print what one trial of a stored run wrote.
    Output(crate::commands::output::OutputArgs),
    /// List stored failures across runs, newest first.
    Failures(crate::commands::failures::FailuresArgs),
    /// Search what a run's trials wrote: the lines that have a text, and which seeds have it and which do not.
    SearchOutput(SearchOutputArgs),
    /// Inspect or export stored bundles.
    Bundle {
        #[command(subcommand)]
        command: BundleCommand,
    },
    /// Remove old runs and what only they refer to. Reports first and removes nothing unless --apply is given.
    Gc(GcArgs),
    /// Start the web server, REST API and MCP endpoint.
    Serve(crate::commands::serve::ServeArgs),
    /// Run a worker that pulls jobs from a server.
    Worker(crate::commands::worker::WorkerArgs),
    /// Run the MCP server over stdio for local agents.
    Mcp,
    /// Create an API token for the server (printed once).
    Token(crate::commands::token::TokenArgs),
    /// Experimental: look at a Docker Compose project, or pack it into one file.
    #[cfg(feature = "compose")]
    Compose {
        #[command(subcommand)]
        command: crate::commands::compose::ComposeCommand,
    },
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
    Junit,
    Sarif,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum CheckFormat {
    Text,
    Json,
}

#[derive(Args)]
#[command(
    after_help = "Visits states breadth-first, so a violation it finds has a shortest trace. It answers about the model, not about the real program, and only for targets that provide an exact state key (`Sim::state_key`). A model with an unbounded counter does not close; a limit then ends the search with nothing concluded.\n\nExit codes:\n  0 the search completed within these limits and found no violation\n  1 a violation exists; a bundle is written and `hairspring replay` fails on it\n  2 error, including a target with no state key\n  3 a limit was reached: nothing is concluded"
)]
pub struct CheckArgs {
    /// The simulation target to check.
    pub target: String,
    /// Most distinct states to keep. Memory is bounded by this times the size of one state and its key.
    #[arg(long, default_value_t = hairspring_core::check::Limits::default().max_states)]
    pub max_states: usize,
    /// Deepest level (actions from the start) whose states are expanded.
    #[arg(long, default_value_t = hairspring_core::check::Limits::default().max_depth)]
    pub max_depth: usize,
    #[arg(long, value_enum, default_value = "text")]
    pub format: CheckFormat,
    /// Where to write the bundle file when a violation is found.
    #[arg(long, default_value = ".hairspring/bundles")]
    pub bundle_dir: PathBuf,
}

#[derive(Args)]
pub struct TestArgs {
    /// Targets to run (default: all).
    pub targets: Vec<String>,
    /// Exploration seed (default: random; always printed). A sweep runs consecutive seeds from this one.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Override the step budget.
    #[arg(long)]
    pub budget_steps: Option<u64>,
    /// Override the wall-clock budget in seconds. Up to 86400 on this machine (a server holds a run to 600 unless it was
    /// started with --max-run-secs, and `hairspring mcp` to 600). A sweep over a range you named with --seeds or --trials
    /// that ends before the last seed with no failure exits 3, not 0, and says how many seeds ran and where to go on.
    #[arg(long)]
    pub budget_secs: Option<u64>,
    /// Run the whole trial budget past every failure and store every trial, so the report can state a rate with an
    /// interval. Without it a run stops at its first confirmed failure.
    #[arg(long)]
    pub sweep: bool,
    /// How many trials a sweep runs (default: the target's own budget, at most 10000).
    #[arg(
        long,
        requires = "sweep",
        value_parser = clap::value_parser!(u64).range(1..=MAX_TRIALS_CAP)
    )]
    pub trials: Option<u64>,
    /// The seeds a sweep runs, as FIRST..END with END left out (for example 100..200 is 100 trials).
    #[arg(long, requires = "sweep", conflicts_with_all = ["seed", "trials"])]
    pub seeds: Option<SeedRange>,
    /// Experimental: go on over new seeds until this much time is spent, for example 90s, 30m, 8h or 2d (at most 30d). Each
    /// new way of failing is shown as it is found. Runs of up to 10000 seeds follow each other, each stored on its own.
    /// One target; the seeds go on from --seed.
    #[arg(
        long = "for",
        value_name = "TIME",
        requires = "sweep",
        value_parser = crate::seed_range::parse_time,
        conflicts_with_all = ["seeds", "trials", "budget_secs", "confirm", "format"]
    )]
    pub run_for: Option<std::time::Duration>,
    /// Experimental: with --for, stop as soon as this many different ways of failing were found.
    #[arg(long, requires = "run_for", value_parser = clap::value_parser!(u64).range(1..))]
    pub stop_after: Option<u64>,
    /// After the sweep, run the confirmation pipeline on every failure row it stored (the defaults of `hairspring
    /// confirm`) and print the results. Needs --sweep and text output; the exit status stays the sweep's. Command line
    /// only: servers and workers do not do this.
    #[arg(long, requires = "sweep")]
    pub confirm: bool,
    /// Experimental: put faults between the services of a kind = "compose" target, in place of what its `faults` table says: off, low,
    /// medium or high. Each seed draws its own faults, always the same ones.
    #[arg(long, value_name = "LEVEL", value_parser = fault_level)]
    pub faults: Option<Level>,
    /// Experimental: the kinds of fault, separated by commas (kill, restart, pause, cut, delay, loss, clock, partition), in place of the table's.
    #[arg(long, value_name = "KIND,...", value_delimiter = ',', value_parser = fault_kind)]
    pub fault_kinds: Vec<FaultKind>,
    /// Experimental: run the one --seed again with the target's faults left out and all else as it was, to see whether a finding needs
    /// them. Give the --faults and --fault-kinds of the first run too, if it had them. The result counts in no rate.
    #[arg(long, requires = "seed", conflicts_with = "sweep")]
    pub without_faults: bool,
    #[arg(long, value_enum, default_value = "text")]
    pub format: Format,
    /// Where to write bundle files for failures.
    #[arg(long, default_value = ".hairspring/bundles")]
    pub bundle_dir: PathBuf,
}

#[derive(Args)]
#[command(
    after_help = "The trial is run again up to the point, and to its end from the save made there. When it does not run the same way as before, nothing is run from it. The branch is a run of its own; the run it starts from does not change.\n\nExit codes are those of `hairspring test --sweep`: 0 no violation, 1 a violation, 2 error (including a trial that did not run the same way again), 3 inconclusive."
)]
pub struct BranchArgs {
    /// The run that holds the trial (run_...). It must be finished.
    pub run: String,
    /// The trial, by its number in the run (the first is 0).
    #[arg(long)]
    pub trial: u64,
    /// The point as a count of branches after the save the trial started from.
    #[arg(long, value_name = "COUNT", conflicts_with = "after_line")]
    pub at: Option<u64>,
    /// The point as the moment right after an output line that holds TEXT.
    #[arg(long, value_name = "TEXT")]
    pub after_line: Option<String>,
    /// Which of the lines that hold the text, counted from 1.
    #[arg(long, default_value_t = 1, requires = "after_line")]
    pub occurrence: u32,
    /// How many seeds to run from the point.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=hairspring_engine::branch::MAX_BRANCH_SEEDS))]
    pub seeds: u64,
    /// The first of them (default: random; always printed).
    #[arg(long)]
    pub first_seed: Option<u64>,
    /// The wall-clock budget in seconds.
    #[arg(long)]
    pub budget_secs: Option<u64>,
    /// Only repeat the trial and list its output lines, each with its count for --at. Nothing is saved, run or stored.
    #[arg(long, conflicts_with_all = ["at", "after_line", "seeds", "first_seed"])]
    pub list_lines: bool,
    /// Where to write bundle files for failures.
    #[arg(long, default_value = ".hairspring/bundles")]
    pub bundle_dir: PathBuf,
}

/// A chosen moment of a stored trial.
#[derive(Args)]
pub struct PointArgs {
    /// The run that holds the trial (run_...). It must be finished.
    pub run: String,
    /// The trial, by its number in the run (the first is 0).
    #[arg(long)]
    pub trial: u64,
    /// The point as a count of branches after the save the trial started from (`hairspring branch RUN --trial N --list-lines` shows some).
    #[arg(long, value_name = "COUNT", conflicts_with = "after_line")]
    pub at: Option<u64>,
    /// The point as the moment right after an output line that holds TEXT.
    #[arg(long, value_name = "TEXT")]
    pub after_line: Option<String>,
    /// Which of the lines that hold the text, counted from 1.
    #[arg(long, default_value_t = 1, requires = "after_line")]
    pub occurrence: u32,
    /// In which service, for a target with several (a Compose project). It must be running at that moment.
    #[arg(long, value_name = "NAME")]
    pub service: Option<String>,
}

#[derive(Args)]
#[command(
    after_help = "The trial is run again up to the point and checked, as for `hairspring branch`; then one more machine goes on from there, runs the command beside the program and ends. The run itself does not change. What the command shows is an experiment: it is no run and no finding, and counts in no rate. Each use is written to `exec.log` beside the local results database, with the whole command.\n\nExit codes: 0 there was an answer (the command's own exit code is printed), 2 error."
)]
pub struct ExecArgs {
    #[command(flatten)]
    pub point: PointArgs,
    /// How long the command may take, in the guest's time.
    #[arg(long, default_value_t = 5000, value_parser = clap::value_parser!(u32).range(1..=i64::from(hairspring_engine::ask::MAX_TIME_MS)))]
    pub time_ms: u32,
    /// How much of its output is kept, in KiB.
    #[arg(long, default_value_t = 64, value_parser = clap::value_parser!(u32).range(1..=i64::from(hairspring_engine::ask::MAX_OUTPUT_BYTES / 1024)))]
    pub output_kib: u32,
    /// The program in the guest and its arguments. It is run as it is, without a shell.
    #[arg(last = true, required = true)]
    pub command: Vec<String>,
}

#[derive(Args)]
#[command(
    after_help = "The trial is run again up to the point and checked, as for `hairspring branch`; then one more machine goes on from there, stops the program, sends the file and ends. The run itself does not change. Only a regular file of at most 1 MiB is read. Each use is written to `exec.log` beside the local results database.\n\nExit codes: 0 the file was written, 2 error."
)]
pub struct CopyArgs {
    #[command(flatten)]
    pub point: PointArgs,
    /// The file in the guest, as an absolute path in the program's file system. A link is not read: name the file itself.
    pub guest_path: String,
    /// The file to write here. It must not exist yet.
    pub local_file: PathBuf,
    /// Write over LOCAL_FILE when it is a regular file. A link is never followed.
    #[arg(long)]
    pub overwrite: bool,
}

#[derive(Args)]
#[command(
    after_help = "Exit codes:\n  0 not reproduced, on the environment it was recorded in\n  1 reproduced: the property is still violated\n  2 error (including a replay refused because the environment changed: the dynamic loader, or on the experimental dhyve backend the program or the host)\n  3 not reproduced on a changed environment, or in a way that shows nothing, or the target failed but not as recorded, or not run because the bundle was recorded on another backend: inconclusive, not evidence the bug is fixed"
)]
pub struct ReplayArgs {
    /// Bundle file, `-` for stdin, or a stored bundle hash.
    pub input: String,
    /// Replay even when the host's dynamic loader, or on the experimental dhyve backend the host, differs from the recording (the
    /// differences are still reported).
    #[arg(long)]
    pub allow_environment_change: bool,
}

#[derive(Args)]
#[command(
    after_help = "Checks, in order: same-seed reruns (default 3, on Hermit each compared on behaviour hash, schedule fingerprint and failing property; on the experimental dhyve backend on the failure's text and exit status), a replay of the bundle with its environment check, then a fixed-version control (--control) and Hermit's strict determinism verify (--strict-verify) when asked for, and last the needed faults (--needed-faults, experimental). Every check is recorded; for a run or failure id the results are stored and `hairspring show` summarises them.\n\nFinding: candidate -> rerun_repeated (reruns repeat it) -> confirmed (and the replay does) -> verified (and the strict verify agrees), or not_reproducible, or control_failed (the fixed build still fails at the seed).\n\nExit codes, from the checks of this confirmation alone:\n  1 confirmed or verified: the failure repeats\n  0 not_reproducible: it did not repeat on the environment it was recorded in\n  2 error, including a request over the limits\n  3 inconclusive: rerun_repeated (reruns only), the seed failed but not as recorded (experimental dhyve backend), a check that was asked for gave no answer or did not run (an earlier finding then stays unless another check says something new) or the environment differs from the recording (including a bundle recorded on another backend, which is not run), or the control failed; none of these shows the bug is fixed"
)]
pub struct ConfirmArgs {
    /// A run id (run_...) or failure id (fail_...) whose results are stored, or a bundle file, `-` for stdin or a stored
    /// bundle hash, which are confirmed without storing anything.
    pub input: String,
    /// Same-seed reruns, 1 to 10.
    #[arg(long, default_value_t = hairspring_engine::confirm::DEFAULT_RERUNS)]
    pub reruns: u32,
    /// A target that runs the fixed build: the same seed and flags on it should not fail.
    #[arg(long)]
    pub control: Option<String>,
    /// Also run Hermit's strict determinism verify (two more runs). On the experimental dhyve backend it compares the final state
    /// of the machine in the runs already made.
    #[arg(long)]
    pub strict_verify: bool,
    /// Also find which of its faults the failure needs (experimental, only for a target with `faults`): the same seed is run with
    /// fewer and fewer of them, each step a run of its own. Stored as the check `needed_faults`, which changes nothing in the
    /// finding. It says without which faults this trial did not fail in the same way, not what the cause is.
    #[arg(long)]
    pub needed_faults: bool,
    /// The most runs that --needed-faults may take, 2 to 200. When they do not suffice the result is inconclusive and says how far
    /// it came.
    #[arg(long, value_name = "RUNS", requires = "needed_faults", default_value_t = hairspring_engine::confirm::DEFAULT_NEEDED_FAULTS_RUNS)]
    pub needed_faults_runs: u32,
    /// Go on when the host's dynamic loader, or on the experimental dhyve backend the host, differs from the recording (the
    /// differences are still recorded).
    #[arg(long)]
    pub allow_environment_change: bool,
    /// Wall-clock budget for the whole confirmation in seconds, 1 to 600, and 120 when not given; on the experimental dhyve
    /// backend 1 to 7200, and 1800. Checks that do not fit are skipped.
    #[arg(long)]
    pub wall_secs: Option<u64>,
    /// Print the stored answer as one JSON document: an object for a failure id or a bundle, an array with an entry per
    /// failure for a run id.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct DoctorArgs {
    /// Targets to check (default: all).
    pub targets: Vec<String>,
    #[arg(long, default_value_t = 8)]
    pub seeds: u32,
    #[arg(long, default_value_t = 200)]
    pub steps: usize,
    /// Report whether this machine meets the `process` backend's prerequisites (Hermit, perf counters, ptrace),
    /// instead of checking targets. Exits 4 when it cannot run here.
    #[arg(long, conflicts_with = "backend")]
    pub process_backend: bool,
    /// Report whether this machine meets the named backend's prerequisites and, when one is missing, how to fix it,
    /// instead of checking targets. Exits 4 when it cannot run here. `--backend hermit` is the same report as
    /// `--process-backend`.
    #[arg(long, value_name = "NAME")]
    pub backend: Option<String>,
}

#[derive(Args)]
pub struct ResultsArgs {
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
    /// Print NDJSON: one line per run, then `{"_next":null}`.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct ShowArgs {
    /// A run id (run_...).
    pub id: String,
    /// Print NDJSON: the run, one line per property, then `{"_next":null}`.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
#[command(
    after_help = "Failing trials are put together by the property that failed, or else by their reason without its numbers. One that only ended with an exit code or a signal is told apart by an error line that was in none of the passing outputs read. Not every trial keeps its output; the answer says how many were read. A group is not proof of one bug: two bugs can fail alike, and one bug can fail in two ways.\n\nExit codes:\n  0 shown, whether or not anything failed\n  2 error"
)]
pub struct BugsArgs {
    /// A run id (run_...).
    pub id: String,
    /// Print one JSON document instead of text.
    #[arg(long)]
    pub json: bool,
}

/// The verdicts `search-output --verdict` can name: the same words as the `verdict` filter of the HTTP API.
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum VerdictArg {
    Pass,
    Violation,
    Inconclusive,
    Cut,
    Unusable,
    Infra,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum StreamArg {
    Stdout,
    Stderr,
}

#[derive(Args)]
#[command(
    after_help = "Only output that was kept can be searched. Most passing trials keep none, a passing trial of a `sim` target never has any, and a long stream loses its middle or its beginning; the summary says how many trials that leaves open. A trial counts as not having the text only when all of its output was read. Lines that start with `hermit:` are dropped from what a `process` target prints before anything is kept, and leave no trace. What a program of the experimental dhyve backend printed before it said `ready` is in no trial's output.\n\nLines are listed by trial in judging order, then standard output before standard error, then by line number. That is the order each stream was recorded in; there is no time order between the two streams, or between threads or processes that write to one. Control characters are shown as \\u{1B}, and TEXT can have them in that form.\n\nExit codes:\n  0 the text is in some trial's output, or everything asked for was read and none of it has the text. With --verdict, --seed or --stream that says nothing about the other trials or the other stream\n  2 error\n  3 no line has the text, but not everything could be read: nothing is concluded. A run that was cancelled or ended in an error always counts as not read in full"
)]
pub struct SearchOutputArgs {
    /// A run id (run_...).
    pub id: String,
    /// The text to look for within a line: plain text, not a pattern (1 to 200 characters).
    pub text: String,
    /// Take upper and lower case letters as the same.
    #[arg(short, long)]
    pub ignore_case: bool,
    /// Only trials with this verdict.
    #[arg(long, value_enum)]
    pub verdict: Option<VerdictArg>,
    /// Only this output stream (default: both).
    #[arg(long, value_enum)]
    pub stream: Option<StreamArg>,
    /// Only the trial that ran this seed.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Lines shown before and after each match, 0 to 5.
    #[arg(short = 'C', long, default_value_t = hairspring_service::DEFAULT_CONTEXT_LINES as u8, value_parser = clap::value_parser!(u8).range(0..=hairspring_service::MAX_CONTEXT_LINES as i64))]
    pub context: u8,
    /// Most matching lines to print.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..))]
    pub limit: u32,
    /// List the seeds that have the text, those that do not and those that cannot be told, instead of the lines.
    #[arg(long)]
    pub seeds: bool,
    /// Print NDJSON: a summary, one line per matching line (or per trial with --seeds), then a control line.
    #[arg(long)]
    pub json: bool,
}

/// The states `gc --state` can name. Queued and running runs are never removed, so they cannot be named.
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum GcState {
    Passed,
    Inconclusive,
    Failed,
    Error,
    Cancelled,
}

impl GcState {
    pub fn run_state(self) -> hairspring_store::RunState {
        match self {
            GcState::Passed => hairspring_store::RunState::Passed,
            GcState::Inconclusive => hairspring_store::RunState::Inconclusive,
            GcState::Failed => hairspring_store::RunState::Failed,
            GcState::Error => hairspring_store::RunState::Error,
            GcState::Cancelled => hairspring_store::RunState::Cancelled,
        }
    }
}

#[derive(Args)]
#[command(
    after_help = "Without --apply this only reports what it would remove, and changes nothing. The report ends with the arguments that remove exactly what it shows: --apply --cutoff T --expect-runs N --expect-digest D. With them the same runs are looked at again (the cutoff is fixed, not recomputed), and the removal goes ahead only if the runs found are the runs the report showed: same count, same digest of their ids.\n\nWhat goes: the selected runs with their failures, stored check results, trials, events, jobs and trial trees; the stored bundles and trial output that nothing else refers to; and bundle files in --bundle-dir that are copies of the bundles removed. Queued and running runs, and runs with a queued or running job, are never removed. A trial tree is removed whole or not at all. By default failed runs are kept (they hold the evidence): add --state failed to include them.\n\nRun it when no worker is running jobs. The cutoff is measured with this computer's clock. The database file does not shrink (SQLite reuses the space; run VACUUM to give it back).\n\nExit codes:\n  0 reported, or removed everything the report showed\n  2 error, a refused --apply (nothing removed), a removal that removed fewer runs than the report showed (the output says why each was kept), stopped part-way, or could not remove a bundle file; the output says what was removed"
)]
pub struct GcArgs {
    /// Only runs that finished (or, if they never did, were created) longer ago than this: a whole number and h, d or
    /// w, for example 30d.
    #[arg(long)]
    pub older_than: String,
    /// The states to remove, comma separated or repeated (default: passed, error, cancelled; an inconclusive run is kept unless named, because it may hold the only record of an UNPROVEN marker).
    #[arg(long = "state", value_enum, value_delimiter = ',')]
    pub states: Vec<GcState>,
    /// Remove what the report shows. Needs --cutoff, --expect-runs and --expect-digest from the report.
    #[arg(long)]
    pub apply: bool,
    /// The cutoff a report printed (milliseconds since 1970, UTC), instead of --older-than before now. It may not be
    /// later than --older-than allows.
    #[arg(long)]
    pub cutoff: Option<i64>,
    /// With --apply: the number of runs the report shows. Nothing is removed if the count is different.
    #[arg(long, requires = "apply")]
    pub expect_runs: Option<u64>,
    /// With --apply: the digest of the runs the report shows. Nothing is removed if the runs found are different.
    #[arg(long, requires = "apply")]
    pub expect_digest: Option<String>,
    /// Print one JSON document instead of text.
    #[arg(long)]
    pub json: bool,
    /// Where `hairspring test` writes bundle files; the copies of removed bundles in here are removed too.
    #[arg(long, default_value = ".hairspring/bundles")]
    pub bundle_dir: PathBuf,
}

#[derive(Subcommand)]
pub enum BundleCommand {
    /// Print a stored bundle.
    Show { hash: String },
    /// Write a stored bundle to a file.
    Export {
        hash: String,
        #[arg(short, long)]
        output: PathBuf,
    },
}
