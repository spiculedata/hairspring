//! The checks of one confirmation, each run once and in their order. The needed faults are in `needed`.
use super::pace::{Pace, Stop};
use super::start::{Ran, Seen, Start};
use super::{
    machine_for, seeds_of, with_faults_of, Case, Host, NotOpened, StartIs, NEW_START_HIT,
    OLDER_BUNDLE, START_NOT_KNOWN,
};
use crate::ending::{EndState, Ending, Miss};
use crate::input_id::{InputId, UNKNOWN};
use crate::run::{input_now, Machine, OTHER_DEVICES};
use crate::session::Session;
use crate::way::WayBack;
use hairspring_core::faults::Schedule;
use hairspring_engine::branch::{BranchStep, PointAt};
use hairspring_engine::config::{TargetKind, TargetSpec};
use hairspring_engine::confirm::{
    CheckKind, CheckResult, CheckStatus, ENVIRONMENT_CHANGED_KEY, OTHER_FAILURE_KEY,
};
use std::time::{SystemTime, UNIX_EPOCH};

const NOTE_CLEAN: &str = "the fixed build does not fail at this seed; another program goes another way at a seed, so this says nothing about any other seed";
const FLAG_STILL_FAILS: &str = "control failed: the fixed build still fails at this seed";
const NOTHING_TO_COMPARE: &str =
    "not every rerun and replay gave the recorded failure, so there are no ends to compare";
const DID_NOT_FAIL: &str = "the seed did not fail";
const SAME_PROGRAM: &str = "the control is the same program as the target: its guest image is the same, so it is not a control; nothing was run for it";
const SAME_BUT_CWD: &str = "the control is the same program as the target with another `cwd`, so it is not a control; nothing was run for it. If `cwd` decides which build runs, name that build by its full path in `command`";
const OTHER_FAULTS: &str = "this seed has other faults in the control than in the target, because its services or networks are not the same ones, so it is not a control; nothing was run for it";
/// Said of a check whose way to the moment of a branch ended with other devices.
const POINT_DEVICES: &str = "point_devices";
const NO_CONTROL_POINT: &str =
    "the control did not get to the moment that the seed starts from, so it says nothing";
const SEED_NOT_TAKEN: &str = "the control never picked up its seed after it said `ready`, so that it does not fail says nothing";
/// Why a seed of the check had a second go (the first time), and how many had one.
const SECOND_GO: &str = "second_go";
const SECOND_GOES: &str = "second_goes";
const NO_FINAL_STATE: &str = "the log of a VM did not end with its final state";
const MACHINE: &str =
    "the CPU model and the FreeBSD release are as recorded; the bundle does not say which machine it was";

/// The start that is made afresh, once, and used by every check that needs one.
enum Fresh<'c> {
    NotYet,
    Failed(String),
    Made {
        start: Box<Start<'c>>,
        is: StartIs,
    },
    /// It was used and its files are gone.
    Used {
        is: StartIs,
    },
}

pub(super) struct Checks<'c> {
    pub(super) case: &'c Case<'c>,
    /// The session before the target's shape and image, for the control's own.
    base: &'c Session,
    reruns: u32,
    fresh: Fresh<'c>,
    /// The fresh start may be needed once more after the replay: the finding's own save can be gone by then.
    keeps_fresh: bool,
    /// The end of every run of the seed that gave the recorded failure.
    ends: Vec<Ending>,
    /// The devices differed when the moment of a branch was reached from a start of the target.
    has_other_devices: bool,
}

/// What several runs of a seed came to.
#[derive(Default)]
struct Tally {
    passed: u32,
    failed: u32,
    inconclusive: u32,
    /// Why the first run that was counted as failed was.
    mismatch: Option<String>,
    /// How the seed failed when it failed in another way than it should have. Counted as inconclusive.
    other_failure: Option<String>,
    no_answer: Option<String>,
    second_go: Option<String>,
    second_goes: u32,
    stopped: Option<Stop>,
}

