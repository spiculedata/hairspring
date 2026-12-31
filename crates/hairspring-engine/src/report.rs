use crate::coverage::SeedCoverage;
use crate::no_answer::NoAnswer;
use crate::sweep::SweepSummary;
use crate::trial_log::{one_line_marked, TrialReport, CUT_MARK, MAX_REASON_CHARS};
use hairspring_props::{PropertyStat, RunSummary};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Passed,
    Failed,
    Error,
    /// A sweep found no failure, but not every seed was answered: a seed gave no answer (it hit its own limit, its output
    /// could not be used, or the host failed), or a range the caller named was not finished. It is not a pass.
    Inconclusive,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Passed => "passed",
            RunStatus::Failed => "failed",
            RunStatus::Error => "error",
            RunStatus::Inconclusive => "inconclusive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub index: usize,
    pub action_id: String,
    pub label: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureReport {
    pub target: String,
    pub backend: String,
    pub message: String,
    pub original_len: usize,
    pub shrunk_len: usize,
    pub steps: Vec<Step>,
    /// Encoded `hairspring-core` bundle (see `Bundle::encode`).
    pub bundle: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunOutcome {
    pub status: RunStatus,
    pub steps_executed: u64,
    pub trials: u64,
    /// Trials that ended in a timeout and were neither a pass nor a finding. Absent in older stored runs.
    #[serde(default)]
    pub inconclusive: u64,
    /// Distinct schedules the trials ran, when the backend can tell; 0 means unknown. Absent in older stored runs.
    #[serde(default)]
    pub distinct_schedules: u64,
    /// Work done across all trials (for Hermit: guest syscalls, including scheduler spins such as `sched_yield`); 0 means
    /// unknown. Absent in older stored runs.
    #[serde(default)]
    pub work: u64,
    pub elapsed_ms: u64,
    pub failure: Option<FailureReport>,
    /// A sweep's further failures: one for each later seed at which a property failed for the first time, in seed
    /// order, so that every property's first failing seed has a report of its own. `failure` is the lowest failing seed
    /// and is not repeated here. Empty for every run but a sweep that saw properties first fail at different seeds,
    /// and then left out of the serialised outcome; absent in older stored runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_failures: Vec<FailureReport>,
    pub error: Option<String>,
    /// True when the run ended because its first failure stopped it, so its trial count was decided by the outcome and
    /// no property of it has a rate. Absent in older stored runs.
    #[serde(default)]
    pub stopped_at_first_failure: bool,
    /// Per-property statistics from the guest event protocol, sorted by id. Empty when the guest reported no
    /// properties, and absent in older stored runs. Not yet persisted by the store (issues #7 and #11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertyStat>,
    /// Run-wide counts behind `properties` (degraded, perturbing and report-missing trials). `None` without events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property_run: Option<RunSummary>,
    /// One record per judged trial, for the store. Never serialised with the outcome: a worker sends these in batches
    /// of their own, and the server checks them against its own fold, not against anything in the outcome.
    #[serde(skip)]
    pub trial_log: Vec<TrialReport>,
    /// How many trial records the worker says it sent. The server compares it with the rows it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trials_reported: Option<u64>,
    /// How every trial of a sweep ended. `None` for a run that stops at its first failure, which has no rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<SweepSummary>,
    /// True for a sweep that was stopped before its trial budget without reaching a limit the server can verify. Its
    /// counts depend on how it stopped, so the report states them as counts and never as a rate, whatever the status.
    /// Set by the server when it rebuilds a stored run; not stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rate_withheld: bool,
    /// For a sweep: how many seeds were asked for, how many ran, why it stopped and the seed to go on from. `None` for
    /// a run that is not a sweep. Set by the server when it rebuilds a stored run; absent in older stored runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<SeedCoverage>,
    /// For a run with no failure in which some trials gave no answer: how many and why. Set by the backend, from the
    /// trial records it holds, for a search; for a sweep the summary says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_answer: Option<NoAnswer>,
    /// Set by the server when it rebuilds a stored run that holds fewer trial rows than its worker reported: how many
    /// it holds and how many were reported. Such a run's figures are those of the rows held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows_held: Option<RowsHeld>,
    /// Things the run's own backend wants the reader to know that are not the verdict, such as that a program the run saved
    /// once it was ready never took the seed. Printed beside the result and kept in the JSON; a warning never changes the
    /// status. Absent in older stored runs, and left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// For a target with `branch_points`: the save the seeds started from, and for a branch run what was repeated and
    /// checked before them. Left out for every other run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_point: Option<crate::branch::SavedPoint>,
}

/// The trial rows the server holds for a run, and the number of trials its worker reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowsHeld {
    pub held: u64,
    pub reported: u64,
}

