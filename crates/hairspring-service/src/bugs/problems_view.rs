//! What the list of problems answers. Everything a program printed or named is under `guest`.
use crate::types::BranchOrigin;
use serde::Serialize;

/// The query of the list, as the raw text received.
#[derive(Debug, Clone, Default)]
pub struct ProblemQuery {
    pub target: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeenIn {
    pub run_id: String,
    pub created_at: i64,
}

/// Untrusted text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemGuest {
    /// What failed.
    pub failed: String,
}

/// One thing that failed in the runs of a target. It is not proof of one bug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub target: String,
    /// A digest of what failed, the same in every run.
    pub problem: String,
    /// False for an exit status alone, which trials that failed for different reasons can share.
    pub told_apart: bool,
    pub runs: u64,
    /// Stored trials that failed with it. A trial in which several things failed is counted for each of them.
    pub trials: u64,
    /// Of `runs`, those with a stored failure of it and no stored trial of it that was read. They add nothing to `trials`.
    pub runs_without_trials: u64,
    /// Of `runs`, those that started from a point of another run's trial. Their trials are in `trials`.
    pub runs_from_branch: u64,
    /// Stored failures that show it.
    pub failures: u64,
    /// The best state that one of them reached. A failure of a trial in which several things failed is one of each. Null when there is none.
    pub best_state: Option<&'static str>,
    /// More failures have checks than were read for `best_state`.
    pub states_cut: bool,
    pub first_seen: SeenIn,
    pub last_seen: SeenIn,
    pub guest: ProblemGuest,
}

/// The finished runs that did not pass, which are those that can have a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProblemRuns {
    pub runs: u64,
    /// Of `runs`, those nobody has looked at yet. What they failed with is not in the list.
    pub not_looked_at: u64,
    /// Of `runs`, those of which something is missing.
    pub in_part: u64,
    /// Of `runs`, those with more problems than are kept of one run.
    pub with_more: u64,
    /// Asking again looks at more of them.
    pub goes_on: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProblemPage {
    /// The one seen last comes first.
    pub problems: Vec<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    /// False when this database cannot keep what the list is made of. It is empty then, whatever the runs did.
    pub can_keep: bool,
    pub looked_at: ProblemRuns,
    pub guest_note: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExampleFailure {
    pub id: String,
    pub state: &'static str,
}

/// A run that has the problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemExample {
    pub run_id: String,
    pub state: &'static str,
    pub created_at: i64,
    /// The trial that the run started from, for a run from a point of a trial.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchOrigin>,
    pub trials: u64,
    /// The first trial that shows it. Null when the run stored none.
    pub first_seq: Option<u64>,
    pub failures: Vec<ExampleFailure>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProblemExamples {
    pub target: String,
    pub problem: String,
    /// The newest run first.
    pub runs: Vec<ProblemExample>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}
