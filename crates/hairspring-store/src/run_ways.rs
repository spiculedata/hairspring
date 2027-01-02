//! What is kept of the ways a finished run failed (experimental), so that a later run of its target can be compared with it
//! without reading its trials again.
//!
//! All of it is worked out from rows the run has anyway, when somebody first asks, and can be thrown away: `rules` is the
//! version of the rules it was worked out by, and a row of another version is as good as none. The tables are made when a store is
//! opened, outside the schema versions, so an earlier build still opens the database. A PostgreSQL role that may not create tables,
//! or may not use these, opens the store all the same and nothing is kept. They only name their run (no foreign key), and every
//! read goes through `runs`, so rows left by a build that removes runs without knowing of them are never seen.
//!
//! `tries` is how often time ran out for a run, and 0 once a look got to its end. After [`MAX_TRIES`] it is left as it is. The
//! looks made for other runs have less time, so they leave the last try to somebody who asks for the run itself.
use crate::problems::RunProblem;
use crate::types::RunState;
use std::collections::BTreeSet;

/// Looks at a run that run out of time before it is left incomplete for good.
pub const MAX_TRIES: u32 = 3;

/// What is kept of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRunWays {
    pub summary_json: String,
    /// How often time ran out for it, or 0 when a look got to its end.
    pub tries: u32,
}

/// The ways of one run. `signs` are short digests that say what its trials failed with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewRunWays {
    pub run_id: String,
    pub rules: u32,
    /// Everything the run stored was looked at, and nothing is known to be missing from it.
    pub whole: bool,
    /// Some seed of the run gave an answer.
    pub answered: bool,
    /// Some trial may have failed a property that nobody was told of.
    pub reports_lost: bool,
    /// There was no time to look at all of it, so it is worth looking again. What is kept is never `whole` then.
    pub out_of_time: bool,
    pub summary_json: String,
    pub signs: BTreeSet<String>,
    /// What it failed with, for the list of a target's problems.
    pub problems: Vec<RunProblem>,
    /// Problems of the run that are not in `problems`, because there were too many.
    pub problems_left_out: u64,
    /// The run started from a point of another run's trial.
    pub from_branch: bool,
}

/// A finished run of the same target that was created before another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierRun {
    pub id: String,
    pub state: RunState,
    pub config_json: String,
}

/// The finished runs of a target before one of its runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EarlierCount {
    pub runs: u64,
    /// Of `runs`, those with no kept ways by the rules asked about.
    pub not_looked_at: u64,
    /// Of `runs`, those with kept ways that are not whole.
    pub in_part: u64,
    /// Of `runs`, those with kept ways that are whole and some answer.
    pub with_answers: u64,
    /// Of `with_answers`, those that lost a report of the properties.
    pub reports_lost: u64,
}

/// A run and its place among those of its target: creation time, then the order of storing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlace {
    pub run_id: String,
    pub created_at: i64,
    pub order: i64,
}

/// The place of a run among those of its target: creation time, then the order of storing.
pub(crate) struct Anchor {
    pub target: String,
    pub created_at: i64,
    pub order: i64,
}

/// The statements that make the first two tables. `int` is the backend's type for 64 bits.
pub(crate) fn create_sql(int: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS run_ways (
           run_id TEXT PRIMARY KEY, rules {int} NOT NULL, whole {int} NOT NULL, answered {int} NOT NULL,
           reports_lost {int} NOT NULL, tries {int} NOT NULL, summary_json TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS run_way_signs (
           run_id TEXT NOT NULL, sign TEXT NOT NULL, target TEXT NOT NULL, created_at {int} NOT NULL,
           PRIMARY KEY (run_id, sign));
         CREATE INDEX IF NOT EXISTS run_way_signs_first ON run_way_signs(target, sign, created_at, run_id);"
    )
}

/// The tries to keep with a new look, by those kept with the one before it. `None` when that one got to its end and the new one
/// did not: then it stays.
pub(crate) fn tries_now(new: &NewRunWays, before: Option<i64>) -> Option<i64> {
    match (new.out_of_time, before) {
        (false, _) => Some(0),
        (true, Some(0)) => None,
        (true, before) => Some(before.unwrap_or(0) + 1),
    }
}

/// The tables above, in the order in which their rows are removed.
pub(crate) const TABLES: [&str; 4] = [
    "run_way_signs",
    "run_problem_failures",
    "run_problems",
    "run_ways",
];

/// The SQL of the reads, written once. Placeholders are `?1` and the order of storing is `rowid`, as on SQLite.
pub(crate) struct Sql {
    pub postgres: bool,
}