/// States in the record of a check that runs of the seed had a second go, and why the first of them had.
pub(super) fn with_second_goes(
    result: CheckResult,
    why: Option<String>,
    number: u32,
) -> CheckResult {
    match why {
        Some(why) => result
            .with_detail(SECOND_GO, why)
            .with_detail(SECOND_GOES, number.to_string()),
        None => result,
    }
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The host's facts that the engine has a field for. The other parts of the input are in the bundle, and the id covers them all.
fn host_facts(input: &InputId) -> Vec<(String, String)> {
    [
        ("cpu_model", "host.cpu_model"),
        ("os_release", "host.kernel_release"),
    ]
    .into_iter()
    .filter_map(|(ours, field)| {
        let (_, value) = input.info.iter().find(|(name, _)| *name == ours)?;
        (value != UNKNOWN).then(|| (field.to_string(), value.clone()))
    })
    .collect()
}

/// A hash as the store takes it, without the `0x` of the VM's log.
fn bare(hash: &str) -> &str {
    hash.trim_start_matches("0x")
}

/// The record of what was run. Not a line to paste.
fn command_of(spec: &TargetSpec, seed: u64) -> String {
    match &spec.kind {
        TargetKind::Process { command, .. } => {
            format!("dhyve restore, seed {seed}: {}", command.join(" "))
        }
        TargetKind::Compose { pack, .. } => {
            format!("dhyve restore, seed {seed}: the Compose project in {pack}")
        }
        _ => String::new(),
    }
}

/// What one end of the seed counts as.
enum Judged {
    Passed,
    Failed(String),
    OtherFailure(String),
    NoAnswer(String),
}

/// Runs `seed` up to `n` times from `start`.
fn run_seed(
    start: &mut Start,
    seed: u64,
    n: u32,
    called: &str,
    pace: &mut Pace,
    mut judge: impl FnMut(Ending) -> Judged,
) -> Tally {
    let mut tally = Tally::default();
    for i in 1..=n {
        tally.stopped = pace.stop();
        if tally.stopped.is_some() {
            break;
        }
        let Ran { seen, second_go } = start.run(seed, pace);
        if let Some(why) = second_go {
            tally.second_goes += 1;
            tally.second_go.get_or_insert(why);
        }
        match seen {
            Seen::Stopped(stop) => {
                tally.stopped = Some(stop);
                break;
            }
            Seen::Ended(end) => match judge(end) {
                Judged::Passed => tally.passed += 1,
                Judged::Failed(why) => {
                    tally.failed += 1;
                    tally.mismatch.get_or_insert(why);
                }
                Judged::OtherFailure(how) => {
                    tally.inconclusive += 1;
                    tally.other_failure.get_or_insert(how);
                }
                Judged::NoAnswer(why) => {
                    tally.inconclusive += 1;
                    tally.no_answer.get_or_insert(why);
                }
            },
            Seen::NoAnswer(why) => {
                tally.inconclusive += 1;
                tally.no_answer.get_or_insert(why);
            }
        }
        pace.ran(&format!("{called} {i}/{n}"));
    }
    tally
}

impl<'c> Checks<'c> {
    pub(super) fn new(
        case: &'c Case<'c>,
        base: &'c Session,
        reruns: u32,
        keeps_fresh: bool,
    ) -> Checks<'c> {
        Checks {
            case,
            base,
            reruns,
            fresh: Fresh::NotYet,
            keeps_fresh,
            ends: Vec::new(),
            has_other_devices: false,
        }
    }

    fn result_with(
        &self,
        input: &InputId,
        kind: CheckKind,
        status: CheckStatus,
        started: i64,
    ) -> CheckResult {
        let result = CheckResult::new(kind, status)
            .with_environment_fields(host_facts(input))
            .with_detail("input_id", input.id.clone())
            .with_detail(ENVIRONMENT_CHANGED_KEY, self.case.host.changed_text())
            .with_times(started, now_ms());
        match &self.case.host {
            Host::Same => result.with_detail("machine", MACHINE),
            host => result.with_detail("host", host.note().unwrap_or_default()),
        }
    }

    pub(super) fn result(&self, kind: CheckKind, status: CheckStatus, started: i64) -> CheckResult {
        self.result_with(&self.case.input, kind, status, started)
            .with_command(command_of(self.case.spec, self.case.seed))
    }

    pub(super) fn skipped(&self, kind: CheckKind, stop: Stop) -> CheckResult {
        self.result(kind, CheckStatus::Skipped, now_ms())
            .with_detail("skipped", stop.text())
    }

    pub(super) fn inconclusive(
        &self,
        kind: CheckKind,
        started: i64,
        why: impl Into<String>,
    ) -> CheckResult {
        self.result(kind, CheckStatus::Inconclusive, started)
            .with_detail("inconclusive", why)
    }

    /// Makes the fresh start if there is none yet. `Ok(Err(..))`: it could not be made, which is not tried again.
    pub(super) fn fresh(
        &mut self,
        pace: &mut Pace,
    ) -> Result<Result<(&mut Start<'c>, StartIs), String>, Stop> {
        if matches!(self.fresh, Fresh::NotYet) {
            let made = Start::fresh(&self.case.machine, self.case.prepare_seed, pace)?;
            self.fresh = match made {
                Ok(mut start) => match start.go_on(self.case, pace)? {
                    Ok(()) => Fresh::Made {
                        is: self.case.start_is(&start),
                        start: Box::new(start),
                    },
                    Err(why) => Fresh::Failed(why),
                },
                Err(why) => Fresh::Failed(format!("no fresh start could be made: {why}")),
            };
        }
        Ok(match &mut self.fresh {
            Fresh::Made { start, is } => Ok((start.as_mut(), *is)),
            Fresh::Failed(why) => Err(why.clone()),
            Fresh::NotYet | Fresh::Used { .. } => Err("there is no fresh start".to_string()),
        })
    }

    /// Runs the finding's seed `n` times from `start` and says whether it is the finding again.
    fn finding_again(
        &mut self,
        kind: CheckKind,
        n: u32,
        own: Option<Start<'c>>,
        pace: &mut Pace,
    ) -> Result<CheckResult, Stop> {
        let started = now_ms();
        let case = self.case;
        let mut own = own;
        let save = if own.is_some() { "recorded" } else { "fresh" };
        if let Some(start) = own.as_mut() {
            if let Err(why) = start.go_on(case, pace)? {
                let result = self.inconclusive(kind, started, why);
                return Ok(result.with_detail("save", save));
            }
        }
        let mut ends = Vec::new();
        // An older bundle does not say how its run ended, so the runs are compared with the first of them.
        let mut first = self.ends.first().cloned();
        let compared_with_first = !case.recorded.says_how_it_ended();
        let (tally, is, other_devices) = {
            let (start, is) = match own.as_mut() {
                Some(start) => (start, StartIs::Recorded),
                None => match self.fresh(pace)? {
                    Ok(found) => found,
                    Err(why) => return Ok(self.inconclusive(kind, started, why)),
                },
            };
            let called = if kind == CheckKind::SameSeedRerun {
                "rerun"
            } else {
                "replay"
            };
            let tally = run_seed(start, case.seed, n, called, pace, |end| {
                let missed = case.recorded.mismatch(&end).or_else(|| {
                    let first = first.as_ref().filter(|_| compared_with_first)?;
                    end.unlike(first)
                });
                if end.failed() {
                    first.get_or_insert_with(|| end.clone());
                }
                match missed {
                    Some(Miss::NoFailure) => Judged::Failed(DID_NOT_FAIL.to_string()),
                    Some(Miss::Other(how)) => Judged::OtherFailure(how),
                    None => {
                        ends.push(end);
                        Judged::Passed
                    }
                }
            });
            (tally, is, start.has_other_devices())
        };
        let done = tally.passed + tally.failed + tally.inconclusive;
        if let (0, Some(stop)) = (done, tally.stopped) {
            return Err(stop);
        }
        self.ends.append(&mut ends);
        self.has_other_devices |= other_devices;
        let open = case.open_miss(is, other_devices);
        // A run that failed in another way outranks one that did not fail: the seed is not fixed.
        let is_a_miss = tally.failed > 0 && tally.other_failure.is_none();
        let status = if is_a_miss && open.is_none() {
            CheckStatus::Fail
        } else if done < n || tally.failed + tally.inconclusive > 0 {
            CheckStatus::Inconclusive
        } else {
            CheckStatus::Pass
        };
        let mut result = self
            .result(kind, status, started)
            .with_counts(tally.passed, tally.failed, tally.inconclusive)
            .with_detail("save", save)
            .with_detail("prepare", is.text());
        if let Some(way) = &case.way {
            let text = format!("gone again and checked: {}", way.text());
            result = result.with_detail("point", text);
        }
        if other_devices {
            result = result.with_detail(POINT_DEVICES, OTHER_DEVICES);
        }
        if let Some(note) = case.faults_note() {
            result = result.with_detail("faults", note);
        }
        if !case.recorded.says_how_it_ended() {
            result = result.with_detail("compared_with", OLDER_BUNDLE);
        }
        if let Some(note) = is.hit_note().filter(|_| tally.passed == n) {
            result = result.with_detail("note", note);
        }
        if let Some(why) = tally.no_answer {
            result = result.with_detail("inconclusive", format!("the seed gave no answer: {why}"));
        }
        if tally.mismatch.is_some() || tally.other_failure.is_some() {
            if let Some(open) = open {
                result = result.with_detail("inconclusive", open);
            }
        }
        if let Some(why) = tally.mismatch {
            result = result.with_detail("mismatch", why);
        }
        if let Some(how) = tally.other_failure {
            result = result.with_detail(OTHER_FAILURE_KEY, how);
        }
        if let Some(stop) = tally.stopped {
            result = result.with_detail("stopped", stop.text());
        }
        Ok(with_second_goes(result, tally.second_go, tally.second_goes))
    }

    pub(super) fn reruns(&mut self, pace: &mut Pace) -> Result<CheckResult, Stop> {
        let own = Start::recorded(self.case);
        self.finding_again(CheckKind::SameSeedRerun, self.reruns, own, pace)
    }

    pub(super) fn replay(&mut self, pace: &mut Pace) -> Result<CheckResult, Stop> {
        let result = self.finding_again(CheckKind::BundleReplay, 1, None, pace);
        if !self.keeps_fresh {
            self.drop_fresh();
        }
        result
    }

    /// Removes the files of the fresh start, which are as large as the guest's memory, when nothing needs them any more.
    pub(super) fn drop_fresh(&mut self) {
        if let Fresh::Made { is, .. } = self.fresh {
            self.fresh = Fresh::Used { is };
        }
    }

    pub(super) fn control(
        &mut self,
        spec: &TargetSpec,
        pace: &mut Pace,
    ) -> Result<CheckResult, Stop> {
        let started = now_ms();
        let kind = CheckKind::FixedControl;
        let seed = self.case.seed;
        let named = |result: CheckResult| {
            result
                .with_command(command_of(spec, seed))
                .with_detail("control_target", spec.name.clone())
        };
        if let Some(what) = other_setting(self.case.spec, spec) {
            let why =
                format!("the control's {what} differs from the target's, so it is not a control");
            return Ok(named(self.inconclusive(kind, started, why)));
        }
        let machine = match machine_for(self.base, spec, self.case.bundle, pace) {
            Ok(machine) => machine,
            Err(NotOpened::Stopped(stop)) => return Err(stop),
            Err(NotOpened::Refused(e)) => {
                return Ok(named(self.inconclusive(kind, started, e.to_string())))
            }
        };
        let input = input_now(&machine.session, machine.ready);
        if same_program(&input, &self.case.input) {
            return Ok(named(self.inconclusive(kind, started, SAME_PROGRAM)));
        }
        // The image holds `cwd`, so the control's is built once more with the target's to see whether that is all that differs.
        if let Some(moved) = with_cwd_of(self.case.spec, spec) {
            match machine_for(self.base, &moved, self.case.bundle, pace) {
                Ok(moved) => {
                    let moved = input_now(&moved.session, moved.ready);
                    if same_program(&moved, &self.case.input) {
                        return Ok(named(self.inconclusive(kind, started, SAME_BUT_CWD)));
                    }
                }
                Err(NotOpened::Stopped(stop)) => return Err(stop),
                Err(NotOpened::Refused(e)) => {
                    return Ok(named(self.inconclusive(kind, started, e.to_string())))
                }
            }
        }
        let way = self.case.way.as_ref();
        let seeds = seeds_of(self.case.bundle, way);
        let is_other = |s: &u64| faults_of(&machine, *s) != faults_of(&self.case.machine, *s);
        if seeds.iter().any(is_other) {
            return Ok(named(self.inconclusive(kind, started, OTHER_FAULTS)));
        }
        let machine = match with_faults_of(machine, self.case.bundle, way) {
            Ok(machine) => machine,
            Err(_) => return Ok(named(self.inconclusive(kind, started, OTHER_FAULTS))),
        };
        let mut start = match Start::fresh(&machine, self.case.prepare_seed, pace)? {
            Ok(start) => start,
            Err(why) => return Ok(named(self.inconclusive(kind, started, why))),
        };
        let mut point = None;
        if let Some(way) = way {
            match start.go(way, true, pace)? {
                Ok(counts) => point = Some(control_point(way, &counts)),
                Err(why) => {
                    let why = format!("{NO_CONTROL_POINT}: {why}");
                    return Ok(named(self.inconclusive(kind, started, why)));
                }
            }
        }
        let tally = run_seed(&mut start, seed, self.reruns, "control", pace, |end| {
            if end.failed() {
                Judged::Failed(FLAG_STILL_FAILS.to_string())
            } else if machine.ready && end.seed_taken != Some(true) {
                Judged::NoAnswer(SEED_NOT_TAKEN.to_string())
            } else {
                Judged::Passed
            }
        });
        let done = tally.passed + tally.failed + tally.inconclusive;
        if let (0, Some(stop)) = (done, tally.stopped) {
            return Err(stop);
        }
        let status = if tally.failed > 0 {
            CheckStatus::Fail
        } else if done < self.reruns || tally.inconclusive > 0 {
            CheckStatus::Inconclusive
        } else {
            CheckStatus::Pass
        };
        let mut result = named(self.result_with(&input, kind, status, started)).with_counts(
            tally.passed,
            tally.failed,
            tally.inconclusive,
        );
        if let Some(point) = point {
            result = result.with_detail("point", point);
        }
        if start.has_other_devices() {
            result = result.with_detail(POINT_DEVICES, OTHER_DEVICES);
        }
        if status == CheckStatus::Pass {
            result = result.with_detail("note", NOTE_CLEAN);
        }
        if let Some(flag) = tally.mismatch {
            result = result.with_detail("flag", flag);
        }
        if let Some(why) = tally.no_answer {
            result = result.with_detail(
                "inconclusive",
                format!("the control gave no answer, so it says nothing: {why}"),
            );
        }
        if let Some(stop) = tally.stopped {
            result = result.with_detail("stopped", stop.text());
        }
        Ok(with_second_goes(result, tally.second_go, tally.second_goes))
    }

    /// Compares the ends of the runs above with each other and with the bundle. Only a bundle that does not hold its own end needs one
    /// more start.
    pub(super) fn strict_verify(&mut self, pace: &mut Pace) -> Result<CheckResult, Stop> {
        let started = now_ms();
        let kind = CheckKind::StrictVerify;
        let case = self.case;
        if self.ends.len() as u64 != u64::from(self.reruns) + 1 {
            return Ok(self.inconclusive(kind, started, NOTHING_TO_COMPARE));
        }
        let not_the_start = |this: &Checks, is: StartIs| match is {
            StartIs::Recorded => None,
            StartIs::Other => Some(
                this.result(kind, CheckStatus::Fail, started)
                    .with_counts(0, 1, 0)
                    .with_detail("prepare", is.text())
                    .with_detail("note", NEW_START_HIT),
            ),
            StartIs::NotKnown => Some(
                this.inconclusive(kind, started, START_NOT_KNOWN)
                    .with_detail("prepare", is.text()),
            ),
        };
        if let Fresh::Made { is, .. } | Fresh::Used { is } = self.fresh {
            if let Some(result) = not_the_start(self, is) {
                return Ok(result);
            }
        }
        let mut second_start = false;
        let mut second_go = None;
        if case.recorded.state.is_none() {
            second_start = true;
            let mut start = match Start::fresh(&case.machine, case.prepare_seed, pace)? {
                Ok(start) => start,
                Err(why) => return Ok(self.inconclusive(kind, started, why)),
            };
            if let Some(result) = not_the_start(self, case.start_is(&start)) {
                return Ok(result);
            }
            if let Err(why) = start.go_on(case, pace)? {
                return Ok(self.inconclusive(kind, started, why));
            }
            self.has_other_devices |= start.has_other_devices();
            let ran = start.run(case.seed, pace);
            second_go = ran.second_go;
            pace.ran("strict verify");
            match ran.seen {
                Seen::Stopped(stop) => return Err(stop),
                Seen::Ended(end)
                    if case.recorded.mismatch(&end).is_none()
                        && end.unlike(&self.ends[0]).is_none() =>
                {
                    self.ends.push(end)
                }
                _ => {
                    let result = self.inconclusive(kind, started, NOTHING_TO_COMPARE);
                    return Ok(with_second_goes(result, second_go, 1));
                }
            }
        }
        let recorded = case.recorded.state.iter().map(Some);
        let states: Option<Vec<&EndState>> = recorded
            .chain(self.ends.iter().map(|e| e.state.as_ref()))
            .collect();
        let Some(states) = states else {
            let result = self.inconclusive(kind, started, NO_FINAL_STATE);
            return Ok(with_second_goes(result, second_go, 1));
        };
        let mut differs: Vec<&str> = Vec::new();
        for pair in states.windows(2) {
            for name in pair[0].differs(pair[1]) {
                if !differs.contains(&name) {
                    differs.push(name);
                }
            }
        }
        let (status, passed, failed) = match (differs.is_empty(), case.host.note()) {
            (true, _) => (CheckStatus::Pass, 1, 0),
            (false, None) => (CheckStatus::Fail, 0, 1),
            (false, Some(_)) => (CheckStatus::Inconclusive, 0, 0),
        };
        let mut devices: Vec<&String> = case.recorded.devices.iter().collect();
        devices.extend(self.ends.iter().filter_map(|e| e.devices.as_ref()));
        devices.sort();
        devices.dedup();
        let mut result = self
            .result(kind, status, started)
            .with_counts(passed, failed, 0)
            .with_detail(
                "compared",
                format!(
                    "{} ends of the seed{}: registers, memory, branches and output",
                    states.len(),
                    if case.recorded.state.is_some() {
                        ", the recorded one among them"
                    } else {
                        ""
                    }
                ),
            )
            .with_detail(
                "devices",
                if devices.len() > 1 {
                    "differ (noted, not judged)"
                } else {
                    "the same"
                },
            )
            .with_artefact(bare(&states[0].regs))
            .with_artefact(bare(&states[0].mem));
        if self.has_other_devices {
            result = result.with_detail(POINT_DEVICES, OTHER_DEVICES);
        }
        if second_start {
            result = result.with_detail("compared_with", "the bundle does not hold how its run ended, so a second fresh start was made and compared");
        }
        if !differs.is_empty() {
            result = result.with_detail("differs", differs.join(", "));
            if let Some(note) = case.host.note() {
                result = result.with_detail("inconclusive", note);
            }
        }
        Ok(with_second_goes(result, second_go, 1))
    }
}

