//! `run` for the trial shape: one prepare, then one restore for each seed, each judged by the engine's ladder. An
//! infrastructure failure ends the run with an error and is never counted as a finding. Replay, bundles that can be
//! replayed, branching and sweeps are not part of this stage.
//!
//! A target with a `rootfs` runs a user's program: the image built from its tree replaces the guest image, and each trial
//! is judged from the program's framed output. A target with none runs the program built into the guest image.
use crate::compose_judge::Project;
use crate::error::InfraError;
use crate::fwcfg::{Inputs, GUEST_JOB};
use crate::image_info::{notice_lines, GuestImage};
use crate::judge::{judge_trial, Judged};
use crate::ready_seed::SeedTally;
use crate::session::Session;
use crate::shape::{LimitFrom, VmShape};
use crate::trial::TrialRun;
use crate::trial_record::{with_properties, Evidence, Records};
use crate::user_judge::{judge_user_trial, judge_user_trial_as};
use crate::user_run::{set_up, set_up_compose, Program, UserRun};
use crate::BACKEND_ID;
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Progress, RunRequest};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::no_answer::NoAnswer;
use hairspring_engine::report::{FailureReport, RunOutcome, RunStatus};
use hairspring_engine::sweep::{assemble, assemble_error, SweepEnd, MAX_FIRST_FAILING_SEEDS};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::verdict::Verdict;
use hairspring_engine::EngineError;
use std::time::{Duration, Instant};

