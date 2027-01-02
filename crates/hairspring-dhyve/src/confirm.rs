//! Replay and confirmation of a finding of this backend.
//!
//! | check | what runs |
//! |---|---|
//! | `same_seed_rerun` | the seed again, several times, from one save: the finding's own if it was kept, else a fresh one |
//! | `bundle_replay`, and a replay on its own | a prepare from the beginning, never a kept save, and the seed once |
//! | `fixed_control` | the control target from a start of its own, the seed as often as the reruns |
//! | `strict_verify` | nothing more: the ends of the first two are compared with each other and with the bundle |
//! | `needed_faults` | the seed with fewer and fewer of its faults, from the finding's own save or the fresh one |
//!
//! A finding of a branch has a start that no prepare makes: from each start the way to its moment is gone again first and checked as
//! in the branch itself (`branch`). When it is not the recorded way, the seed is not run, and nothing is said of it.
//!
//! What ran is compared with the bundle before the first VM starts (`compare`). When the same input gives a start whose memory is not
//! the recorded one, a seed that still fails is the finding again and one that does not shows nothing: it is another run.
mod checks;
mod compare;
mod needed;
mod pace;
mod start;

use crate::compose_faults::FAULTS_LEFT_OUT;
use crate::compose_judge::Project;
use crate::ending::{damaged, Miss, Recorded, PREPARE_SEED, TRIAL_TIMEOUT};
use crate::input_id::InputId;
use crate::run::{input_now, set_up_target, Machine, NotSetUp, OTHER_DEVICES};
use crate::session::Session;
use crate::vmname::Stamp;
use crate::way::{self, WayBack};
use checks::Checks;
use compare::{host_of, Host};
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Progress, ReplayOptions};
use hairspring_engine::config::TargetSpec;
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus, ConfirmRequest};
use hairspring_engine::report::ReplayOutcome;
use hairspring_engine::EngineError;
use pace::{Pace, Stop};
use start::{Seen, Start};
use std::sync::Arc;
use std::time::Duration;

const NEW_START_HIT: &str =
    "The new start is not the recorded one, and the seed fails the same way from it.";
const NEW_START_MISS: &str = "The new start is not the recorded one, so this seed is another run. This does not show that the finding was wrong or is fixed.";
const START_NOT_KNOWN: &str = "The bundle does not hold the hash of the saved start, so it is not known whether the new start is the recorded one.";
const ONE_SESSION_NAME: &str = "HAIRSPRING_DHYVE_STAMP is set, and with a fixed session name only one start can be made, so the control could not have one of its own; nothing was run. Unset it to use a control";
const NOT_RUN: &str =
    "the seed was not run, because the moment it starts from was not reached as recorded";
const DEVICES_MISS: &str = "The machine's devices were not in the same state after the moment was reached, in this check or in that of the finding's own run, so that the seed does not fail shows nothing.";
const OTHER_FAULTS_NOW: &str = "the faults of this finding are taken from its bundle; this build would draw other faults for its seed, so a new run of the seed is another trial";
const NEEDED_OF_A_BRANCH: &str = "the finding is of a seed that ran from a chosen moment of an earlier trial, and which faults such a finding needs cannot be looked for; nothing was run. It can be confirmed without that";
const LEFT_OUT: &str = "the finding is of a run that left the target's faults out, so it needed none of them; nothing was run";
const OLDER_BUNDLE: &str = "the bundle is from an older build and does not hold how the failure ended, so any failure of the seed counts";

/// How a start compares with the one the finding was found from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartIs {
    Recorded,
    Other,
    /// The bundle does not say.
    NotKnown,
}

impl StartIs {
    fn text(self) -> &'static str {
        match self {
            StartIs::Recorded => "same",
            StartIs::Other => "differs",
            StartIs::NotKnown => "not known",
        }
    }

    /// What to say when the seed failed from it as recorded.
    fn hit_note(self) -> Option<&'static str> {
        match self {
            StartIs::Recorded => None,
            StartIs::Other => Some(NEW_START_HIT),
            StartIs::NotKnown => Some(START_NOT_KNOWN),
        }
    }
}

