//! The four checks of one confirmation, each run once and in their order.
use super::pace::{Pace, Stop};
use super::start::{Seen, Start};
use super::{machine_for, Case, Host, NotOpened, NEW_START_HIT, OLDER_BUNDLE};
use crate::ending::{EndState, Ending};
use crate::input_id::{InputId, UNKNOWN};
use crate::run::input_now;
use crate::session::Session;
use hairspring_engine::config::{TargetKind, TargetSpec};
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus, ENVIRONMENT_CHANGED_KEY};
use std::time::{SystemTime, UNIX_EPOCH};

const NOTE_CLEAN: &str = "the fixed build does not fail at this seed; another program goes another way at a seed, so this says nothing about any other seed";
const FLAG_STILL_FAILS: &str = "control failed: the fixed build still fails at this seed";
const NOTHING_TO_COMPARE: &str =
    "not every rerun and replay gave the recorded failure, so there are no ends to compare";
const NO_FINAL_STATE: &str = "the log of a VM did not end with its final state";
const MACHINE: &str =
    "the CPU model and the FreeBSD release are as recorded; the bundle does not say which machine it was";

/// The start that is made afresh, once, and used by every check that needs one.
enum Fresh<'c> {
    NotYet,
    Failed(String),
    Made {
        start: Box<Start<'c>>,
        recorded: bool,
    },
    /// It was used and its files are gone.
    Used {
        recorded: bool,
    },
}

pub(super) struct Checks<'c> {
    case: &'c Case<'c>,
    /// The session before the target's shape and image, for the control's own.
    base: &'c Session,
    reruns: u32,
    fresh: Fresh<'c>,
    /// The end of every run of the seed that gave the recorded failure.
    ends: Vec<Ending>,
}

/// What several runs of a seed came to.
#[derive(Default)]
struct Tally {
    passed: u32,
    failed: u32,
    inconclusive: u32,
    mismatch: Option<String>,
    no_answer: Option<String>,
    stopped: Option<Stop>,
}

fn now_ms() -> i64 {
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
        _ => String::new(),
    }
}