/// Which moment of its own trial the control's seed started from.
fn control_point(way: &WayBack, counts: &[u64]) -> String {
    let by_line = |s: &BranchStep| matches!(s.at, PointAt::AfterLine { .. });
    let how = if way.request.steps.iter().all(by_line) {
        "right after its own output line with the same text"
    } else {
        "a moment named by its branch count, and at the same count another program is at another moment of its work, so a clean result says less"
    };
    format!("the control's own trial of the same seed, {how}; branches there: {counts:?}")
}

/// The faults that `machine` itself draws for `seed`, whatever the bundle holds.
fn faults_of(machine: &Machine, seed: u64) -> Option<Schedule> {
    let faults = machine.session.project.as_ref()?.faults.as_ref()?;
    faults.drawn(seed).ok()
}

/// Whether two inputs run the same program. The guest image decides it: the packs of two Compose projects can differ in what is only for
/// the reader, such as their notices, and then the ids differ and the images do not.
fn same_program(a: &InputId, b: &InputId) -> bool {
    let image = |id: &InputId| {
        let part = id.parts.iter().find(|(name, _)| *name == "image_sha256");
        part.map(|(_, sha)| sha.clone())
            .filter(|sha| sha != UNKNOWN)
    };
    a.id == b.id || image(a).is_some_and(|sha| image(b) == Some(sha))
}

