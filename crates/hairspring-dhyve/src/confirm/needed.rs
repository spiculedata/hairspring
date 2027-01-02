//! Which of its faults a finding needs (experimental): the finding's seed again and again from one save, each time with fewer of them.
//! Every step is a real run. What it shows holds for this trial of this seed: a fault that is left is one that this failure did not
//! come without, which is not to say that it is the cause.
use super::checks::{now_ms, with_second_goes, Checks};
use super::pace::{Pace, Stop};
use super::start::{Ran, Seen, Start};
use super::{Case, StartIs};
use crate::compose_faults::FaultPlan;
use crate::ending::Ending;
use hairspring_core::faults::{reduce, Reduction, Schedule, Tried};
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus, MAX_DETAIL_VALUE_CHARS};

const KIND: CheckKind = CheckKind::NeededFaults;
const SMALLEST: &str = "in this trial the seed failed in the same way with these faults alone, and it did not when any one of them was left out. This does not show that they are its cause, and another seed may fail without them";
const WITHOUT_ANY: &str = "the seed failed in the same way without these faults too, in this trial. This does not show what the cause is";
const AT_MOST: &str = "the seed failed in the same way with these faults alone. Not every one of them was shown to be needed, so some of them may not be";
const NOT_AGAIN: &str =
    "the seed did not fail in the same way with all its faults, so nothing can be said about fewer";
const NO_FAULTS: &str = "this seed has no faults";
/// How much of the list of faults a check can hold is less than how long a list can be; the numbers are always whole.
const WORDS_CHARS: usize = MAX_DETAIL_VALUE_CHARS;

/// What the runs came to, beside which faults they had.
#[derive(Default)]
struct Steps {
    /// The failure as it came with all faults.
    first: Option<Ending>,
    answers: u32,
    without_answer: u32,
    others: u32,
    other: Option<String>,
    no_answer: Option<String>,
    second_go: Option<String>,
    second_goes: u32,
    stopped: Option<Stop>,
}

impl Steps {
    /// Counts one run, and says what it is for the search. `is_finding` is asked of the first failure only: a later one is compared
    /// with that, because with fewer faults a number in its text may be another one.
    fn take(&mut self, ran: Ran, is_finding: impl FnOnce(&Ending) -> Option<String>) -> Tried {
        if let Some(why) = ran.second_go {
            self.second_goes += 1;
            self.second_go.get_or_insert(why);
        }
        let end = match ran.seen {
            Seen::Ended(end) => end,
            Seen::Stopped(stop) => {
                self.stopped = Some(stop);
                return Tried::Stop;
            }
            Seen::NoAnswer(why) => {
                self.without_answer += 1;
                self.no_answer.get_or_insert(why);
                return Tried::NoAnswer;
            }
        };
        self.answers += 1;
        if !end.failed() {
            return Tried::Passes;
        }
        let other = match &self.first {
            Some(first) => end.unlike_but_for_numbers(first),
            None => is_finding(&end),
        };
        match other {
            None => {
                self.first.get_or_insert(end);
                Tried::Fails
            }
            Some(how) => {
                self.others += 1;
                self.other.get_or_insert(how);
                Tried::Passes
            }
        }
    }
}

fn numbers(schedule: &Schedule) -> String {
    let numbers = schedule.faults().iter().map(|f| f.number.to_string());
    match numbers.collect::<Vec<_>>().join(", ") {
        none if none.is_empty() => "none".to_string(),
        some => some,
    }
}

/// The faults in words, as many as there is room for.
fn words(plan: &FaultPlan, schedule: &Schedule) -> String {
    let mut text = String::new();
    for fault in schedule.faults() {
        let next = format!("fault {}: {}", fault.number, plan.line_of(fault));
        let more = if text.is_empty() { "" } else { "; " };
        if text.chars().count() + next.chars().count() > WORDS_CHARS - 20 {
            return format!("{text}{more}and more");
        }
        text = format!("{text}{more}{next}");
    }
    text
}

/// The plan of the target and the faults of the finding's seed, of which there is at least one.
fn faults_of<'a>(case: &'a Case) -> Result<(&'a FaultPlan, Schedule), String> {
    let project = case.machine.session.project.as_ref();
    let plan = project.and_then(|p| p.faults.as_ref()).ok_or(NO_FAULTS)?;
    let whole = plan.schedule(case.seed).map_err(|e| e.to_string())?;
    if whole.faults().is_empty() {
        return Err(NO_FAULTS.to_string());
    }
    Ok((plan, whole))
}