/// Runs `seed` up to `n` times from `start`. `judge` says why an end is not the wanted one.
fn run_seed(
    start: &mut Start,
    seed: u64,
    n: u32,
    called: &str,
    pace: &mut Pace,
    mut judge: impl FnMut(Ending) -> Option<String>,
) -> Tally {
    let mut tally = Tally::default();
    for i in 1..=n {
        tally.stopped = pace.stop();
        if tally.stopped.is_some() {
            break;
        }
        match start.run(seed) {
            Seen::Ended(end) => match judge(end) {
                None => tally.passed += 1,
                Some(why) => {
                    tally.failed += 1;
                    tally.mismatch.get_or_insert(why);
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
    pub(super) fn new(case: &'c Case<'c>, base: &'c Session, reruns: u32) -> Checks<'c> {
        Checks {
            case,
            base,
            reruns,
            fresh: Fresh::NotYet,
            ends: Vec::new(),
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

    fn result(&self, kind: CheckKind, status: CheckStatus, started: i64) -> CheckResult {
        self.result_with(&self.case.input, kind, status, started)
            .with_command(command_of(self.case.spec, self.case.seed))
    }

    pub(super) fn skipped(&self, kind: CheckKind, stop: Stop) -> CheckResult {
        self.result(kind, CheckStatus::Skipped, now_ms())
            .with_detail("skipped", stop.text())
    }

    fn inconclusive(&self, kind: CheckKind, started: i64, why: impl Into<String>) -> CheckResult {
        self.result(kind, CheckStatus::Inconclusive, started)
            .with_detail("inconclusive", why)
    }

    /// Makes the fresh start if there is none yet. `Ok(Err(..))`: it could not be made, which is not tried again.
    fn fresh(&mut self, pace: &mut Pace) -> Result<Result<(&mut Start<'c>, bool), String>, Stop> {
        if matches!(self.fresh, Fresh::NotYet) {
            let made = Start::fresh(&self.case.machine, self.case.prepare_seed, pace)?;
            self.fresh = match made {
                Ok(start) => Fresh::Made {
                    recorded: self.case.is_recorded_start(&start),
                    start: Box::new(start),
                },
                Err(why) => Fresh::Failed(format!("no fresh start could be made: {why}")),
            };
        }
        Ok(match &mut self.fresh {
            Fresh::Made { start, recorded } => Ok((start.as_mut(), *recorded)),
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
        let mut ends = Vec::new();
        let (tally, recorded) = {
            let (start, recorded) = match own.as_mut() {
                Some(start) => (start, true),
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
                match case.recorded.mismatch(&end) {
                    Some(why) => Some(why.to_string()),
                    None => {
                        ends.push(end);
                        None
                    }
                }
            });
            (tally, recorded)
        };
        let done = tally.passed + tally.failed + tally.inconclusive;
        if let (0, Some(stop)) = (done, tally.stopped) {
            return Err(stop);
        }
        self.ends.append(&mut ends);
        let open = case.open_miss(recorded);
        let status = if tally.failed > 0 && open.is_none() {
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
            .with_detail("prepare", if recorded { "same" } else { "differs" });
        if !case.recorded.says_how_it_ended() {
            result = result.with_detail("compared_with", OLDER_BUNDLE);
        }
        if !recorded && tally.passed == n {
            result = result.with_detail("note", NEW_START_HIT);
        }
        if let Some(why) = tally.no_answer {
            result = result.with_detail("inconclusive", format!("the seed gave no answer: {why}"));
        }
        if let Some(why) = tally.mismatch {
            result = result.with_detail("mismatch", why);
            if let Some(open) = open {
                result = result.with_detail("inconclusive", open);
            }
        }
        if let Some(stop) = tally.stopped {
            result = result.with_detail("stopped", stop.text());
        }
        Ok(result)
    }

    pub(super) fn reruns(&mut self, pace: &mut Pace) -> Result<CheckResult, Stop> {
        let own = Start::recorded(self.case);
        self.finding_again(CheckKind::SameSeedRerun, self.reruns, own, pace)
    }

    pub(super) fn replay(&mut self, pace: &mut Pace) -> Result<CheckResult, Stop> {
        let result = self.finding_again(CheckKind::BundleReplay, 1, None, pace);
        // Its files are as large as the guest's memory, and nothing needs them any more.
        if let Fresh::Made { recorded, .. } = self.fresh {
            self.fresh = Fresh::Used { recorded };
        }
        result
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
        let machine = match machine_for(self.base, spec, pace) {
            Ok(machine) => machine,
            Err(NotOpened::Stopped(stop)) => return Err(stop),
            Err(NotOpened::Refused(e)) => {
                return Ok(named(self.inconclusive(kind, started, e.to_string())))
            }
        };
        let input = input_now(&machine.session, machine.ready);
        let mut start = match Start::fresh(&machine, self.case.prepare_seed, pace)? {
            Ok(start) => start,
            Err(why) => return Ok(named(self.inconclusive(kind, started, why))),
        };
        let tally = run_seed(&mut start, seed, self.reruns, "control", pace, |end| {
            end.failed().then(|| FLAG_STILL_FAILS.to_string())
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
        Ok(result)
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
        let new_start = |this: &Checks| {
            this.result(kind, CheckStatus::Fail, started)
                .with_detail("prepare", "differs")
                .with_detail("note", NEW_START_HIT)
        };
        if let Fresh::Made {
            recorded: false, ..
        }
        | Fresh::Used { recorded: false } = self.fresh
        {
            return Ok(new_start(self));
        }
        let mut second_start = false;
        if case.recorded.state.is_none() {
            second_start = true;
            let mut start = match Start::fresh(&case.machine, case.prepare_seed, pace)? {
                Ok(start) => start,
                Err(why) => return Ok(self.inconclusive(kind, started, why)),
            };
            if !case.is_recorded_start(&start) {
                return Ok(new_start(self));
            }
            let seen = start.run(case.seed);
            pace.ran("strict verify");
            match seen {
                Seen::Ended(end) if case.recorded.mismatch(&end).is_none() => self.ends.push(end),
                _ => return Ok(self.inconclusive(kind, started, NOTHING_TO_COMPARE)),
            }
        }
        let recorded = case.recorded.state.iter().map(Some);
        let states: Option<Vec<&EndState>> = recorded
            .chain(self.ends.iter().map(|e| e.state.as_ref()))
            .collect();
        let Some(states) = states else {
            return Ok(self.inconclusive(kind, started, NO_FINAL_STATE));
        };
        let mut differs: Vec<&str> = Vec::new();
        for pair in states.windows(2) {
            for name in pair[0].differs(pair[1]) {
                if !differs.contains(&name) {
                    differs.push(name);
                }
            }
        }
        let status = match (differs.is_empty(), case.host.note()) {
            (true, _) => CheckStatus::Pass,
            (false, None) => CheckStatus::Fail,
            (false, Some(_)) => CheckStatus::Inconclusive,
        };
        let mut devices: Vec<&String> = case.recorded.devices.iter().collect();
        devices.extend(self.ends.iter().filter_map(|e| e.devices.as_ref()));
        devices.sort();
        devices.dedup();
        let mut result = self
            .result(kind, status, started)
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
        if second_start {
            result = result.with_detail("compared_with", "the bundle does not hold how its run ended, so a second fresh start was made and compared");
        }
        if !differs.is_empty() {
            result = result.with_detail("differs", differs.join(", "));
            if let Some(note) = case.host.note() {
                result = result.with_detail("inconclusive", note);
            }
        }
        Ok(result)
    }
}

/// A setting of the machine or of the guest that the control does not share with the target, by name.
fn other_setting(target: &TargetSpec, control: &TargetSpec) -> Option<&'static str> {
    match (&target.kind, &control.kind) {
        (
            TargetKind::Process {
                env: a_env,
                memory_mib: a_memory,
                branch_limit: a_limit,
                ..
            },
            TargetKind::Process {
                env: b_env,
                memory_mib: b_memory,
                branch_limit: b_limit,
                ..
            },
        ) => [
            ("guest environment", a_env != b_env),
            ("memory", a_memory != b_memory),
            ("branch limit", a_limit != b_limit),
            (
                "saved point",
                target.kind.checkpoint_at() != control.kind.checkpoint_at(),
            ),
        ]
        .into_iter()
        .find_map(|(name, differs)| differs.then_some(name)),
        _ => Some("kind"),
    }
}