/// The control with the target's `cwd`, if it has another.
fn with_cwd_of(target: &TargetSpec, control: &TargetSpec) -> Option<TargetSpec> {
    let TargetKind::Process { cwd: theirs, .. } = &target.kind else {
        return None;
    };
    let mut moved = control.clone();
    match &mut moved.kind {
        TargetKind::Process { cwd, .. } if cwd != theirs => cwd.clone_from(theirs),
        _ => return None,
    }
    Some(moved)
}

/// A setting of the machine or of the guest that the control does not share with the target, by name.
fn other_setting(target: &TargetSpec, control: &TargetSpec) -> Option<&'static str> {
    if target.kind.name() != control.kind.name() {
        return Some("kind");
    }
    let (Some(a), Some(b)) = (
        shared_settings(&target.kind),
        shared_settings(&control.kind),
    ) else {
        return Some("kind");
    };
    a.into_iter()
        .zip(b)
        .find_map(|(a, b)| (a != b).then_some(a.0))
}

/// The settings a control must share with the target, each with its name and value. The pattern names every field and has no `..`, so a
/// new setting does not compile until it is either compared here or put with those that may differ.
fn shared_settings(kind: &TargetKind) -> Option<Vec<(&'static str, String)>> {
    match kind {
        TargetKind::Process {
            env,
            memory_mib,
            branch_limit,
            checkpoint_at,
            branch_points,
            // Another backend is refused before this.
            backend: _,
            // The program, which is what a fixed build changes.
            command: _,
            rootfs: _,
            // A fixed build may live in another directory. The same program with only another one is refused by `Checks::control`.
            cwd: _,
            // A time that is used up is no answer, never a pass.
            trial_timeout_secs: _,
            ready_timeout_secs: _,
            // Not used by this backend; a config that gives one any other value than its default is refused.
            hermit_args: _,
            scheduler: _,
            hang_is_violation: _,
            parallelism: _,
            pass_env: _,
        } => Some(vec![
            ("guest environment", format!("{env:?}")),
            ("memory", format!("{memory_mib:?}")),
            ("branch limit", format!("{branch_limit:?}")),
            (
                "saved point",
                format!("{:?}", checkpoint_at.unwrap_or_default()),
            ),
            ("`branch_points` setting", branch_points.to_string()),
        ]),
        TargetKind::Compose {
            memory_mib,
            branch_limit,
            branch_points,
            // Another backend is refused before this.
            backend: _,
            // The project, which is what a fixed build changes.
            pack: _,
            // A time that is used up is no answer, never a pass.
            trial_timeout_secs: _,
            ready_timeout_secs: _,
            faults,
            checks,
        } => Some(vec![
            ("memory", format!("{memory_mib:?}")),
            ("branch limit", format!("{branch_limit:?}")),
            ("`branch_points` setting", branch_points.to_string()),
            ("set of faults", format!("{faults:?}")),
            ("set of checks", format!("{checks:?}")),
        ]),
        TargetKind::Sim { .. } | TargetKind::Wasm { .. } => None,
    }
}