impl<'c> Checks<'c> {
    /// Looks for the smallest set of the seed's faults with which it still fails, in at most `most` runs.
    pub(super) fn needed_faults(
        &mut self,
        most: u32,
        pace: &mut Pace,
    ) -> Result<CheckResult, Stop> {
        let started = now_ms();
        let case = self.case;
        let (plan, whole) = match faults_of(case) {
            Ok(found) => found,
            Err(why) => return Ok(self.inconclusive(KIND, started, why)),
        };
        let mut own = Start::recorded(case);
        let mut steps = Steps::default();
        let (found, is) = {
            let (start, is) = match own.as_mut() {
                Some(start) => (start, StartIs::Recorded),
                None => match self.fresh(pace)? {
                    Ok(found) => found,
                    Err(why) => return Ok(self.inconclusive(KIND, started, why)),
                },
            };
            let mut runs = 0;
            let found = reduce(&whole, most as usize, |fewer| {
                steps.stopped = pace.stop();
                if steps.stopped.is_some() {
                    return Tried::Stop;
                }
                runs += 1;
                let ran = start.run_with(case.seed, Some(plan.with_only(fewer)), pace);
                let recorded = |end: &Ending| case.recorded.mismatch(end).map(|m| m.text());
                let tried = steps.take(ran, recorded);
                if steps.stopped.is_none() {
                    pace.ran(&format!("needed faults {runs} of at most {most}"));
                }
                tried
            });
            (found, is)
        };
        self.drop_fresh();
        if let (Reduction::NotKnown, 0, Some(stop)) =
            (&found, steps.answers + steps.without_answer, steps.stopped)
        {
            return Err(stop);
        }
        let mut result = self.told(started, plan, &whole, &found, is);
        if let Some(note) = case.faults_note() {
            result = result.with_detail("faults_of_bundle", note);
        }
        Ok(with_steps(result, steps, most))
    }

    fn told(
        &self,
        started: i64,
        plan: &FaultPlan,
        whole: &Schedule,
        found: &Reduction,
        is: StartIs,
    ) -> CheckResult {
        let unclear = CheckStatus::Inconclusive;
        let (status, shows, left) = match found {
            Reduction::NotKnown => (unclear, None, None),
            Reduction::DidNotFail => {
                let open = self.case.open_miss(is, false);
                let why = open.map_or(NOT_AGAIN.to_string(), |open| format!("{NOT_AGAIN}. {open}"));
                let result = self.inconclusive(KIND, started, why);
                return result.with_detail("prepare", is.text());
            }
            Reduction::FailsWithout { .. } => (
                CheckStatus::Pass,
                Some(WITHOUT_ANY),
                Some(whole.without_faults()),
            ),
            Reduction::Needs {
                schedule, complete, ..
            } => match complete {
                true => (CheckStatus::Pass, Some(SMALLEST), Some(schedule.clone())),
                false => (unclear, Some(AT_MOST), Some(schedule.clone())),
            },
        };
        let mut result = self
            .result(KIND, status, started)
            .with_detail("prepare", is.text());
        if let Some(shows) = shows {
            result = result.with_detail("shows", shows);
        }
        let Some(left) = left else {
            return result;
        };
        if !left.faults().is_empty() {
            result = result.with_detail("faults", words(plan, &left));
        }
        result
            .with_detail("faults_left", numbers(&left))
            .with_detail("faults_of_seed", numbers(whole))
    }
}

/// The counts and what is to be said of the runs themselves. `passed` is the number of runs that gave an answer.
fn with_steps(result: CheckResult, steps: Steps, most: u32) -> CheckResult {
    let runs = steps.answers + steps.without_answer;
    let mut result = result
        .with_counts(steps.answers, 0, steps.without_answer)
        .with_detail("runs", format!("{runs} of at most {most}"));
    if let Some(how) = steps.other {
        let often = format!("{} of the runs failed in another way, which does not count as this failure; the first: {how}", steps.others);
        result = result.with_detail("failed_otherwise", often);
    }
    if let Some(why) = steps.no_answer {
        let why = format!("{} of the runs gave no answer: {why}", steps.without_answer);
        result = result.with_detail("no_answer", why);
    }
    if let Some(stop) = steps.stopped {
        result = result.with_detail("stopped", stop.text());
    } else if result.status == CheckStatus::Inconclusive && runs >= most {
        result = result.with_detail("stopped", "the limit on runs was reached");
    }
    with_second_goes(result, steps.second_go, steps.second_goes)
}