/// An error text the server will accept: one that is over [`MAX_REASON_CHARS`] is cut, ends in a mark and is one line.
/// The server's own check of what a worker sends is not changed; this is for the program's own reports.
fn fit_error_text(text: String) -> String {
    if text.chars().count() <= MAX_REASON_CHARS {
        return text;
    }
    one_line_marked(&text)
}

/// Longest step label and step state the server accepts, in characters (the same figures as its own check).
pub const MAX_STEP_LABEL_CHARS: usize = 500;
pub const MAX_STEP_STATE_CHARS: usize = 4000;

/// `text` unchanged when it fits, otherwise its first characters with the cut mark at the end, within `max`.
/// Line breaks are kept: a state is printed over several lines.
fn cut_with_mark(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let kept: String = text.chars().take(max - CUT_MARK.len()).collect();
    format!("{kept}{CUT_MARK}")
}

/// A step with its label and state cut to what the server accepts. They are printed for a reader and never compared:
/// a replay makes its own steps from the bundle.
fn fit_step(step: Step) -> Step {
    Step {
        label: cut_with_mark(step.label, MAX_STEP_LABEL_CHARS),
        state: cut_with_mark(step.state, MAX_STEP_STATE_CHARS),
        ..step
    }
}

/// The same finding with its message and its steps cut to what the server accepts: a long message or a big state must
/// not lose a real violation.
fn fit_failure(f: FailureReport) -> FailureReport {
    FailureReport {
        message: fit_error_text(f.message),
        steps: f.steps.into_iter().map(fit_step).collect(),
        ..f
    }
}

impl FailureReport {
    /// The report with its texts cut as [`RunOutcome::with_texts_fitted`] cuts them.
    pub fn with_texts_fitted(self) -> Self {
        fit_failure(self)
    }
}

impl RunOutcome {
    /// The same outcome with its error text cut to what the server accepts, so a long reason (a backend's refusal, say)
    /// is reported with a mark at the end and not refused whole. Every outcome the program itself reports passes here.
    pub fn with_texts_fitted(self) -> Self {
        RunOutcome {
            error: self.error.map(fit_error_text),
            failure: self.failure.map(fit_failure),
            more_failures: self.more_failures.into_iter().map(fit_failure).collect(),
            ..self
        }
    }

    /// The same outcome with `warnings` beside its result (see [`RunOutcome::warnings`]).
    pub fn with_warnings(self, warnings: Vec<String>) -> Self {
        RunOutcome { warnings, ..self }
    }

    /// Marks the outcome as one whose rate must not be stated (see [`RunOutcome::rate_withheld`]).
    pub fn with_rate_withheld(self) -> Self {
        RunOutcome {
            rate_withheld: true,
            ..self
        }
    }

    /// [`RunOutcome::with_named_range`] when `named`, else the outcome as it is.
    pub fn named_if(self, named: bool) -> Self {
        match named {
            true => self.with_named_range(),
            false => self,
        }
    }

    /// For a sweep over a range the caller named (`--seeds`, or `--trials`): a pass that did not run every seed asked for
    /// becomes [`RunStatus::Inconclusive`], and its coverage says the range was named. Anything else is unchanged: a
    /// failure stays a failure, and a sweep whose seed count the budget decided stays a pass (with its coverage).
    pub fn with_named_range(self) -> Self {
        // A run that holds fewer rows than its worker reported has no coverage to state, so a pass of it is not a pass of
        // the range it was asked for.
        let Some(c) = self.coverage else {
            return match (self.status, self.rows_held) {
                (RunStatus::Passed, Some(_)) => self.undecided(),
                _ => self,
            };
        };
        let short = self.status == RunStatus::Passed && !c.is_complete();
        // A sweep in which every trial was cut ran no seed at all. The rule that a sweep with no rated trial tested
        // nothing (an error) still holds for a range nobody named, but a named range that was cut short is
        // inconclusive like any other, not an error.
        let none_ran = self.status == RunStatus::Error
            && c.seeds_run == 0
            && c.ended_because == crate::coverage::EndedBecause::TimeOrStepLimit
            && self
                .error
                .as_deref()
                .is_some_and(|e| e.starts_with(crate::sweep::NOTHING_RATED));
        RunOutcome {
            status: if short || none_ran {
                RunStatus::Inconclusive
            } else {
                self.status
            },
            coverage: Some(SeedCoverage {
                range_named: true,
                ..c
            }),
            ..self
        }
    }

