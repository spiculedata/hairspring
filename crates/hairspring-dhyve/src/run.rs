//! `run` for the trial shape: one prepare, then one restore for each seed, each judged by the engine's ladder. An
//! infrastructure failure ends the run with an error and is never counted as a finding. Replay and confirmation of a finding
//! are in `confirm`.
//!
//! A target with a `rootfs` runs a user's program: the image built from its tree replaces the guest image, and each trial
//! is judged from the program's framed output. A target with none runs the program built into the guest image.
use crate::branch::{took_seed, NoPoint, Walk, Way};
use crate::compose_cut::CutTally;
use crate::compose_faults::AskTally;
use crate::compose_judge::Project;
use crate::ending::Ending;
use crate::error::InfraError;
use crate::fwcfg::Inputs;
use crate::image_info::{notice_lines, GuestImage};
use crate::judge::{judge_trial, Judged};
use crate::ready_seed::SeedTally;
use crate::second_go::{once_more_after_wrong_stop, Asked, SeedStart};
use crate::session::{so_far, Ended, Session};
use crate::shape::{LimitFrom, VmShape};
use crate::trial::TrialRun;
use crate::trial_record::{with_properties, Evidence, Records};
use crate::user_judge::{judge_user_trial, judge_user_trial_as};
use crate::user_run::{set_up, set_up_compose, Program, UserRun};
use crate::BACKEND_ID;
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Progress, RunRequest};
use hairspring_engine::branch::{same_input, SavedPoint};
use hairspring_engine::config::{
    Budget, CheckpointAt, TargetKind, TargetSpec, DHYVE_DEFAULT_TRIAL_SECS,
};
use hairspring_engine::no_answer::{with_first_reason, NoAnswer};
use hairspring_engine::report::{FailureReport, RunOutcome, RunStatus};
use hairspring_engine::sweep::{assemble, assemble_error, SweepEnd, MAX_FIRST_FAILING_SEEDS};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::verdict::Verdict;
use hairspring_engine::EngineError;
use std::time::{Duration, Instant};

const BUILD: &str = concat!("dhyve-", env!("CARGO_PKG_VERSION"));
const CANCELLED: &str = "cancelled";
/// Why a seed has no answer whose trial was ended because the run was.
const STOPPED: &str = "the run was asked to stop while this seed ran, so it has no answer";
/// A sweep ends when this many trials in a row fail in the host.
const MAX_INFRA_IN_A_ROW: u32 = 3;

/// The run of trials that failed in the host, counted in a row.
#[derive(Default)]
pub(crate) struct InfraStreak(u32);

impl InfraStreak {
    /// Counts one judged trial; true when the sweep must end because of the run of host errors.
    pub(crate) fn ends_sweep(&mut self, kind: ReportedVerdict) -> bool {
        self.0 = if kind == ReportedVerdict::Infra {
            self.0 + 1
        } else {
            0
        };
        self.0 >= MAX_INFRA_IN_A_ROW
    }
}

/// What to say when the guest had used `used` branches by the time the checkpoint was taken and the target's limit is not
/// above that: every trial would end at once.
fn limit_already_used(limit: u64, used: u64) -> Option<String> {
    (limit <= used).then(|| {
        format!(
            "`branch_limit` is {limit}, and the guest had used {used} branches when it was ready; raise `branch_limit` well above that"
        )
    })
}

/// [`limit_already_used`] for a target's shape: only a limit counted from power-on can have been used up by the start. Counted
/// from the checkpoint, the budget begins at the checkpoint and the start never uses any of it.
fn limit_used_by_start(shape: &VmShape, used: u64) -> Option<String> {
    match shape.limit_from() {
        LimitFrom::PowerOn => limit_already_used(shape.branch_limit(), used),
        LimitFrom::Checkpoint => None,
    }
}

