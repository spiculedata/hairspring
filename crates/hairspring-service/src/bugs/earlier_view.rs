//! What `GET /api/runs/{id}/bugs/earlier` answers. Everything a program printed or named is under `guest`.
use serde::Serialize;

/// The earliest stored run that failed like this, or like a part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FirstRun {
    pub run_id: String,
    pub created_at: i64,
    /// It had all of the way. False when it is only known to have had a part, and no run need have had the parts together.
    pub whole_way: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EarlierGuest {
    /// For `seen` = `part`: those of the way's first names that no earlier run had.
    pub not_before: Vec<String>,
}

/// A way the run failed, by its `way` in `RunBugs`.
#[derive(Debug, Clone, Serialize)]
pub struct WayMark {
    pub way: String,
    /// `new` (every earlier run was looked at and is complete, and none has it), `not_before` (none of those that are complete has it,
    /// and there are others: `earlier` has the numbers), `before`, `part` (only some of what failed together was seen before) or
    /// `not_known`. Absent when the target has no earlier run.
    pub seen: Option<&'static str>,
    /// For `not_known`: `cannot_tell` (only an exit status is known, or an earlier run may have printed the same error line),
    /// `reports_missing` (of a property: every complete earlier run lost a report), or that no earlier run is complete: `runs_left` (not all are looked at),
    /// `in_part` (something of them is missing), `no_answer` (none has one) or `too_many` (it failed more at once than is compared).
    pub why: Option<&'static str>,
    /// The complete earlier runs that can tell of this way: what `new` and `not_before` rest on. Less than `earlier.complete` for a
    /// property when some of those lost a report.
    pub complete: u64,
    /// Only for `before` and `part`.
    pub first_seen: Option<FirstRun>,
    /// Whether the run compared with failed like this: `yes`, `part`, `no` or `not_known`. Absent when there is none.
    pub in_compared: Option<&'static str>,
    pub guest: EarlierGuest,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotSeenGuest {
    pub failed: Vec<String>,
    /// For `here` = `part`: those of `failed` that did not fail in this run.
    pub not_here: Vec<String>,
}

/// A way the run compared with failed, and this one did not. That is not a fix.
#[derive(Debug, Clone, Serialize)]
pub struct NotSeen {
    pub way: String,
    /// `no`, `part` (only some of what failed together did here) or `not_known`.
    pub here: &'static str,
    /// For `not_known`: as in [`WayMark`] but of this run, and `going_on` when it has not finished.
    pub why: Option<&'static str>,
    /// Of the run compared with.
    pub trials: u64,
    pub first_seq: u64,
    pub seeds: Vec<String>,
    pub failed_in_all: u64,
    /// How many of `seeds` ran in this run and gave an answer. Absent when nobody can say.
    pub seeds_ran_here: Option<u64>,
    /// How many of `seeds` failed in this run, in whatever way. They are among `seeds_ran_here`.
    pub seeds_failed_here: Option<u64>,
    pub guest: NotSeenGuest,
}

/// One of the two runs.
#[derive(Debug, Clone, Serialize)]
pub struct EarlierRunView {
    pub run_id: String,
    pub state: &'static str,
    pub created_at: i64,
    /// Seeds the run ran: its stored trials, or what it reported when it stored none.
    pub trials: u64,
    pub trials_stored: u64,
    /// Of `trials_stored`, those that do not say how their seed ends.
    pub no_answer: u64,
    pub ways: u64,
    /// How many of `ways` are compared: those with the most trials.
    pub ways_compared: u64,
    /// False when some of what the run did is not stored or was not looked at, so a way that is not listed may be missing.
    pub whole: bool,
}

/// The finished runs of the target before this one.
#[derive(Debug, Clone, Serialize)]
pub struct EarlierRuns {
    pub runs: u64,
    /// Not looked at: when `goes_on`, asking again goes on with them.
    pub not_looked_at: u64,
    /// Looked at, with something missing.
    pub in_part: u64,
    /// Looked at, with nothing missing and some clear result. Those of `runs` that are in none of the three gave no clear result.
    pub complete: u64,
    /// Asking again looks at more of them. Not when this database cannot keep what was seen: then they are never reached.
    pub goes_on: bool,
}

/// One thing that should be the same in two runs that are compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alike {
    /// `program`, `environment`, `input` (program, machine and settings as one id), `settings` or `seeds`.
    pub what: &'static str,
    /// `same`, `differs` or `not_known`.
    pub standing: &'static str,
    /// For settings that differ: which.
    pub fields: Vec<&'static str>,
}

/// The ways a run failed, beside those of the earlier runs of its target.
#[derive(Debug, Clone, Serialize)]
pub struct EarlierWays {
    pub target: String,
    pub finished: bool,
    pub run: EarlierRunView,
    pub compared: Option<EarlierRunView>,
    /// The caller chose the run compared with.
    pub chosen: bool,
    /// Runs between this one and `compared` that were passed over: cancelled, ended by an error, run without the target's faults, or started
    /// from a point of a trial.
    pub passed_over: u64,
    pub alike: Vec<Alike>,
    pub earlier: EarlierRuns,
    pub ways: Vec<WayMark>,
    pub not_seen: Vec<NotSeen>,
    pub guest_note: &'static str,
}