    /// The outcome of a sweep that found no failure and has a seed that gave no answer: not a pass.
    pub fn undecided(self) -> Self {
        RunOutcome {
            status: RunStatus::Inconclusive,
            ..self
        }
    }

    /// A pass in which `no_answer` says some trials gave none is inconclusive instead. Every other outcome is unchanged:
    /// a failure stays a failure and a run that tested nothing stays an error.
    pub fn with_no_answer(self, no_answer: Option<NoAnswer>) -> Self {
        match (self.status, no_answer) {
            (RunStatus::Passed, Some(n)) => RunOutcome {
                no_answer: Some(n),
                ..self.undecided()
            },
            _ => self,
        }
    }

    /// Marks the outcome as a sweep's and attaches its summary. A sweep never stops at its first failure.
    pub fn with_sweep(self, summary: SweepSummary) -> Self {
        RunOutcome {
            sweep: Some(summary),
            stopped_at_first_failure: false,
            ..self
        }
    }

    /// Attaches a sweep's further failures (see [`RunOutcome::more_failures`]).
    pub fn with_more_failures(self, more_failures: Vec<FailureReport>) -> Self {
        RunOutcome {
            more_failures,
            ..self
        }
    }

    /// Attaches the run's property statistics.
    pub fn with_properties(self, properties: Vec<PropertyStat>, run: RunSummary) -> Self {
        RunOutcome {
            property_run: (!properties.is_empty() || run.trials > 0).then_some(run),
            properties,
            ..self
        }
    }

    /// Attaches the per-trial records the store keeps.
    pub fn with_trial_log(self, trial_log: Vec<TrialReport>) -> Self {
        RunOutcome { trial_log, ..self }
    }

    /// The outcome without its property statistics. A result never carries them: the server folds the per-trial
    /// digests itself and stores only its own figures, so a worker's statistics are not read, and thousands of ids
    /// would exceed the request body limit.
    pub fn without_properties(self) -> Self {
        RunOutcome {
            properties: Vec::new(),
            property_run: None,
            ..self
        }
    }

    /// Properties that are must-hit and were never satisfied in any claimable trial. A run-level finding: it never
    /// fails an individual trial or turns a passing run into a failed one.
    pub fn unmet(&self) -> Vec<&PropertyStat> {
        self.properties
            .iter()
            .filter(|p| p.status == hairspring_props::PropertyStatus::Unmet)
            .collect()
    }

    pub fn with_inconclusive(self, inconclusive: u64) -> Self {
        RunOutcome {
            inconclusive,
            ..self
        }
    }

    /// Records how many trials were attempted (and, as `passed` does for a Hermit run, one step per trial), for an
    /// outcome that ended without a verdict but did run trials, so `inconclusive` never exceeds `trials`.
    pub fn with_trials_attempted(self, trials: u64) -> Self {
        RunOutcome {
            steps_executed: trials,
            trials,
            ..self
        }
    }

    /// Records how long the run took, for an outcome built by a constructor that does not take the time.
    pub fn with_elapsed_ms(self, elapsed_ms: u64) -> Self {
        RunOutcome { elapsed_ms, ..self }
    }

    pub fn with_schedule_stats(self, distinct_schedules: u64, work: u64) -> Self {
        RunOutcome {
            distinct_schedules,
            work,
            ..self
        }
    }