/// A finding, and its target made ready to run it again.
pub(crate) struct Case<'a> {
    bundle: &'a Bundle,
    spec: &'a TargetSpec,
    machine: Machine,
    input: InputId,
    host: Host,
    recorded: Recorded,
    seed: u64,
    prepare_seed: u64,
    /// For a finding of a branch: how to get to the moment its seed started from.
    way: Option<WayBack>,
}

enum NotOpened {
    Stopped(Stop),
    Refused(EngineError),
}

/// Builds what the target runs, and compares it with what the bundle ran. No VM starts.
fn machine_for(
    session: &Session,
    spec: &TargetSpec,
    bundle: &Bundle,
    pace: &mut Pace,
) -> Result<Machine, NotOpened> {
    // A finding of a run without the target's faults did not need them, and is looked for without them.
    let without_faults = bundle.params.contains_key(FAULTS_LEFT_OUT);
    set_up_target(session, spec, without_faults, &mut |text| {
        pace.next(text).is_ok()
    })
    .map_err(|e| match e {
        NotSetUp::Kind(e) => NotOpened::Refused(e),
        NotSetUp::Stopped => NotOpened::Stopped(pace.stop().unwrap_or(Stop::Cancelled)),
        NotSetUp::Failed(text) => NotOpened::Refused(EngineError::Backend(text)),
    })
}

/// What the prepare of the finding was given. A bundle of an older build does not say: the prepare of a save that was kept never
/// had a seed of the run, and any other had the run's first seed, which is the finding's own unless a sweep had gone past it.
fn prepare_seed_of(bundle: &Bundle) -> u64 {
    let number = |name: &str| bundle.params.get(name).and_then(|v| v.parse().ok());
    number(PREPARE_SEED).unwrap_or(if bundle.params.contains_key("checkpoint_kept") {
        crate::kept::PREPARE_SEED
    } else {
        bundle.seed
    })
}

/// The seeds of the finding's trial, first to last.
fn seeds_of(bundle: &Bundle, way: Option<&WayBack>) -> Vec<u64> {
    let before = way.into_iter().flat_map(WayBack::seeds);
    before.chain([bundle.seed]).collect()
}

/// `machine` with the faults that `bundle` holds, if its target has faults.
fn with_faults_of(
    machine: Machine,
    bundle: &Bundle,
    way: Option<&WayBack>,
) -> Result<Machine, String> {
    let Some(project) = machine.session.project.clone() else {
        return Ok(machine);
    };
    let Some(faults) = project.faults.clone() else {
        return Ok(machine);
    };
    let faults = faults.given_by(bundle, &seeds_of(bundle, way), way.is_some())?;
    let project = Project {
        faults: Some(faults),
        ..(*project).clone()
    };
    Ok(Machine {
        session: Session {
            project: Some(Arc::new(project)),
            ..machine.session
        },
        ..machine
    })
}

