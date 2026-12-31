//! Storing the failures of a run, on SQLite: as they are found, and with the job's result.
use crate::new_id;
use crate::types::{
    dropped_payload, KeepOutcome, NewFailure, Result, RunState, FAILING_TRIAL_DROPPED,
};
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

/// Notes, as an event of the run, that rows about to be removed hold a violation: a failure that was seen is not forgotten
/// with the row that shows it. Called before a later attempt's first rows replace an earlier attempt's.
pub(crate) fn note_dropped(tx: &Transaction, run_id: &str, now: i64) -> Result<()> {
    let lowest: Option<(i64, i64, String)> = tx
        .query_row(
            "SELECT seed, seq, reason FROM trials WHERE run_id=? AND verdict='violation' ORDER BY seq LIMIT 1",
            [run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((seed, seq, reason)) = lowest {
        tx.execute(
            "INSERT INTO events(run_id,ts,kind,payload_json) VALUES (?,?,?,?)",
            params![
                run_id,
                now,
                FAILING_TRIAL_DROPPED,
                dropped_payload(seed, seq, &reason)
            ],
        )?;
    }
    Ok(())
}
