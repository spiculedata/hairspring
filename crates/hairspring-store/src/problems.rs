//! The ways in which the runs of a target failed, each once over all its runs (experimental).
//!
//! The rows are derived like the rest of [`crate::run_ways`], in the same transaction and by the same rules: one for each thing a
//! run failed with, so that the list needs no trial. The row with an empty `problem` counts what a run had beyond the most that is
//! kept of one.
use crate::run_ways::{RunPlace, Sql, MAX_TRIES};
use crate::types::RunState;

/// One thing that a run failed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunProblem {
    /// A digest that is the same in every run.
    pub problem: String,
    /// In words. Text from the program under test.
    pub name: String,
    /// False for an exit status alone: trials that failed for different reasons can have it.
    pub told_apart: bool,
    /// Stored trials that failed with it. 0 when only a stored failure tells of it.
    pub trials: u64,
    pub first_seq: Option<u64>,
    /// The stored failures of the run that show it.
    pub failures: Vec<String>,
}

/// A problem of a target over all its runs that were looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemRow {
    pub target: String,
    pub problem: String,
    /// As the last of the runs words it. Text from the program under test.
    pub name: String,
    pub told_apart: bool,
    pub runs: u64,
    pub trials: u64,
    /// Of `runs`, those that stored no trial of it, so `trials` leaves them out.
    pub runs_without_trials: u64,
    /// Of `runs`, those that started from a point of another run's trial.
    pub runs_from_branch: u64,
    /// Stored failures that show it.
    pub failures: u64,
    pub first: RunPlace,
    pub last: RunPlace,
}

/// A run that has a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemRun {
    pub run: RunPlace,
    pub state: RunState,
    pub from_branch: bool,
    pub trials: u64,
    pub first_seq: Option<u64>,
    pub failures: Vec<String>,
}

/// The finished runs that did not pass: a run that passed has no problem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProblemCount {
    pub runs: u64,
    /// Of `runs`, those nobody looked at by the rules asked about.
    pub not_looked_at: u64,
    /// Of `runs`, those of which something is missing.
    pub in_part: u64,
    /// Of `runs`, those with more problems than are kept of one run.
    pub with_more: u64,
}

pub(crate) fn create_sql(int: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS run_problems (
           run_id TEXT NOT NULL, problem TEXT NOT NULL, target TEXT NOT NULL, created_at {int} NOT NULL, name TEXT NOT NULL,
           told_apart {int} NOT NULL, from_branch {int} NOT NULL, trials {int} NOT NULL, first_seq {int}, failures {int} NOT NULL,
           PRIMARY KEY (run_id, problem));
         CREATE INDEX IF NOT EXISTS run_problems_of ON run_problems(target, problem, created_at, run_id);
         CREATE TABLE IF NOT EXISTS run_problem_failures (
           run_id TEXT NOT NULL, problem TEXT NOT NULL, failure_id TEXT NOT NULL, target TEXT NOT NULL,
           created_at {int} NOT NULL, PRIMARY KEY (run_id, problem, failure_id));
         CREATE INDEX IF NOT EXISTS run_problem_failures_of ON run_problem_failures(target, problem, created_at);"
    )
}

pub(crate) const INSERT: &str =
    "INSERT INTO run_problems(run_id,problem,target,created_at,name,told_apart,from_branch,trials,first_seq,failures) \
     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)";
pub(crate) const INSERT_FAILURE: &str =
    "INSERT INTO run_problem_failures(run_id,problem,failure_id,target,created_at) VALUES (?1,?2,?3,?4,?5)";

/// Rows of runs that are there, kept by the rules `?1`.
const KEPT: &str =
    "run_problems p JOIN runs r ON r.id = p.run_id JOIN run_ways w ON w.run_id = p.run_id AND w.rules = ?1";

/// A condition on `column` being `?2`, when a target is asked about.
fn of_target(column: &str, target: bool) -> String {
    match target {
        true => format!(" AND {column} = ?2"),
        false => String::new(),
    }
}

/// The states of a finished run that did not pass.
fn did_not_pass() -> String {
    let states = [
        RunState::Inconclusive,
        RunState::Failed,
        RunState::Error,
        RunState::Cancelled,
    ];
    let names = states.map(|s| format!("'{}'", s.as_str()));
    format!("r.state IN ({})", names.join(","))
}