impl<'a> Case<'a> {
    fn open(
        session: &Session,
        spec: &'a TargetSpec,
        bundle: &'a Bundle,
        allow_environment_change: bool,
        pace: &mut Pace,
    ) -> Result<Case<'a>, NotOpened> {
        if let Some(why) = damaged(bundle) {
            let text = format!("{why}; nothing was run");
            return Err(NotOpened::Refused(EngineError::InvalidRequest(text)));
        }
        // The recorded limit, so that a seed is not cut sooner than it was: where it is not allowed, nothing is run.
        let recorded_secs: Option<u64> = bundle
            .params
            .get(TRIAL_TIMEOUT)
            .and_then(|v| v.parse().ok());
        session
            .host
            .allows_trials_of(recorded_secs.unwrap_or(0), "the finding was made with")
            .map_err(|why| NotOpened::Refused(EngineError::Backend(why)))?;
        let way =
            way::of(bundle).map_err(|why| NotOpened::Refused(EngineError::InvalidRequest(why)))?;
        let machine = machine_for(session, spec, bundle, pace)?;
        // A module that is not there or cannot be told has a reason of its own, and is no change to go on in spite of.
        machine
            .session
            .spawner(&Stamp::from_counter(1))
            .vmm_identity()
            .map_err(|e| {
                NotOpened::Refused(EngineError::Backend(format!("{e}; nothing was run")))
            })?;
        let input = input_now(&machine.session, machine.ready);
        let host = host_of(bundle, &input, allow_environment_change).map_err(NotOpened::Refused)?;
        let machine = with_faults_of(machine, bundle, way.as_ref()).map_err(|what| {
            let text = format!("the bundle is damaged: {what}; nothing was run");
            NotOpened::Refused(EngineError::InvalidRequest(text))
        })?;
        let timeout_secs = recorded_secs.unwrap_or(machine.timeout_secs).max(1);
        machine.session.say(input.start_line());
        Ok(Case {
            bundle,
            spec,
            machine: Machine {
                session: machine
                    .session
                    .with_trial_cap(Duration::from_secs(timeout_secs)),
                timeout_secs,
                ..machine
            },
            input,
            host,
            recorded: Recorded::of(bundle),
            seed: bundle.seed,
            prepare_seed: prepare_seed_of(bundle),
            way,
        })
    }

    /// Said when this build would draw other faults than the finding had.
    fn faults_note(&self) -> Option<&'static str> {
        let faults = self.machine.session.project.as_ref()?.faults.as_ref()?;
        faults.would_draw_others().then_some(OTHER_FAULTS_NOW)
    }

    /// Compares the memory of `start` with that of the save the finding was found from.
    fn start_is(&self, start: &Start) -> StartIs {
        let hashes = self.bundle.params.get("checkpoint_sha256");
        match hashes.and_then(|hashes| hashes.split(',').next()) {
            None | Some("") => StartIs::NotKnown,
            Some(memory) if memory == start.memory() => StartIs::Recorded,
            Some(_) => StartIs::Other,
        }
    }

    /// What to say when the seed was not run from `start` for `why`.
    fn not_run(&self, start: &Start, why: &str) -> String {
        let more = self.open_miss(self.start_is(start), false);
        let more = more.map_or(String::new(), |more| format!(". {more}"));
        format!("{NOT_RUN}: {why}{more}")
    }

    /// Why a seed that does not fail from a start shows nothing, if it shows nothing.
    /// `other_devices`: the devices differed when the moment of a branch was reached.
    fn open_miss(&self, start: StartIs, other_devices: bool) -> Option<String> {
        let start = match start {
            StartIs::Recorded => None,
            StartIs::Other => Some(NEW_START_MISS.to_string()),
            StartIs::NotKnown => Some(format!(
                "{START_NOT_KNOWN} A seed that does not fail shows nothing then."
            )),
        };
        let had_others = self.way.as_ref().is_some_and(|w| w.had_other_devices);
        let devices = (other_devices || had_others).then(|| DEVICES_MISS.to_string());
        let all: Vec<String> = [start, devices, self.host.note()]
            .into_iter()
            .flatten()
            .collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// The kinds of check `req` asks for, in the order they run.
fn asked(control: Option<&TargetSpec>, req: &ConfirmRequest) -> Vec<CheckKind> {
    let mut kinds = vec![CheckKind::SameSeedRerun, CheckKind::BundleReplay];
    if control.is_some() {
        kinds.push(CheckKind::FixedControl);
    }
    if req.strict_verify {
        kinds.push(CheckKind::StrictVerify);
    }
    if req.needed_faults.is_some() {
        kinds.push(CheckKind::NeededFaults);
    }
    kinds
}

fn skipped(kind: CheckKind, stop: Stop) -> CheckResult {
    CheckResult::new(kind, CheckStatus::Skipped).with_detail("skipped", stop.text())
}

pub(crate) fn confirm(
    session: &Session,
    spec: &TargetSpec,
    control: Option<&TargetSpec>,
    bundle: &Bundle,
    req: &ConfirmRequest,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<Vec<CheckResult>, EngineError> {
    if control.is_some_and(|c| c.kind.backend_id() != crate::BACKEND_ID) {
        return Err(EngineError::InvalidRequest(
            "the control target runs on another backend, so it is not a control".to_string(),
        ));
    }
    if control.is_some() && session.host.session_stamp.is_some() {
        return Err(EngineError::InvalidRequest(ONE_SESSION_NAME.to_string()));
    }
    if req.needed_faults.is_some() && bundle.params.contains_key(FAULTS_LEFT_OUT) {
        return Err(EngineError::InvalidRequest(LEFT_OUT.to_string()));
    }
    // Its faults are of several seeds, and some of them were over before the moment: fewer of them would lead to another moment.
    if req.needed_faults.is_some() && matches!(crate::way::of(bundle), Ok(Some(_))) {
        return Err(EngineError::InvalidRequest(NEEDED_OF_A_BRANCH.to_string()));
    }
    let mut pace = Pace::new(Some(req.wall()), progress);
    let kinds = asked(control, req);
    let case = match Case::open(
        session,
        spec,
        bundle,
        req.allow_environment_change,
        &mut pace,
    ) {
        Ok(case) => case,
        Err(NotOpened::Refused(e)) => return Err(e),
        Err(NotOpened::Stopped(stop)) => {
            return Ok(kinds.into_iter().map(|k| skipped(k, stop)).collect())
        }
    };
    let mut checks = Checks::new(&case, session, req.reruns, req.needed_faults.is_some());
    let results = kinds.into_iter().map(|kind| {
        if let Some(stop) = pace.stop() {
            return checks.skipped(kind, stop);
        }
        let done = match (kind, control) {
            (CheckKind::NeededFaults, _) => {
                checks.needed_faults(req.needed_faults.unwrap_or_default(), &mut pace)
            }
            (CheckKind::SameSeedRerun, _) => checks.reruns(&mut pace),
            (CheckKind::BundleReplay, _) => checks.replay(&mut pace),
            (CheckKind::FixedControl, Some(control)) => checks.control(control, &mut pace),
            _ => checks.strict_verify(&mut pace),
        };
        done.unwrap_or_else(|stop| checks.skipped(kind, stop))
    });
    Ok(results.map(CheckResult::bounded).collect())
}

/// Replays `bundle` once from a prepare of its own.
pub(crate) fn replay(
    session: &Session,
    spec: &TargetSpec,
    bundle: &Bundle,
    options: ReplayOptions,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<ReplayOutcome, EngineError> {
    let cancelled = |stop: Stop| EngineError::Backend(stop.text().to_string());
    let mut pace = Pace::new(None, progress);
    let allow = options.allow_environment_change;
    let case = Case::open(session, spec, bundle, allow, &mut pace).map_err(|e| match e {
        NotOpened::Refused(e) => e,
        NotOpened::Stopped(stop) => cancelled(stop),
    })?;
    let mut start = Start::fresh(&case.machine, case.prepare_seed, &mut pace)
        .map_err(cancelled)?
        .map_err(EngineError::Backend)?;
    let start_is = case.start_is(&start);
    let mut warnings: Vec<String> = Vec::new();
    warnings.extend(case.host.note());
    if !case.recorded.says_how_it_ended() {
        warnings.push(OLDER_BUNDLE.to_string());
    }
    warnings.extend(case.faults_note().map(String::from));
    if let Err(why) = start.go_on(&case, &mut pace).map_err(cancelled)? {
        return Ok(ReplayOutcome::new(false, Vec::new())
            .with_inconclusive(why)
            .with_environment_changed(matches!(case.host, Host::Changed(_)))
            .with_warnings(warnings));
    }
    if start.has_other_devices() {
        warnings.push(OTHER_DEVICES.to_string());
    }
    let ran = start.run(case.seed, &mut pace);
    warnings.extend(ran.second_go);
    let outcome = match ran.seen {
        Seen::Stopped(stop) => return Err(cancelled(stop)),
        Seen::NoAnswer(why) => ReplayOutcome::new(false, Vec::new())
            .with_inconclusive(format!("the seed gave no answer: {why}")),
        Seen::Ended(end) => match case.recorded.mismatch(&end) {
            None => {
                warnings.extend(start_is.hit_note().map(String::from));
                ReplayOutcome::new(true, Vec::new())
            }
            Some(miss) => {
                let missed = ReplayOutcome::new(false, Vec::new());
                let missed = match case.open_miss(start_is, start.has_other_devices()) {
                    Some(open) => missed.with_inconclusive(open),
                    None => missed,
                };
                match miss {
                    Miss::NoFailure => missed,
                    Miss::Other(how) => missed.with_other_failure(how),
                }
            }
        },
    };
    Ok(outcome
        .with_environment_changed(matches!(case.host, Host::Changed(_)))
        .with_warnings(warnings))
}