impl Sql {
    pub(crate) fn text(&self, sqlite: String) -> String {
        match self.postgres {
            true => sqlite.replace('?', "$").replace("rowid", "seq"),
            false => sqlite,
        }
    }

    pub fn anchor(&self) -> String {
        self.text("SELECT target, created_at, rowid FROM runs WHERE id = ?1".into())
    }

    /// The finished runs before the anchor: `?1` its target, `?2` its time, `?3` its order.
    fn before(&self) -> String {
        let finished = [
            RunState::Passed,
            RunState::Inconclusive,
            RunState::Failed,
            RunState::Error,
            RunState::Cancelled,
        ]
        .map(|s| format!("'{}'", s.as_str()))
        .join(",");
        format!(
            "r.target = ?1 AND r.created_at <= ?2 AND (r.created_at < ?2 OR r.rowid < ?3) AND r.state IN ({finished})"
        )
    }

    pub fn earlier(&self, offset: u64, limit: u32) -> String {
        self.text(format!(
            "SELECT r.id, r.state, r.config_json FROM runs r WHERE {} ORDER BY r.created_at DESC, r.rowid DESC{}",
            self.before(),
            crate::listing::window(offset, limit)
        ))
    }

    pub fn is_earlier(&self) -> String {
        self.text(format!(
            "SELECT EXISTS (SELECT 1 FROM runs r WHERE r.id = ?4 AND {})",
            self.before()
        ))
    }

    pub fn count_all(&self) -> String {
        self.text(format!(
            "SELECT COUNT(*) FROM runs r WHERE {}",
            self.before()
        ))
    }

    /// `?4` is the version of the rules.
    pub fn count_looked_at(&self) -> String {
        self.text(format!(
            "SELECT COUNT(*), COUNT(CASE WHEN w.whole = 0 THEN 1 END), \
             COUNT(CASE WHEN w.whole = 1 AND w.answered = 1 THEN 1 END), \
             COUNT(CASE WHEN w.whole = 1 AND w.answered = 1 AND w.reports_lost = 1 THEN 1 END) FROM runs r \
             JOIN run_ways w ON w.run_id = r.id AND w.rules = ?4 WHERE {}",
            self.before()
        ))
    }

    /// The finished runs before the anchor, newest first, when nothing can be kept. Only a PostgreSQL role can be without the
    /// tables.
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    pub fn newest(&self, limit: u32) -> String {
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid FROM runs r WHERE {} ORDER BY r.created_at DESC, r.rowid DESC{}",
            self.before(),
            crate::listing::window(0, limit)
        ))
    }

    /// Those nobody looked at, newest first, and then those that time ran out for once. The last try is not for these looks.
    pub fn without_ways(&self, limit: u32) -> String {
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid FROM runs r LEFT JOIN run_ways w ON w.run_id = r.id AND w.rules = ?4 \
             WHERE {} AND (w.run_id IS NULL OR w.tries BETWEEN 1 AND {}) \
             ORDER BY COALESCE(w.tries, 0), r.created_at DESC, r.rowid DESC{}",
            self.before(),
            MAX_TRIES - 2,
            crate::listing::window(0, limit)
        ))
    }

    /// The first run before the anchor with the sign `?5`: the signs of one target are in order of time in their index, so
    /// the rows after the first time are not read.
    pub fn first_with_sign(&self) -> String {
        let cross = if self.postgres { "JOIN" } else { "CROSS JOIN" };
        self.text(format!(
            "SELECT r.id, r.created_at, r.rowid FROM run_way_signs s {cross} runs r ON r.id = s.run_id \
             {cross} run_ways w ON w.run_id = s.run_id AND w.rules = ?4 \
             WHERE s.target = ?1 AND s.sign = ?5 AND s.created_at <= ?2 AND {} \
             ORDER BY s.created_at, r.rowid LIMIT 1",
            self.before()
        ))
    }

    /// The rows of runs that are gone: an earlier build removes runs without knowing of them.
    pub fn of_gone_runs(&self) -> String {
        "SELECT w.run_id FROM run_ways w WHERE NOT EXISTS (SELECT 1 FROM runs r WHERE r.id = w.run_id)"
            .into()
    }

    pub fn summary(&self) -> String {
        self.text(
            "SELECT summary_json, tries FROM run_ways WHERE run_id = ?1 AND rules = ?2".into(),
        )
    }

    pub fn tries(&self) -> String {
        self.text("SELECT tries FROM run_ways WHERE run_id = ?1 AND rules = ?2".into())
    }

    pub fn signs(&self) -> String {
        self.text(
            "SELECT s.sign FROM run_way_signs s JOIN run_ways w ON w.run_id = s.run_id \
             WHERE s.run_id = ?1 AND w.rules = ?2"
                .into(),
        )
    }
}