/// Takes the row that counts the rest out of the rows of a run.
pub(crate) fn without_the_rest(mut rows: Vec<RunProblem>) -> (Vec<RunProblem>, u64) {
    let rest = rows.iter().position(|r| r.problem.is_empty());
    let left = rest.map_or(0, |i| rows.remove(i).trials);
    (rows, left)
}

impl Sql {
    /// The problems seen last come first.
    pub fn problems(&self, target: bool, offset: u64, limit: u32) -> String {
        self.text(format!(
            "SELECT p.target, p.problem, COUNT(*), CAST(SUM(p.trials) AS BIGINT), \
             COUNT(CASE WHEN p.trials = 0 THEN 1 END), CAST(SUM(p.from_branch) AS BIGINT), \
             CAST(SUM(p.failures) AS BIGINT), MIN(p.told_apart) FROM {KEPT} WHERE p.problem <> ''{} \
             GROUP BY p.target, p.problem ORDER BY MAX(p.created_at) DESC, p.target, p.problem{}",
            of_target("p.target", target),
            crate::listing::window(offset, limit)
        ))
    }

    /// The first or the last run of the problem `?3` of the target `?2`.
    pub fn problem_end(&self, last: bool) -> String {
        let way = if last { "DESC" } else { "ASC" };
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid, p.name FROM {KEPT} WHERE p.target = ?2 AND p.problem = ?3 \
             ORDER BY p.created_at {way}, r.rowid {way} LIMIT 1"
        ))
    }

    pub fn problem_runs(&self, offset: u64, limit: u32) -> String {
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid, r.state, p.from_branch, p.trials, p.first_seq FROM {KEPT} \
             WHERE p.target = ?2 AND p.problem = ?3 ORDER BY p.created_at DESC, r.rowid DESC{}",
            crate::listing::window(offset, limit)
        ))
    }

    /// What is kept of the run `?2`.
    pub fn of_run(&self) -> String {
        self.text(format!(
            "SELECT p.problem, p.name, p.told_apart, p.trials, p.first_seq FROM {KEPT} WHERE p.run_id = ?2 \
             ORDER BY p.trials DESC, p.problem"
        ))
    }

    pub fn failures_of_run(&self) -> String {
        self.text(
            "SELECT failure_id FROM run_problem_failures WHERE run_id = ?1 AND problem = ?2 ORDER BY failure_id"
                .into(),
        )
    }

    /// The failures of a problem that have stored checks, those of the newest runs first.
    pub fn checked_failures(&self, limit: u32) -> String {
        self.text(format!(
            "SELECT f.failure_id FROM run_problem_failures f JOIN runs r ON r.id = f.run_id \
             JOIN run_ways w ON w.run_id = f.run_id AND w.rules = ?1 WHERE f.target = ?2 AND f.problem = ?3 \
             AND EXISTS (SELECT 1 FROM failure_checks c WHERE c.failure_id = f.failure_id) \
             ORDER BY f.created_at DESC, f.failure_id{}",
            crate::listing::window(0, limit)
        ))
    }

    /// Those nobody looked at, newest first, then those that time ran out for, as for the earlier runs of one run.
    pub fn without_problems(&self, target: bool, limit: u32) -> String {
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid FROM runs r LEFT JOIN run_ways w ON w.run_id = r.id AND w.rules = ?1 \
             WHERE {}{} AND (w.run_id IS NULL OR w.tries BETWEEN 1 AND {}) \
             ORDER BY COALESCE(w.tries, 0), r.created_at DESC, r.rowid DESC{}",
            did_not_pass(),
            of_target("r.target", target),
            MAX_TRIES - 2,
            crate::listing::window(0, limit)
        ))
    }

    pub fn count_problem_runs(&self, target: bool) -> String {
        self.text(format!(
            "SELECT COUNT(*), COUNT(CASE WHEN w.run_id IS NULL THEN 1 END), COUNT(CASE WHEN w.whole = 0 THEN 1 END), \
             COUNT(p.run_id) FROM runs r LEFT JOIN run_ways w ON w.run_id = r.id AND w.rules = ?1 \
             LEFT JOIN run_problems p ON p.run_id = w.run_id AND p.problem = '' WHERE {}{}",
            did_not_pass(),
            of_target("r.target", target)
        ))
    }
}
