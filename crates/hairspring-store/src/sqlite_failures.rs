//! Storing the failures of a run, on SQLite: as they are found, and with the job's result.
use crate::new_id;
use crate::types::{KeepOutcome, NewFailure, Result, RunState};
use rusqlite::{params, Connection, OptionalExtension, Transaction};

/// Inserts a failure unless the run already holds one with the same bundle and message. Says whether it did.
pub(crate) fn insert_once(
    tx: &Transaction,
    run_id: &str,
    f: &NewFailure,
    now: i64,
) -> Result<bool> {
    let n = tx.execute(
        "INSERT INTO failures(id,run_id,target,message,original_len,shrunk_len,bundle_hash,steps_json,created_at) SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9 WHERE NOT EXISTS (SELECT 1 FROM failures WHERE run_id=?2 AND bundle_hash=?7 AND message=?4)",
        params![new_id("fail"), run_id, f.target, f.message, f.original_len as i64, f.shrunk_len as i64, f.bundle_hash, f.steps_json, now],
    )?;
    Ok(n > 0)
}

pub(crate) fn keep(
    conn: &mut Connection,
    job_id: &str,
    worker_id: &str,
    new: &NewFailure,
    now: i64,
) -> Result<KeepOutcome> {
    let tx = crate::sqlite_tx::write_tx(conn)?;
    let row: Option<(String, String)> = tx
        .query_row(
            "SELECT r.id, r.state FROM jobs j JOIN runs r ON r.id=j.run_id WHERE j.id=? AND j.status='running' AND j.lease_owner=?",
            [job_id, worker_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((run_id, state)) = row else {
        return Ok(KeepOutcome::NotLeased);
    };
    if RunState::parse(&state).is_none_or(|s| s.is_terminal()) {
        return Ok(KeepOutcome::RunNotOpen);
    }
    let inserted = insert_once(&tx, &run_id, new, now)?;
    tx.commit()?;
    Ok(match inserted {
        true => KeepOutcome::Kept,
        false => KeepOutcome::AlreadyKept,
    })
}
