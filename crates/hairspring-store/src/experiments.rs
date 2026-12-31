//! The record of an experiment: a command run, or a file read out, in a copy of a trial's machine (experimental).
//!
//! It is a list of who asked for what and how it ended, and no result: it has no verdict, and nothing that counts, lists or reports
//! runs reads it. The table is made when the first experiment is recorded, outside the schema versions, so a database in which
//! nobody ran one is as it always was, and an earlier build opens one that has it. It only names its run (no foreign key): removing
//! old runs does not remove the record of what was done with them.

/// The statements that make the table, one after the other. `INT` is the backend's type for 64 bits.
pub(crate) fn create_sql(int: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS experiments (
           id TEXT PRIMARY KEY, run_id TEXT NOT NULL, trial {int} NOT NULL, who TEXT NOT NULL, request_json TEXT NOT NULL,
           started_at {int} NOT NULL, finished_at {int}, end_json TEXT);
         CREATE INDEX IF NOT EXISTS experiments_run ON experiments(run_id, started_at, id);"
    )
}

pub(crate) const COLUMNS: &str =
    "id, run_id, trial, who, request_json, started_at, finished_at, end_json";

/// An experiment that is about to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewExperiment {
    pub run_id: String,
    pub trial: u64,
    /// Who asked, as the server names a caller in its log: never a token.
    pub who: String,
    pub request_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentRecord {
    pub id: String,
    pub run_id: String,
    pub trial: u64,
    pub who: String,
    pub request_json: String,
    pub started_at: i64,
    /// Absent while it runs, and for ever when the process that ran it was stopped first.
    pub finished_at: Option<i64>,
    pub end_json: Option<String>,
}

impl ExperimentRecord {
    pub(crate) fn begun(new: &NewExperiment, now: i64) -> ExperimentRecord {
        ExperimentRecord {
            id: crate::new_id("exp"),
            run_id: new.run_id.clone(),
            trial: new.trial,
            who: new.who.clone(),
            request_json: new.request_json.clone(),
            started_at: now,
            finished_at: None,
            end_json: None,
        }
    }
}