    pub fn passed(steps_executed: u64, trials: u64, elapsed_ms: u64) -> Self {
        RunOutcome {
            status: RunStatus::Passed,
            steps_executed,
            trials,
            inconclusive: 0,
            distinct_schedules: 0,
            work: 0,
            elapsed_ms,
            failure: None,
            more_failures: Vec::new(),
            error: None,
            stopped_at_first_failure: false,
            properties: Vec::new(),
            property_run: None,
            trial_log: Vec::new(),
            trials_reported: None,
            sweep: None,
            rate_withheld: false,
            coverage: None,
            no_answer: None,
            rows_held: None,
            warnings: Vec::new(),
            saved_point: None,
        }
    }
    pub fn failed(
        steps_executed: u64,
        trials: u64,
        elapsed_ms: u64,
        failure: FailureReport,
    ) -> Self {
        RunOutcome {
            status: RunStatus::Failed,
            steps_executed,
            trials,
            inconclusive: 0,
            distinct_schedules: 0,
            work: 0,
            elapsed_ms,
            failure: Some(failure),
            more_failures: Vec::new(),
            error: None,
            stopped_at_first_failure: true,
            properties: Vec::new(),
            property_run: None,
            trial_log: Vec::new(),
            trials_reported: None,
            sweep: None,
            rate_withheld: false,
            coverage: None,
            no_answer: None,
            rows_held: None,
            warnings: Vec::new(),
            saved_point: None,
        }
    }
    pub fn error(message: impl Into<String>) -> Self {
        let message = fit_error_text(message.into());
        RunOutcome {
            status: RunStatus::Error,
            steps_executed: 0,
            trials: 0,
            inconclusive: 0,
            distinct_schedules: 0,
            work: 0,
            elapsed_ms: 0,
            failure: None,
            more_failures: Vec::new(),
            error: Some(message),
            stopped_at_first_failure: false,
            properties: Vec::new(),
            property_run: None,
            trial_log: Vec::new(),
            trials_reported: None,
            sweep: None,
            rate_withheld: false,
            coverage: None,
            no_answer: None,
            rows_held: None,
            warnings: Vec::new(),
            saved_point: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayOutcome {
    pub reproduced: bool,
    pub steps: Vec<Step>,
    /// Things the caller should know about the replay that are not part of the trace, such as how the host differs from
    /// the one the bundle was recorded on. Absent in older stored replays.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// True when the host differs from the recording in a recorded field. A replay that did not reproduce the failure
    /// on such a host is inconclusive: it does not show the bug is fixed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub environment_changed: bool,
    /// False when nothing was run because the bundle cannot be replayed here (it was recorded on another backend).
    /// Always true for a replay that executed the target; absent in older stored replays, which all ran.
    #[serde(default = "ran_by_default", skip_serializing_if = "is_true")]
    pub ran: bool,
    /// Why a replay that ran and did not reproduce the failure shows nothing about the bug, when the reason is not the
    /// environment: the seed gave no answer, say, or the backend could not make the recorded start again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inconclusive: Option<String>,
    /// How the target failed when it failed, but not as recorded. Such a replay is not `reproduced`, and it does not show a
    /// fix either; `inconclusive` is set with it, for a reader that does not know this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_failure: Option<String>,
}

fn ran_by_default() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl ReplayOutcome {
    pub fn new(reproduced: bool, steps: Vec<Step>) -> Self {
        ReplayOutcome {
            reproduced,
            steps,
            warnings: Vec::new(),
            environment_changed: false,
            ran: true,
            inconclusive: None,
            other_failure: None,
        }
    }

    /// A replay that was not run: no steps, not reproduced, and the environment counts as changed, so the miss shows
    /// nothing about the bug. `warning` says why.
    pub fn not_run(warning: impl Into<String>) -> Self {
        ReplayOutcome {
            reproduced: false,
            steps: Vec::new(),
            warnings: vec![warning.into()],
            environment_changed: true,
            ran: false,
            inconclusive: None,
            other_failure: None,
        }
    }

    pub fn with_environment_changed(self, environment_changed: bool) -> Self {
        ReplayOutcome {
            environment_changed,
            ..self
        }
    }

    pub fn with_warnings(self, warnings: Vec<String>) -> Self {
        ReplayOutcome { warnings, ..self }
    }

    /// The target failed, but not as recorded.
    pub fn with_other_failure(self, how: impl Into<String>) -> Self {
        let how = how.into();
        ReplayOutcome {
            inconclusive: self.inconclusive.or_else(|| Some(how.clone())),
            other_failure: Some(how),
            ..self
        }
    }

    /// A miss that shows nothing, and why.
    pub fn with_inconclusive(self, why: impl Into<String>) -> Self {
        ReplayOutcome {
            inconclusive: Some(why.into()),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorDivergence {
    pub seed: u64,
    pub step: usize,
}

/// Result of the determinism check: the same seeded walk run twice must agree step by step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub seeds_checked: u32,
    pub steps_per_seed: usize,
    pub divergence: Option<DoctorDivergence>,
}