/// The longest a trial may run until a log write rate has been measured on a host.
pub const MAX_TRIAL_SECS: u64 = hairspring_engine::config::DHYVE_MAX_TRIAL_SECS;
const BUILD: &str = concat!("dhyve-", env!("CARGO_PKG_VERSION"));
const CANCELLED: &str = "cancelled";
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
struct RemoveOnDrop(std::path::PathBuf);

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
    /// The run's end when no trial was a finding. Trials that were all inconclusive, or none, tested nothing and are an
    /// error, never a pass.
    fn finish(self, started: Instant) -> RunOutcome {
        let elapsed = started.elapsed().as_millis() as u64;
        let nothing = match (self.trials, self.inconclusive) {
            (0, _) => Some("no trial was judged; nothing was tested".to_string()),
            (n, i) if n == i => Some(format!(
                "all {n} trials were inconclusive (timed out, or their output could not be used); nothing was tested"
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

fn reported(verdict: &Verdict) -> (ReportedVerdict, String) {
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

fn judge_for(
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
fn set_up_target(
    session: &Session,
    kind: &TargetKind,
    ready: bool,
) -> Result<Option<UserRun>, InfraError> {
    match kind {
        TargetKind::Compose { pack, .. } => set_up_compose(session, pack).map(Some),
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

/// Runs `budget.max_trials` trials, or until the wall budget or (in search mode) the first finding. The wall clock starts
/// when the prepare has finished: a prepare takes minutes, and a budget of a minute is for the trials.
pub(crate) fn run_trials(
    session: &Session,
    spec: &TargetSpec,
    req: &RunRequest,
    budget: Budget,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<RunOutcome, EngineError> {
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
        return Err(EngineError::BackendUnavailable(
            spec.kind.name().to_string(),
        ));
    };
    let timeout_secs = trial_timeout_secs
        .unwrap_or(MAX_TRIAL_SECS)
        .min(MAX_TRIAL_SECS);
    let started = Instant::now();
    // The shape is the target's, checked again here; every limit and wait that depends on the memory follows from it.
    let shape = match VmShape::of_target(*memory_mib, *branch_limit) {
        Ok(shape) => shape,
        Err(e) => return Ok(Tally::default().errored(e, started)),
    };
    let ready = spec.kind.checkpoint_at() == CheckpointAt::Ready;
    let has_no_files = matches!(&spec.kind, TargetKind::Process { rootfs: None, .. });
    if ready && has_no_files {
        let text = "`checkpoint_at = \"ready\"` needs `rootfs`, the program's own root filesystem";
        return Ok(Tally::default().errored(text, started));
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
        if let Some(end) = report_set_up(req, started, progress, text, None) {
            return Ok(end);
        }
    }
    let user = match set_up_target(session, &spec.kind, ready) {
        Ok(user) => user,
        Err(e) => return Ok(Tally::default().errored(e.to_string(), started)),
    };
    let base = user.as_ref().map_or(session, |u| &u.session);
    let session = base.with_trial_cap(Duration::from_secs(timeout_secs));
    Ok(run_prepared(
        &session,
        spec,
        req,
        budget,
        user.as_ref(),
        timeout_secs,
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
    );
    let outcome = with_properties(outcome);
    // Beside the result, whatever it is: a finding stays a finding, and the warning says what a pass would not have shown.
    let notices = user.map_or(&[][..], |u| &u.notices);
    match seeds.warning() {
        Some(text) => {
            session.warn(text.clone());
            outcome.with_warnings(vec![text])
        }
        None if outcome.failure.is_some() && !notices.is_empty() => {
            let texts = notices_beside(notices);
            texts.iter().for_each(|text| session.warn(text.clone()));
            outcome.with_warnings(texts)
        }
        None => outcome,
    }
}

/// Said once at the start of a run saved at `ready`: what every seed has in common.
const SERVICES_ONCE_NOTE: &str = "the services start once, and that start is the same for every seed; each seed goes on from the save that is made when all of them are ready.";
const READY_ONCE_NOTE: &str = "checkpoint_at = \"ready\": the program's start-up runs once and is the same for every seed; each seed starts after it said `ready`.";

/// How often a long wait for `ready` says that it is still waiting.
const SAY_WAITING_EVERY_SECS: u64 = 30;

/// The prepare of a run. A program that is saved once it says `ready` can take minutes to get there, so the run says now and
/// then that it is waiting, and a stop asked for meanwhile ends the prepare. `Err(true)` is that stop.
fn prepare_run(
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

/// The input of the run, from the files as they are now.
fn input_now(session: &Session, ready: bool) -> crate::input_id::InputId {
    let more = session.project.as_ref().map_or_else(Vec::new, |project| {
        vec![
            ("pack_sha256", project.pack_sha256.clone()),
            ("compose_image_sha256", project.base_sha256.clone()),
        ]
    });
    crate::input_id::compute_all(
        &session.host,
        &crate::input_id::gather_context(session),
        ready,
        more,
    )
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
) -> RunOutcome {
    let mut tally = Tally::default();
    let inputs = Inputs::new(req.seed, GUEST_JOB);
    let ready = session.ready_timeout_secs().is_some();
    // Before any VM starts: what the run executes is named once, so that two runs of a seed can be told apart.
    let input = input_now(session, ready);
    session.say(input.start_line());
    if let Some(user) = user {
        for note in &user.start_notes {
            session.say(note.clone());
        }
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
    let store = crate::kept::Store::for_run(session, &input);
    let found = match store.as_ref().map(|s| s.find(session, inputs)).transpose() {
        Ok(found) => found.flatten(),
        Err(e) => return tally.errored(e.to_string(), started),
    };
    let reused = found.is_some();
    let made = match found {
        Some((prepared, held)) => Ok((prepared, Some(held))),
        // A save that may be kept does not depend on the seeds this run was asked for.
        None if store.is_some() => prepare_run(
            session,
            inputs.with_seed(crate::kept::PREPARE_SEED),
            progress,
        )
        .map(|p| (p, None)),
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
    if prepared.rdrand_warning != Some(false) {
        let e = InfraError::new(
            crate::error::InfraKind::RdrandUnsupported,
            if prepared.rdrand_warning.is_some() {
                "a program that uses it would differ between trials"
            } else {
                "the prepare's log could not be read"
            },
        );
        return tally.errored(e.to_string(), started);
    }
    // The fence is an absolute branch count, so a limit the guest had already passed on its way to its ready stop ends every trial
    // at once. Said here, before any trial, with what to do.
    if let Some(text) = limit_used_by_start(&session.host.shape, prepared.record.keys.branch_count)
    {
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
        "checkpoint_branch_count",
        prepared.record.keys.branch_count.to_string(),
    ));
    let wall = Duration::from_secs(budget.wall_secs);
    let trials_started = Instant::now();
    let sweep = req.mode.is_sweep();
    // A sweep goes on after a finding: the first failing seed is the failure, the next ones (up to the summary's limit) are
    // `more_failures`, each with a bundle of its own.
    let mut failures: Vec<FailureReport> = Vec::new();
    let mut streak = InfraStreak::default();
    for ordinal in 0..budget.max_trials {
        if trials_started.elapsed() >= wall {
            break;
        }
        let keep_going = progress(Progress {
            steps: tally.trials,
            trials: tally.trials,
            message: format!("trial {}", tally.trials + 1),
            input_id: None,
        });
        if !keep_going {
            return if sweep {
                tally.sweep_end(failures, started, Some(CANCELLED.to_string()))
            } else {
                RunOutcome::error(CANCELLED)
            };
        }
        let seed = req.seed.wrapping_add(ordinal);
        #[cfg(feature = "fake-vmm")]
        fake_panic_before(ordinal);
        let ordinal32 = u32::try_from(ordinal).unwrap_or(u32::MAX);
        let trial_started = Instant::now();
        // An error here is about the host (it is busy, or a VM would not end) and is not held against a kept save.
        let trial = match session.restore_trial(&prepared, ordinal32, inputs.with_seed(seed)) {
            Ok(t) => t,
            Err(e) if sweep => {
                // The seed was started: it is counted as an error of that seed, so the counts add up to the seeds started.
                let text = e.to_string();
                tally.log.push(TrialReport::without_events(
                    tally.trials,
                    seed,
                    ReportedVerdict::Infra,
                    &text,
                    trial_started.elapsed().as_millis() as u64,
                ));
                tally.trials += 1;
                return tally.sweep_end(failures, started, Some(text));
            }
            Err(e) => return tally.errored(e.to_string(), started),
        };
        let judged = judge_for(
            session.project.as_deref(),
            user.is_some(),
            ready,
            &trial,
            timeout_secs,
        );
        if let Some(held) = &mut held {
            match &judged {
                Ok(j) if !j.started => held.failed(),
                Ok(j) => match j.verdict {
                    // `Infra` with the program started is a library that it lacks: the save works.
                    Verdict::Pass
                    | Verdict::Violation(_)
                    | Verdict::Deadlock(_)
                    | Verdict::Infra(_) => held.judged(),
                    Verdict::Hang(_) | Verdict::Inconclusive(_) => held.undecided(),
                },
                Err(_) => held.failed(),
            }
        }
        let passed = matches!(
            &judged,
            Ok(Judged {
                verdict: Verdict::Pass,
                ..
            })
        );
        session.clean_trial(&trial, !passed);
        let judged = match judged {
            Ok(j) => j,
            // In a sweep a trial the judge could not use (no exit report, say) is an error of that seed, counted apart.
            Err(e) if sweep => Judged {
                verdict: Verdict::Infra(e.to_string()),
                exit_code: None,
                signal: None,
                started: false,
            },
            Err(e) => return tally.errored(e.to_string(), started),
        };
        // The guest starts the test of a Compose project with the seed, so there is nothing that it could fail to pick up.
        if ready && session.project.is_none() {
            seeds.add(&judged, trial.serial.as_ref());
        }
        let (kind, reason) = reported(&judged.verdict);
        let elapsed_ms = trial_started.elapsed().as_millis() as u64;
        let evidence = Evidence {
            judged: &judged,
            serial: trial.serial.as_ref(),
            framed: user.is_some(),
            project: session.project.as_deref(),
        };
        tally.log.push(
            tally
                .records
                .row(tally.trials, seed, kind, &reason, elapsed_ms, &evidence),
        );
        tally.trials += 1;
        let streak_ends = streak.ends_sweep(kind);
        match &judged.verdict {
            Verdict::Hang(_) | Verdict::Inconclusive(_) => tally.inconclusive += 1,
            Verdict::Infra(text) if !sweep => return tally.errored(text.clone(), started),
            // In a sweep a host error in one seed is counted as an error and shown apart; three in a row end the sweep.
            Verdict::Infra(text) => {
                if streak_ends {
                    return tally.sweep_end(
                        failures,
                        started,
                        Some(format!(
                            "{MAX_INFRA_IN_A_ROW} trials in a row failed in the host; the last: {text}"
                        )),
                    );
                }
            }
            Verdict::Violation(message) | Verdict::Deadlock(message) => {
                let project = session.project.as_ref();
                let of_seed = project.map_or_else(Vec::new, |p| {
                    p.bundle_params(trial.serial.as_ref(), &judged)
                });
                let failed = failure(
                    spec,
                    seed,
                    message,
                    &prepared.record.hashes,
                    &params,
                    of_seed,
                );
                // The finding goes to the caller now, before another VM starts: an interrupt or a crash later cannot lose it.
                let kept = keep_finding(req, seed, &failed);
                if !sweep {
                    let elapsed = started.elapsed().as_millis() as u64;
                    let outcome = RunOutcome::failed(tally.trials, tally.trials, elapsed, failed)
                        .with_inconclusive(tally.inconclusive)
                        .with_trial_log(tally.log);
                    return RunOutcome {
                        error: kept.err(),
                        ..outcome
                    };
                }
                if failures.len() < MAX_FIRST_FAILING_SEEDS {
                    failures.push(failed);
                }
                if let Err(text) = kept {
                    return tally.sweep_end(failures, started, Some(text));
                }
            }
            Verdict::Pass => {}
        }
    }
    if sweep {
        return tally.sweep_end(failures, started, None);
    }
    tally.finish(started)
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