/// Removes a checkpoint directory when the run ends, on every path.
pub(crate) struct RemoveOnDrop(pub(crate) std::path::PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Tally {
    trials: u64,
    inconclusive: u64,
    log: Vec<TrialReport>,
    records: Records,
}

impl Tally {
    /// Hands over the row written last, which is final once it is in the log.
    fn hand_over_last(&self, req: &RunRequest) {
        if let Some(row) = self.log.last() {
            req.judged_trial(row);
        }
    }

    /// The run's end when no trial was a finding. Trials that were all inconclusive, or none, tested nothing and are an
    /// error, never a pass.
    fn finish(self, started: Instant) -> RunOutcome {
        let elapsed = started.elapsed().as_millis() as u64;
        let nothing = match (self.trials, self.inconclusive) {
            (0, _) => Some("no trial was judged; nothing was tested".to_string()),
            (n, i) if n == i => Some(with_first_reason(
                format!("all {n} trials were inconclusive (timed out, or their output could not be used); nothing was tested"),
                &self.log,
            )),
            _ => None,
        };
        let outcome = match nothing {
            Some(text) => RunOutcome::error(text)
                .with_trials_attempted(self.trials)
                .with_inconclusive(self.inconclusive)
                .with_elapsed_ms(elapsed),
            None => RunOutcome::passed(self.trials, self.trials, elapsed)
                .with_inconclusive(self.inconclusive)
                .with_no_answer(NoAnswer::from_rows(&self.log)),
        };
        outcome.with_trial_log(self.log)
    }

    /// The end of a sweep: every trial judged so far is kept, and `error` says why it stopped early (a cancel or a host failure).
    fn sweep_end(
        self,
        failures: Vec<FailureReport>,
        started: Instant,
        error: Option<String>,
    ) -> RunOutcome {
        let mut failures = failures.into_iter();
        let end = SweepEnd {
            rows: self.log,
            failure: failures.next(),
            steps_executed: self.trials,
            elapsed_ms: started.elapsed().as_millis() as u64,
        };
        // A sweep in which no seed could be rated says why the first one could not, so the library or the host fault is named.
        let first_error = end
            .rows
            .iter()
            .find(|r| r.verdict == ReportedVerdict::Infra)
            .map(|r| r.reason.clone());
        // Whatever ends a sweep early, every finding and the counts so far are kept. With a finding the run is a failed one that
        // also carries the error text; with none it is an error.
        let outcome = match error {
            Some(text) if end.failure.is_some() => RunOutcome {
                error: Some(text),
                ..assemble(end)
            },
            Some(text) => assemble_error(text, end),
            None => assemble(end),
        };
        let outcome = match (&outcome.error, first_error) {
            (Some(text), Some(reason))
                if outcome.status == RunStatus::Error && !text.contains(&reason) =>
            {
                RunOutcome {
                    error: Some(format!("{text}; the first error: {reason}")),
                    ..outcome
                }
            }
            _ => outcome,
        };
        outcome.with_more_failures(failures.collect())
    }

    fn errored(&self, text: impl Into<String>, started: Instant) -> RunOutcome {
        RunOutcome::error(text)
            .with_trials_attempted(self.trials)
            .with_inconclusive(self.inconclusive)
            .with_trial_log(self.log.clone())
            .with_elapsed_ms(started.elapsed().as_millis() as u64)
    }
}

pub(crate) fn reported(verdict: &Verdict) -> (ReportedVerdict, String) {
    match verdict {
        Verdict::Pass => (ReportedVerdict::Pass, String::new()),
        Verdict::Violation(r) | Verdict::Deadlock(r) => (ReportedVerdict::Violation, r.clone()),
        Verdict::Hang(r) => (ReportedVerdict::Inconclusive, r.clone()),
        Verdict::Inconclusive(r) => (ReportedVerdict::Unusable, r.clone()),
        Verdict::Infra(r) => (ReportedVerdict::Infra, r.clone()),
    }
}

/// What a failing run's bundle records about the guest image, besides the pins of the files it was built from.
fn bundle_params(
    user: Option<&UserRun>,
    image: Option<&GuestImage>,
) -> Vec<(&'static str, String)> {
    let mut params = user.map_or_else(Vec::new, |u| u.params.clone());
    if let Some(image) = image {
        params.push(("image_features", image.features.as_str().to_string()));
        params.push(("image_launch_off", image.off_text()));
    }
    params
}

fn failure(
    spec: &TargetSpec,
    seed: u64,
    message: &str,
    checkpoint: &[String; 3],
    params: &[(&'static str, String)],
    of_seed: Vec<(String, String)>,
) -> FailureReport {
    let mut bundle = Bundle::new(seed, BUILD, Vec::new())
        .with_target(spec.name.clone())
        .with_backend(BACKEND_ID)
        .with_param("checkpoint_sha256", checkpoint.join(","));
    for (key, value) in params {
        bundle = bundle.with_param(*key, value.clone());
    }
    for (key, value) in of_seed {
        bundle = bundle.with_param(key, value);
    }
    FailureReport {
        target: spec.name.clone(),
        backend: BACKEND_ID.to_string(),
        message: message.to_string(),
        original_len: 0,
        shrunk_len: 0,
        steps: Vec::new(),
        bundle: bundle.encode(),
    }
}

/// With the stand-in VM programs only: a panic before trial `N` (counted from 0) when this variable is set, so that a test can
/// see what a crash in a later trial leaves behind.
#[cfg(feature = "fake-vmm")]
pub const ENV_FAKE_PANIC_AT_TRIAL: &str = "HAIRSPRING_DHYVE_FAKE_PANIC_AT_TRIAL";

#[cfg(feature = "fake-vmm")]
fn fake_panic_before(ordinal: u64) {
    let at = std::env::var(ENV_FAKE_PANIC_AT_TRIAL)
        .ok()
        .and_then(|v| v.parse::<u64>().ok());
    assert!(
        at != Some(ordinal),
        "a panic before trial {ordinal}, asked for by a test"
    );
}

/// Hands a finding to the request's sink, when it has one. An error says which seed's finding could not be kept.
fn keep_finding(req: &RunRequest, seed: u64, finding: &FailureReport) -> Result<(), String> {
    match &req.finding_sink {
        Some(sink) => sink
            .keep(finding)
            .map_err(|e| format!("the finding of seed {seed} could not be kept: {e}")),
        None => Ok(()),
    }
}

pub(crate) fn judge_for(
    project: Option<&Project>,
    user: bool,
    ready: bool,
    run: &TrialRun,
    timeout_secs: u64,
) -> Result<Judged, InfraError> {
    if let Some(project) = project {
        project.judge_trial(run, timeout_secs)
    } else if user && ready {
        judge_user_trial_as(run, timeout_secs, true)
    } else if user {
        judge_user_trial(run, timeout_secs)
    } else {
        judge_trial(run, timeout_secs, false)
    }
}

/// Reports a step of the set-up, before any trial. `Some` is the end of a run that was asked to stop.
fn report_set_up(
    req: &RunRequest,
    started: Instant,
    progress: &mut dyn FnMut(Progress) -> bool,
    message: &str,
    input_id: Option<&str>,
) -> Option<RunOutcome> {
    let keep_going = progress(Progress {
        steps: 0,
        trials: 0,
        message: message.to_string(),
        input_id: input_id.map(String::from),
    });
    (!keep_going).then(|| match req.mode.is_sweep() {
        true => Tally::default().sweep_end(Vec::new(), started, Some(CANCELLED.to_string())),
        false => RunOutcome::error(CANCELLED),
    })
}

/// Builds the guest image of a target that brings files of its own; None for one whose program is in the guest image.
fn build_image(
    session: &Session,
    kind: &TargetKind,
    ready: bool,
    without_faults: bool,
) -> Result<Option<UserRun>, InfraError> {
    match kind {
        TargetKind::Compose { pack, faults, .. } => {
            let branch_points = kind.branch_points();
            set_up_compose(
                session,
                pack,
                branch_points,
                faults.as_ref(),
                kind.checks(),
                without_faults,
            )
            .map(Some)
        }
        TargetKind::Process {
            command,
            env,
            cwd,
            rootfs: Some(rootfs),
            ..
        } => {
            let program = Program {
                command,
                env,
                cwd: cwd.as_deref(),
                rootfs,
                ready,
                branch_points: kind.branch_points(),
            };
            set_up(session, &program).map(Some)
        }
        _ => Ok(None),
    }
}

/// What packing left out or changed, as warnings to stand beside a finding: a finding can come from exactly that. A run may
/// carry only so many warnings, so the notices are put together.
fn notices_beside(notices: &[String]) -> Vec<String> {
    const MOST: usize = 16;
    const MOST_CHARS: usize = 1800;
    let mut texts: Vec<String> = Vec::new();
    for notice in notices {
        let notice = crate::user_judge::shown_up_to(notice, MOST_CHARS / 2);
        match texts.last_mut() {
            Some(last) if last.chars().count() + notice.chars().count() < MOST_CHARS => {
                last.push_str(" | ");
                last.push_str(&notice);
            }
            _ => texts.push(format!("from packing: {notice}")),
        }
    }
    texts.truncate(MOST);
    texts
}

/// A target made ready for its VMs: its shape, its waits and, for a user's program, the image built from its files.
pub(crate) struct Machine {
    pub session: Session,
    pub user: Option<UserRun>,
    /// The program is saved once it says `ready`.
    pub ready: bool,
    pub timeout_secs: u64,
}

/// Why a target could not be made ready. No VM was started.
pub(crate) enum NotSetUp {
    /// Not a target this backend runs.
    Kind(EngineError),
    /// The caller asked to stop.
    Stopped,
    Failed(String),
}

/// Makes `spec` ready. `without_faults` leaves the target's faults out, and everything else as it is with them. `building` is called
/// before the image is built, which can take a minute; `false` stops.
pub(crate) fn set_up_target(
    session: &Session,
    spec: &TargetSpec,
    without_faults: bool,
    building: &mut dyn FnMut(&str) -> bool,
) -> Result<Machine, NotSetUp> {
    // The target's `hang_is_violation` is not passed on: a trial with no exit report before its cap is inconclusive here,
    // because what a stop that left no exit report means has not been shown on a host.
    let (TargetKind::Process {
        trial_timeout_secs,
        memory_mib,
        branch_limit,
        ..
    }
    | TargetKind::Compose {
        trial_timeout_secs,
        memory_mib,
        branch_limit,
        ..
    }) = &spec.kind
    else {
        return Err(NotSetUp::Kind(EngineError::BackendUnavailable(
            spec.kind.name().to_string(),
        )));
    };
    let timeout_secs = trial_timeout_secs.unwrap_or(DHYVE_DEFAULT_TRIAL_SECS);
    session
        .host
        .allows_trials_of(timeout_secs, "the target asks for")
        .map_err(NotSetUp::Failed)?;
    // The shape is the target's, checked again here; every limit and wait that depends on the memory follows from it.
    let shape = VmShape::of_target(*memory_mib, *branch_limit).map_err(NotSetUp::Failed)?;
    let ready = spec.kind.checkpoint_at() == CheckpointAt::Ready;
    let has_no_files = matches!(&spec.kind, TargetKind::Process { rootfs: None, .. });
    if ready && has_no_files {
        let text = "`checkpoint_at = \"ready\"` needs `rootfs`, the program's own root filesystem";
        return Err(NotSetUp::Failed(text.to_string()));
    }
    // A program saved once it is ready has used branches by then that no trial repeats: the budget is counted from the save.
    let shape = if ready {
        shape.limited_from_checkpoint()
    } else {
        shape
    };
    // The shape first: it scales the prepare's time with the memory, and the time the target names is the one to keep.
    let session = session.with_shape(shape);
    let session = &if ready {
        session.with_ready(spec.kind.ready_timeout_secs())
    } else {
        session
    };
    if !has_no_files {
        let text = match &spec.kind {
            TargetKind::Compose { .. } => "building the machine's image from the project's pack",
            _ => "building the machine's image from the program's files",
        };
        if !building(text) {
            return Err(NotSetUp::Stopped);
        }
    }
    let user = build_image(session, &spec.kind, ready, without_faults)
        .map_err(|e| NotSetUp::Failed(e.to_string()))?;
    let base = user.as_ref().map_or(session, |u| &u.session);
    Ok(Machine {
        session: Session {
            branch_points: spec.kind.branch_points(),
            ..base.with_trial_cap(Duration::from_secs(timeout_secs))
        },
        user,
        ready,
        timeout_secs,
    })
}

/// Runs `budget.max_trials` trials, or until the wall budget or (in search mode) the first finding. The wall clock starts
/// when the prepare has finished: a prepare takes minutes, and a budget of a minute is for the trials.
pub(crate) fn run_trials(
    session: &Session,
    spec: &TargetSpec,
    req: &RunRequest,
    budget: Budget,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<RunOutcome, EngineError> {
    let started = Instant::now();
    if let Some(request) = &req.branch {
        let checked = request.check(req.seed, budget.max_trials);
        let sweep = req.mode.is_sweep() || request.check_only || request.ask.is_some();
        if let Err(why) = checked.and_then(|()| match sweep {
            true => Ok(()),
            false => Err("a branch runs every one of its seeds: use a sweep".to_string()),
        }) {
            return Ok(Tally::default().errored(why, started));
        }
        if request.ask.is_some() {
            if let Err(e) = crate::ask::check_image(session, &spec.kind) {
                return Ok(Tally::default().errored(e.to_string(), started));
            }
        }
    }
    let mut stopped = None;
    let machine = set_up_target(session, spec, req.without_faults, &mut |text| {
        stopped = report_set_up(req, started, progress, text, None);
        stopped.is_none()
    });
    let machine = match machine {
        Ok(machine) => machine,
        Err(NotSetUp::Kind(e)) => return Err(e),
        Err(NotSetUp::Stopped) => {
            return Ok(stopped.unwrap_or_else(|| RunOutcome::error(CANCELLED)))
        }
        Err(NotSetUp::Failed(text)) => return Ok(Tally::default().errored(text, started)),
    };
    if let Some(ask) = req.branch.as_ref().and_then(|b| b.ask.as_ref()) {
        if let Err(why) = crate::ask::place(&machine.session, ask) {
            return Ok(Tally::default().errored(why, started));
        }
    }
    Ok(run_prepared(
        &machine.session,
        spec,
        req,
        budget,
        machine.user.as_ref(),
        machine.timeout_secs,
        started,
        progress,
    ))
}

#[allow(clippy::too_many_arguments)]
fn run_prepared(
    session: &Session,
    spec: &TargetSpec,
    req: &RunRequest,
    budget: Budget,
    user: Option<&UserRun>,
    timeout_secs: u64,
    started: Instant,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    let mut seeds = SeedTally::default();
    let mut asks = AskTally::default();
    let mut cuts = CutTally::default();
    let mut saved_point = None;
    let outcome = run_loop(
        session,
        spec,
        req,
        budget,
        user,
        timeout_secs,
        started,
        progress,
        &mut seeds,
        &mut asks,
        &mut cuts,
        &mut saved_point,
    );
    let outcome = RunOutcome {
        saved_point,
        ..outcome
    };
    let outcome = with_properties(outcome);
    // Beside the result, whatever it is: a finding stays a finding, and the warning says what a pass would not have shown.
    let branch = outcome.saved_point.as_ref().and_then(|p| p.branch.as_ref());
    let devices = branch.filter(|b| !b.same_devices).map(|_| OTHER_DEVICES);
    let notices = user.map_or(&[][..], |u| &u.notices);
    let mut new = match seeds.warning() {
        Some(text) => vec![text],
        None if outcome.failure.is_some() && !notices.is_empty() => notices_beside(notices),
        None => Vec::new(),
    };
    new.extend(asks.warning());
    new.extend(cuts.warning());
    new.extend(devices.map(String::from));
    let mut warnings = outcome.warnings.clone();
    for text in new {
        session.warn(text.clone());
        warnings.push(text);
    }
    outcome.with_warnings(warnings)
}

/// Said beside the result of a branch whose check found it so.
pub(crate) const OTHER_DEVICES: &str = "the machine's devices were not in the same state at the end when the trial went on from the save at the point. Its output, branch count, registers and memory were the same, so the seeds were run";

/// Said once at the start of a run saved at `ready`: what every seed has in common.
const SERVICES_ONCE_NOTE: &str = "the services start once, and that start is the same for every seed; each seed goes on from the save that is made when all of them are ready.";
const READY_ONCE_NOTE: &str = "checkpoint_at = \"ready\": the program's start-up runs once and is the same for every seed; each seed starts after it said `ready`.";

/// How often a long wait for `ready` says that it is still waiting.
const SAY_WAITING_EVERY_SECS: u64 = 30;

/// The prepare of a run. A program that is saved once it says `ready` can take minutes to get there, so the run says now and
/// then that it is waiting, and a stop asked for meanwhile ends the prepare. `Err(true)` is that stop.
pub(crate) fn prepare_run(
    session: &Session,
    inputs: Inputs,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<crate::prepare::Prepared, (InfraError, bool)> {
    let Some(limit) = session.ready_timeout_secs() else {
        return session.prepare(inputs).map_err(|e| (e, false));
    };
    let waiting_text = match session.project {
        Some(_) => crate::compose_errors::waiting_text,
        None => crate::ready_errors::waiting_text,
    };
    let cancelled = std::cell::Cell::new(false);
    let sink = std::cell::RefCell::new(progress);
    let last_said: std::cell::Cell<Option<u64>> = std::cell::Cell::new(None);
    let tick = |elapsed: Duration| {
        // Standard error only, so that a JSON result on standard output stays what it is: said at the start of the wait,
        // and then every half minute.
        let secs = elapsed.as_secs();
        if last_said
            .get()
            .is_none_or(|t| secs >= t + SAY_WAITING_EVERY_SECS)
        {
            last_said.set(Some(secs));
            eprintln!("{}", waiting_text(secs, limit));
        }
        let keep_going = (*sink.borrow_mut())(Progress {
            steps: 0,
            trials: 0,
            message: waiting_text(elapsed.as_secs(), limit),
            input_id: None,
        });
        cancelled.set(!keep_going);
        keep_going
    };
    session
        .prepare_ticking(inputs, Some(&tick))
        .map_err(|e| (e, cancelled.get()))
}

/// The prepare of a confirmation or a replay: as [`prepare_run`], but a program that is saved at its start can be stopped in its
/// prepare too. `Err(true)` is that stop.
pub(crate) fn prepare_stoppable(
    session: &Session,
    inputs: Inputs,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<crate::prepare::Prepared, (InfraError, bool)> {
    if session.ready_timeout_secs().is_some() {
        return prepare_run(session, inputs, progress);
    }
    let cancelled = std::cell::Cell::new(false);
    let sink = std::cell::RefCell::new(progress);
    let tick = |elapsed: Duration| {
        let keep_going = (*sink.borrow_mut())(Progress {
            steps: 0,
            trials: 0,
            message: format!(
                "getting the virtual machine ready: {} s so far",
                elapsed.as_secs()
            ),
            input_id: None,
        });
        cancelled.set(!keep_going);
        keep_going
    };
    session
        .prepare_ticking(inputs, Some(&tick))
        .map_err(|e| (e, cancelled.get()))
}

/// The input of the run, from the files as they are now.
pub(crate) fn input_now(session: &Session, ready: bool) -> crate::input_id::InputId {
    input_with(session, ready, None)
}

/// As [`input_now`], with the hash of the image when the set-up has just read it back.
fn input_with(
    session: &Session,
    ready: bool,
    image_sha256: Option<String>,
) -> crate::input_id::InputId {
    let context = crate::input_id::Context {
        image_sha256,
        ..crate::input_id::gather_context(session)
    };
    let more = session.project.as_ref().map_or_else(Vec::new, |project| {
        let faults = project.faults.as_ref();
        [
            ("pack_sha256", project.pack_sha256.clone()),
            ("compose_image_sha256", project.base_sha256.clone()),
        ]
        .into_iter()
        // Only with faults, so that they change no other id.
        .chain(faults.map(|f| ("faults", f.settings_text())))
        // And only with one that is switched off: a seed that fails then need not fail for a run that has it on.
        .chain(project.checks.off().map(|off| ("checks_off", off)))
        .collect()
    });
    crate::input_id::compute_all(&session.host, &context, ready, more)
}

/// Why no trial may be started from `prepared`, if none may.
pub(crate) fn unusable_start(
    session: &Session,
    prepared: &crate::prepare::Prepared,
) -> Option<String> {
    if prepared.rdrand_warning != Some(false) {
        let e = InfraError::new(
            crate::error::InfraKind::RdrandUnsupported,
            if prepared.rdrand_warning.is_some() {
                "a program that uses it would differ between trials"
            } else {
                "the prepare's log could not be read"
            },
        );
        return Some(e.to_string());
    }
    // The fence is an absolute branch count, so a limit the guest had already passed on its way to its ready stop ends every trial
    // at once. Said here, before any trial, with what to do.
    limit_used_by_start(&session.host.shape, prepared.record.keys.branch_count)
}

#[allow(clippy::too_many_arguments)]
fn run_loop(
    session: &Session,
    spec: &TargetSpec,
    req: &RunRequest,
    budget: Budget,
    user: Option<&UserRun>,
    timeout_secs: u64,
    started: Instant,
    progress: &mut dyn FnMut(Progress) -> bool,
    seeds: &mut SeedTally,
    asks: &mut AskTally,
    cuts: &mut CutTally,
    saved_point: &mut Option<SavedPoint>,
) -> RunOutcome {
    let mut tally = Tally::default();
    if req.without_faults {
        tally.records = Records::in_no_rate();
    }
    // A branch starts from the machine its first run made ready, so it is made ready under that run's seed.
    let first_seed = req.branch.as_ref().map_or(req.seed, |b| b.run_seed);
    let inputs = match session.inputs_before_the_save(first_seed) {
        Ok(inputs) => inputs,
        Err(e) => return tally.errored(e.to_string(), started),
    };
    let ready = session.ready_timeout_secs().is_some();
    // Before any VM starts: what the run executes is named once, so that two runs of a seed can be told apart.
    let input = input_with(session, ready, user.and_then(UserRun::image_sha256));
    session.say(input.start_line());
    if let Some(user) = user {
        for note in &user.start_notes {
            session.say(note.clone());
        }
    }
    if req.branch.is_none() {
        if let Err(e) = session.start_several() {
            return tally.errored(e.to_string(), started);
        }
    } else if session.seeds_at_once() > 1 {
        session.say("the seeds of a branch run one at a time".to_string());
    }
    let text = "getting the virtual machine ready (this takes minutes when it has to start from the beginning)";
    if let Some(end) = report_set_up(req, started, progress, text, Some(input.short())) {
        return end;
    }
    if ready {
        let note = match session.project {
            Some(_) => SERVICES_ONCE_NOTE,
            None => READY_ONCE_NOTE,
        };
        session.say(note.to_string());
    }
    if let Some(faults) = session.project.as_ref().and_then(|p| p.faults.as_ref()) {
        session.say(faults.note());
    }
    if let Some(note) = session.project.as_ref().and_then(|p| p.checks_note()) {
        session.say(note);
    }
    let store = crate::kept::Store::for_run(session, &input);
    let found = match store.as_ref().map(|s| s.find(session, inputs)).transpose() {
        Ok(found) => found.flatten(),
        Err(e) => return tally.errored(e.to_string(), started),
    };
    let reused = found.is_some();
    // What the prepare of the save was given, so that a replay can make the same one.
    let prepare_seed = if store.is_some() {
        crate::kept::PREPARE_SEED
    } else {
        first_seed
    };
    let made = match found {
        Some((prepared, held)) => Ok((prepared, Some(held))),
        // A save that may be kept does not depend on the seeds this run was asked for.
        None if store.is_some() => {
            prepare_run(session, inputs.with_seed(prepare_seed), progress).map(|p| (p, None))
        }
        None => prepare_run(session, inputs, progress).map(|p| (p, None)),
    };
    let (prepared, held) = match made {
        Ok(p) => p,
        Err((_, true)) if req.mode.is_sweep() => {
            return tally.sweep_end(Vec::new(), started, Some(CANCELLED.to_string()))
        }
        Err((_, true)) => return RunOutcome::error(CANCELLED),
        Err((e, false)) => return tally.errored(e.to_string(), started),
    };
    // The checkpoint is as big as the guest's memory (256 MiB by default), and nothing else removes it.
    // A save that is kept below is moved away first, and then there is nothing here to remove.
    let _checkpoint =
        (!session.keep_all && !reused).then(|| RemoveOnDrop(prepared.record.dir.clone()));
    for line in notice_lines(prepared.image.as_ref()) {
        eprintln!("{line}");
    }
    if let Some(text) = unusable_start(session, &prepared) {
        return tally.errored(text, started);
    }
    // Held until the run ends, so that no other run removes the save meanwhile.
    let (prepared, mut held) = match &store {
        Some(store) if !reused => {
            match store.keep(session, &prepared, &input_now(session, ready)) {
                Ok(Some((kept, held))) => (kept, Some(held)),
                Ok(None) => (prepared, None),
                Err(why) => {
                    session.warn(format!("the save could not be kept for later runs: {why}"));
                    (prepared, None)
                }
            }
        }
        _ => (prepared, held),
    };
    let mut params = bundle_params(user, prepared.image.as_ref());
    if held.is_some() {
        params.push((
            "checkpoint_kept",
            if reused { "reused" } else { "made" }.to_string(),
        ));
    }
    params.push(("input_id", input.id.clone()));
    params.extend(
        input
            .parts
            .iter()
            .map(|(name, value)| (*name, value.clone())),
    );
    params.extend(
        input
            .info
            .iter()
            .map(|(name, value)| (*name, value.clone())),
    );
    params.push((
        crate::way::SAVE_COUNT,
        prepared.record.keys.branch_count.to_string(),
    ));
    params.push((crate::ending::PREPARE_SEED, prepare_seed.to_string()));
    params.push((crate::ending::TRIAL_TIMEOUT, timeout_secs.to_string()));
    if spec.kind.branch_points() {
        *saved_point = Some(SavedPoint {
            input_id: input.id.clone(),
            save_count: prepared.record.keys.branch_count,
            branch: None,
            lines: Vec::new(),
            answer: None,
        });
    }
    let judge = |trial: &TrialRun| {
        judge_for(
            session.project.as_deref(),
            user.is_some(),
            ready,
            trial,
            timeout_secs,
        )
    };
    // A branch: the trial is repeated, checked and saved at the point, and the seeds below start there.
    let mut from_point = None;
    if let Some(request) = &req.branch {
        if !same_input(&request.input_id, &input.id) {
            return tally.errored(
                format!(
                    "the input is not the one of the run to branch from ({} then, {} now): a program, a file, a setting or this build has changed",
                    request.input_id,
                    input.short()
                ),
                started,
            );
        }
        // A point is a count from the save: from a save at another count it would be another moment.
        let save_count = prepared.record.keys.branch_count;
        if request.save_count != save_count {
            return tally.errored(
                format!(
                    "the machine was made ready at another branch count than for the run to branch from ({} then, {save_count} now), so the point would be another moment",
                    request.save_count
                ),
                started,
            );
        }
        let mut say = |message: &str| {
            progress(Progress {
                steps: 0,
                trials: 0,
                message: message.to_string(),
                input_id: None,
            })
        };
        let walk = Walk {
            session,
            prepared: &prepared,
            request,
            judge: &judge,
            is_other_program: false,
            say: &mut say,
        };
        match walk.reach() {
            Ok((Way::Point(reached), saves)) => {
                if let Some(saved) = saved_point.as_mut() {
                    saved.branch = Some(reached.receipt.clone());
                }
                if let Some(ask) = &request.ask {
                    let answer = crate::ask::answer(&reached, ask, &mut say);
                    drop(saves);
                    return match answer {
                        Ok(_) if !prepared.record.unchanged() => tally.errored(
                            "the save of the run was changed while the command ran, so its answer is not used",
                            started,
                        ),
                        Ok(answer) => {
                            if let Some(saved) = saved_point.as_mut() {
                                saved.answer = Some(answer);
                            }
                            RunOutcome::passed(0, 0, started.elapsed().as_millis() as u64)
                        }
                        Err(NoPoint::Cancelled) => {
                            tally.sweep_end(Vec::new(), started, Some(CANCELLED.to_string()))
                        }
                        Err(NoPoint::Because(why)) => {
                            tally.errored(format!("no answer came from the point: {why}"), started)
                        }
                    };
                }
                params.extend(crate::way::params(request, &reached.receipt));
                from_point = Some((reached, saves));
            }
            Ok((Way::Lines(lines), _)) => {
                if let Some(saved) = saved_point.as_mut() {
                    saved.lines = lines;
                }
                return RunOutcome::passed(0, 0, started.elapsed().as_millis() as u64);
            }
            Err(NoPoint::Cancelled) => {
                return tally.sweep_end(Vec::new(), started, Some(CANCELLED.to_string()))
            }
            Err(NoPoint::Because(why)) => {
                let what = match request.ask {
                    Some(_) => "the command was not run",
                    None => "no seed was run from the point",
                };
                return tally.errored(format!("{what}: {why}"), started);
            }
        }
        // The kept save has been restored and judged; what the seeds of a branch do says nothing of it.
        if let Some(held) = &mut held {
            held.judged();
        }
    }
    let mut count = Count {
        session,
        spec,
        req,
        branched: from_point.is_some(),
        user: user.is_some(),
        ready,
        timeout_secs,
        started,
        checkpoint: &prepared.record.hashes,
        params,
        tally,
        failures: Vec::new(),
        streak: InfraStreak::default(),
        seeds,
        asks,
        cuts,
        held,
        trials_started: Instant::now(),
        wall: Duration::from_secs(budget.wall_secs),
    };
    // The seeds of a branch run one at a time.
    let at_once = match &from_point {
        Some(_) => 1,
        None => u64::from(session.seeds_at_once()),
    };
    let start = match &from_point {
        Some((p, _)) => p.start(),
        None => SeedStart {
            session,
            prepared: &prepared,
            look: None,
            limit: None,
        },
    };
    let mut ordinal = 0;
    while ordinal < budget.max_trials {
        if count.time_is_used() {
            break;
        }
        if !count.next_trial(progress) {
            return count.end(Some(CANCELLED.to_string()));
        }
        let seeds: Vec<u64> = (ordinal..budget.max_trials.min(ordinal.saturating_add(at_once)))
            .map(|o| req.seed.wrapping_add(o))
            .collect();
        #[cfg(feature = "fake-vmm")]
        (ordinal..ordinal + seeds.len() as u64).for_each(fake_panic_before);
        let ordinal32 = u32::try_from(ordinal).unwrap_or(u32::MAX);
        ordinal += seeds.len() as u64;
        if let [seed] = seeds[..] {
            let mut began = Instant::now();
            let inputs = match start.inputs(seed) {
                Ok(inputs) => inputs,
                Err(e) => return count.tally.errored(e.to_string(), started),
            };
            let mut cancelled = false;
            let mut ask = |what: Asked| count.asked(what, progress, &mut cancelled);
            let first = session.heard(&mut |t| ask(Asked::StillWanted(t)), || match &from_point {
                Some((p, _)) => p.restore(ordinal32, inputs),
                None if at_once > 1 => session.restore_alone(&prepared, ordinal32, inputs),
                None => session.restore_trial(&prepared, ordinal32, inputs),
            });
            let (trial, second_go) =
                once_more_after_wrong_stop(session, &start, seed, first, &mut ask);
            if let Some(second) = second_go {
                began = second.began;
            }
            let stop = count.one(seed, trial, began, None);
            match stop.or_else(|| cancelled.then(|| Stop::Sweep(CANCELLED.to_string()))) {
                Some(Stop::Now(outcome)) => return *outcome,
                Some(Stop::Sweep(text)) => return count.end(Some(text)),
                None => continue,
            }
        }
        match count_group(&mut count, &start, ordinal32, &seeds, progress) {
            Some(Stop::Now(outcome)) => return *outcome,
            Some(Stop::Sweep(text)) => return count.end(Some(text)),
            None => {}
        }
    }
    count.end(None)
}

/// Why no trial is started after this one.
enum Stop {
    /// The run is over, with this outcome.
    Now(Box<RunOutcome>),
    /// The sweep ends with this error text, and keeps what was counted.
    Sweep(String),
}

/// The trials that ran at once and are not counted yet. The files of those that never are go with it.
struct Uncounted<'a> {
    session: &'a Session,
    runs: std::collections::VecDeque<Result<TrialRun, InfraError>>,
}

impl Drop for Uncounted<'_> {
    fn drop(&mut self) {
        for trial in self.runs.iter().flatten() {
            self.session.clean_trial(trial, false);
        }
    }
}

/// Runs `seeds` at once and counts them in their order, as if they had run one after another. A search ends at the first finding or
/// error, and what the later seeds gave is dropped, because one at a time would not have run them. A sweep counts every seed it has
/// started, whatever ends it. So does a run that was asked to stop.
///
/// A seed that ran out of time beside others and was not run again alone has no answer: it ran for as long as a trial may, and that may
/// be the hang that is looked for. It is counted as inconclusive, so that the run is no pass, and the run names it.
fn count_group(
    count: &mut Count,
    start: &SeedStart,
    first: u32,
    seeds: &[u64],
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Option<Stop> {
    let session = count.session;
    let group_began = Instant::now();
    let all: Result<Vec<Inputs>, InfraError> = seeds.iter().map(|s| start.inputs(*s)).collect();
    let all = match all {
        Ok(all) => all,
        Err(e) => return count.errored(e.to_string()),
    };
    let mut cancelled = false;
    let runs = session.heard(
        &mut |t| count.asked(Asked::StillWanted(t), progress, &mut cancelled),
        || session.restore_group(start.prepared, first, &all),
    );
    let mut left = Uncounted {
        session,
        runs: runs.into(),
    };
    let group_took = group_began.elapsed();
    let mut stop: Option<Stop> = None;
    for (at, seed) in seeds.iter().enumerate() {
        let Some(mut run) = left.runs.pop_front() else {
            break;
        };
        if at > 0 && !count.next_trial(progress) {
            cancelled = true;
        }
        let mut began = Instant::now();
        let before = |took| began.checked_sub(took).unwrap_or(began);
        let mut no_second_go = None;
        match &run {
            Ok(trial) if trial.ended == Ended::Cap && trial.wrong_stop.is_none() => {
                // Its time ran while it shared the host with others, so alone it may well end in time.
                let why = if cancelled || stop.is_some() {
                    Some("the run ended")
                } else if count.time_is_used() {
                    Some("the run's time was used up")
                } else if !count.say_next(progress, ", again alone") {
                    cancelled = true;
                    Some("the run ended")
                } else {
                    None
                };
                if let Some(why) = why {
                    let text = format!(
                        "it ran out of time beside other seeds, and {why} before it could run again alone"
                    );
                    session.say(format!("seed {seed} has no answer: {text}"));
                    began = before(trial.elapsed);
                    no_second_go = Some(text);
                } else {
                    session.clean_trial(trial, false);
                    session.say(format!(
                        "seed {seed} ran out of time beside other seeds; it is run again alone, and only that counts"
                    ));
                    run = session.heard(
                        &mut |t| count.asked(Asked::StillWanted(t), progress, &mut cancelled),
                        || start.again(*seed),
                    );
                }
            }
            Ok(trial) => began = before(trial.elapsed),
            // An error does not say how long its seed took. It is no more than the group did.
            Err(_) => began = before(group_took),
        }
        let mut ask = |what: Asked| match what {
            Asked::OnceMore if stop.is_some() => false,
            what => count.asked(what, progress, &mut cancelled),
        };
        let (run, second_go) =
            once_more_after_wrong_stop(count.session, start, *seed, run, &mut ask);
        if let Some(second) = second_go {
            began = second.began;
        }
        match count.one(*seed, run, began, no_second_go) {
            Some(Stop::Now(outcome)) => return Some(Stop::Now(outcome)),
            // The first reason is the one that would have ended the sweep.
            Some(why) => stop = stop.or(Some(why)),
            None => {}
        }
    }
    let was_cancelled = || Stop::Sweep(CANCELLED.to_string());
    stop.or_else(|| cancelled.then(was_cancelled))
}

/// The judgement of a trial that ran out of time beside others and was not run again alone, for `why`. What its own judgement says of
/// the time-out is kept, because that names a violation marker the program had printed.
fn ran_out_beside_others(why: String, judged: Result<Judged, InfraError>) -> Judged {
    let reason = match judged {
        Ok(Judged {
            verdict: Verdict::Hang(own),
            ..
        }) => format!("{why}; {own}"),
        _ => why,
    };
    Judged {
        verdict: Verdict::Hang(reason),
        exit_code: None,
        signal: None,
        started: true,
    }
}

/// What a run has counted so far, and what it needs to count one more trial.
struct Count<'a> {
    session: &'a Session,
    spec: &'a TargetSpec,
    req: &'a RunRequest,
    /// The seeds start at a chosen moment of an earlier trial.
    branched: bool,
    user: bool,
    ready: bool,
    timeout_secs: u64,
    started: Instant,
    checkpoint: &'a [String; 3],
    params: Vec<(&'static str, String)>,
    tally: Tally,
    /// A sweep goes on after a finding: the first failing seed is the failure, the next ones (up to the summary's limit) are
    /// `more_failures`, each with a bundle of its own.
    failures: Vec<FailureReport>,
    streak: InfraStreak,
    seeds: &'a mut SeedTally,
    asks: &'a mut AskTally,
    cuts: &'a mut CutTally,
    held: Option<crate::kept::InUse<'a>>,
    trials_started: Instant,
    wall: Duration,
}

impl Count<'_> {
    /// Whether the time budget for the trials is used, so that no VM is to be started.
    fn time_is_used(&self) -> bool {
        self.trials_started.elapsed() >= self.wall
    }

    /// Says that the next trial is about to be counted; false when the run was asked to stop.
    fn next_trial(&self, progress: &mut dyn FnMut(Progress) -> bool) -> bool {
        self.say_next(progress, "")
    }

    fn say_next(&self, progress: &mut dyn FnMut(Progress) -> bool, how: &str) -> bool {
        progress(Progress {
            steps: self.tally.trials,
            trials: self.tally.trials,
            message: format!("trial {}{how}", self.tally.trials + 1),
            input_id: None,
        })
    }

    /// Whether a seed whose VM did not stop where it was told to gets its second trial now, or whether the trial that runs is to go
    /// on. The run's time is no reason to end a trial. `cancelled` is set when the run was asked to stop.
    fn asked(
        &self,
        what: Asked,
        progress: &mut dyn FnMut(Progress) -> bool,
        cancelled: &mut bool,
    ) -> bool {
        let how = match what {
            Asked::OnceMore if *cancelled || self.time_is_used() => return false,
            Asked::OnceMore => ", once more".to_string(),
            Asked::StillWanted(elapsed) => so_far(elapsed),
        };
        let goes_on = self.say_next(progress, &how);
        *cancelled |= !goes_on;
        goes_on
    }

    /// The end of the run after its last trial, or for `why`.
    fn end(self, why: Option<String>) -> RunOutcome {
        if self.req.mode.is_sweep() {
            return self.tally.sweep_end(self.failures, self.started, why);
        }
        match why {
            Some(text) => RunOutcome::error(text),
            None => self.tally.finish(self.started),
        }
    }

    fn errored(&self, text: String) -> Option<Stop> {
        Some(Stop::Now(Box::new(self.tally.errored(text, self.started))))
    }

    /// Judges and counts the trial of `seed`, which began at `began`. `Some` when no trial is to be started after it.
    /// `no_second_go` says why a trial that ran out of time beside others was not run again alone: it is inconclusive, whatever its
    /// output says.
    fn one(
        &mut self,
        seed: u64,
        trial: Result<TrialRun, InfraError>,
        began: Instant,
        no_second_go: Option<String>,
    ) -> Option<Stop> {
        let sweep = self.req.mode.is_sweep();
        // An error here is about the host (it is busy, or a VM would not end) and is not held against a kept save.
        let trial = match trial {
            Ok(t) => t,
            Err(e) if sweep => {
                // The seed was started: it is counted as an error of that seed, so the counts add up to the seeds started.
                let text = e.to_string();
                self.tally.log.push(TrialReport::without_events(
                    self.tally.trials,
                    seed,
                    ReportedVerdict::Infra,
                    &text,
                    began.elapsed().as_millis() as u64,
                ));
                self.tally.trials += 1;
                self.tally.hand_over_last(self.req);
                return Some(Stop::Sweep(text));
            }
            Err(e) => return self.errored(e.to_string()),
        };
        let judged = judge_for(
            self.session.project.as_deref(),
            self.user,
            self.ready,
            &trial,
            self.timeout_secs,
        );
        let was_stopped = trial.ended == Ended::Stopped;
        let judged = match no_second_go.or_else(|| was_stopped.then(|| STOPPED.to_string())) {
            Some(why) => Ok(ran_out_beside_others(why, judged)),
            None => judged,
        };
        let judged = match self.branched && !was_stopped {
            // What was printed before the point is the first trial's; a guest that did not take the seed only repeats it.
            true => judged.and_then(|j| took_seed(&trial, seed).map(|()| j)),
            false => judged,
        };
        // A trial that was stopped says nothing of the save.
        let tells_of_save = !self.branched && !was_stopped;
        if let Some(held) = self.held.as_mut().filter(|_| tells_of_save) {
            match &judged {
                Ok(j) if !j.started => held.failed(),
                Ok(j) => match j.verdict {
                    // `Infra` with the program started is a library that it lacks: the save works.
                    Verdict::Pass
                    | Verdict::Violation(_)
                    | Verdict::Deadlock(_)
                    | Verdict::Infra(_) => held.judged(),
                    Verdict::Hang(_) | Verdict::Inconclusive(_) => held.no_answer(j),
                },
                Err(e) => held.errored(e),
            }
        }
        let passed = matches!(
            &judged,
            Ok(Judged {
                verdict: Verdict::Pass,
                ..
            })
        );
        self.session.clean_trial(&trial, !passed);
        let judged = match judged {
            Ok(j) => j,
            // In a sweep a trial the judge could not use (no exit report, say) is an error of that seed, counted apart.
            Err(e) if sweep => Judged {
                verdict: Verdict::Infra(e.to_string()),
                exit_code: None,
                signal: None,
                started: false,
            },
            Err(e) => return self.errored(e.to_string()),
        };
        // The guest starts the test of a Compose project with the seed, so there is nothing that it could fail to pick up.
        if self.ready && self.session.project.is_none() {
            self.seeds.add(&judged, trial.serial.as_ref());
        }
        let project = self.session.project.as_ref();
        let faults = project.and_then(|p| p.faults.as_ref());
        if let (Some(faults), Some(serial)) = (faults, trial.serial.as_ref()) {
            self.asks.add(&judged, faults, serial);
        }
        if let (Some(project), Some(serial)) = (project, trial.serial.as_ref()) {
            self.cuts.add(seed, &judged, project, serial);
        }
        let (kind, reason) = reported(&judged.verdict);
        let evidence = Evidence {
            judged: &judged,
            serial: trial.serial.as_ref(),
            framed: self.user,
            project: self.session.project.as_deref(),
        };
        let row = self.tally.records.row(
            self.tally.trials,
            seed,
            kind,
            &reason,
            began.elapsed().as_millis() as u64,
            &evidence,
        );
        self.tally.log.push(TrialReport {
            behaviour_hash: trial.behaviour.clone(),
            ..row
        });
        self.tally.trials += 1;
        self.tally.hand_over_last(self.req);
        let streak_ends = self.streak.ends_sweep(kind);
        match &judged.verdict {
            Verdict::Hang(_) | Verdict::Inconclusive(_) => self.tally.inconclusive += 1,
            Verdict::Infra(text) if !sweep => return self.errored(text.clone()),
            // In a sweep a host error in one seed is counted as an error and shown apart; three in a row end the sweep.
            Verdict::Infra(text) => {
                if streak_ends {
                    return Some(Stop::Sweep(format!(
                        "{MAX_INFRA_IN_A_ROW} trials in a row failed in the host; the last: {text}"
                    )));
                }
            }
            Verdict::Violation(message) | Verdict::Deadlock(message) => {
                let project = self.session.project.as_deref();
                let mut params = self.params.clone();
                if let Some(end) = Ending::of(&judged, &trial, self.user, project) {
                    params.extend(end.params());
                }
                let of_seed = project.map_or_else(Vec::new, |p| {
                    p.bundle_params(trial.serial.as_ref(), seed, &judged)
                });
                let failed = failure(self.spec, seed, message, self.checkpoint, &params, of_seed);
                // The finding goes to the caller now, before another VM starts: an interrupt or a crash later cannot lose it.
                let kept = keep_finding(self.req, seed, &failed);
                // Those beyond the summary's limit are not in the outcome; their rows are.
                if self.failures.len() < MAX_FIRST_FAILING_SEEDS {
                    self.req.judged_finding(&failed);
                }
                if !sweep {
                    let elapsed = self.started.elapsed().as_millis() as u64;
                    let trials = self.tally.trials;
                    let outcome = RunOutcome::failed(trials, trials, elapsed, failed)
                        .with_inconclusive(self.tally.inconclusive)
                        .with_trial_log(std::mem::take(&mut self.tally.log));
                    return Some(Stop::Now(Box::new(RunOutcome {
                        error: kept.err(),
                        ..outcome
                    })));
                }
                if self.failures.len() < MAX_FIRST_FAILING_SEEDS {
                    self.failures.push(failed);
                }
                if let Err(text) = kept {
                    return Some(Stop::Sweep(text));
                }
            }
            Verdict::Pass => {}
        }
        None
    }
}

#[cfg(test)]
mod streak_tests {
    use super::*;

    #[test]
    fn a_limit_the_guest_had_already_passed_is_said_and_one_above_it_is_not() {
        assert!(limit_already_used(1_000_000_000, 1_000_000_000).is_some());
        assert!(limit_already_used(1_000_000_000, 1_400_000_000)
            .unwrap()
            .contains("1400000000 branches"));
        assert_eq!(limit_already_used(4_000_000_000, 430_000_000), None);
    }

    #[test]
    fn only_a_limit_counted_from_power_on_can_have_been_used_up_by_the_start() {
        let power_on = VmShape::new(256, 1_000_000_000).unwrap();
        assert!(limit_used_by_start(&power_on, 1_400_000_000).is_some());
        let from = power_on.limited_from_checkpoint();
        assert_eq!(limit_used_by_start(&from, 1_400_000_000), None);
        assert_eq!(limit_used_by_start(&from, 20_000_000_000), None);
    }

    #[test]
    fn three_host_errors_in_a_row_end_a_sweep_and_two_do_not() {
        let mut s = InfraStreak::default();
        assert!(!s.ends_sweep(ReportedVerdict::Infra));
        assert!(!s.ends_sweep(ReportedVerdict::Infra));
        assert!(s.ends_sweep(ReportedVerdict::Infra));
    }

    #[test]
    fn any_other_verdict_starts_the_count_again() {
        for other in [
            ReportedVerdict::Pass,
            ReportedVerdict::Violation,
            ReportedVerdict::Inconclusive,
            ReportedVerdict::Unusable,
        ] {
            let mut s = InfraStreak::default();
            assert!(!s.ends_sweep(ReportedVerdict::Infra));
            assert!(!s.ends_sweep(ReportedVerdict::Infra));
            assert!(!s.ends_sweep(other));
            assert!(!s.ends_sweep(ReportedVerdict::Infra));
            assert!(!s.ends_sweep(ReportedVerdict::Infra));
            assert!(s.ends_sweep(ReportedVerdict::Infra));
        }
    }
}
