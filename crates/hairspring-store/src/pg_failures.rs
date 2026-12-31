//! Storing the failures of a run, on PostgreSQL: as they are found, and with the job's result.
use crate::new_id;
use crate::types::{
    dropped_payload, KeepOutcome, NewFailure, Result, RunState, FAILING_TRIAL_DROPPED,
};
use postgres::{Client, Transaction};

/// Inserts a failure unless the run already holds one with the same bundle and message. Says whether it did. The caller
/// holds the run's row lock, so two callers cannot both find it missing.
pub(crate) fn insert_once(
    tx: &mut Transaction,
    run_id: &str,
    f: &NewFailure,
    now: i64,
) -> Result<bool> {
    let held = tx.query_opt(
        "SELECT 1 FROM failures WHERE run_id=$1 AND bundle_hash=$2 AND message=$3 LIMIT 1",
        &[&run_id, &f.bundle_hash, &f.message],
    )?;
    if held.is_some() {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO failures(id,run_id,target,message,original_len,shrunk_len,bundle_hash,steps_json,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        &[&new_id("fail"), &run_id, &f.target, &f.message, &(f.original_len as i64), &(f.shrunk_len as i64), &f.bundle_hash, &f.steps_json, &now],
    )?;
    Ok(true)
}

pub(crate) fn keep(
    c: &mut Client,
    job_id: &str,
    worker_id: &str,
    new: &NewFailure,
    now: i64,
) -> Result<KeepOutcome> {
    let mut tx = c.transaction()?;
    // Same order as finish_job (jobs, then runs), so the two can never deadlock.
    let Some(job) = tx.query_opt(
        "SELECT run_id FROM jobs WHERE id=$1 AND status='running' AND lease_owner=$2 FOR UPDATE",
        &[&job_id, &worker_id],
    )?
    else {
        return Ok(KeepOutcome::NotLeased);
    };
    let run_id: String = job.get(0);
    let open = tx
        .query_opt("SELECT state FROM runs WHERE id=$1 FOR UPDATE", &[&run_id])?
        .and_then(|r| RunState::parse(r.get(0)))
        .is_some_and(|s| !s.is_terminal());
    if !open {
        return Ok(KeepOutcome::RunNotOpen);
    }
    let inserted = insert_once(&mut tx, &run_id, new, now)?;
    tx.commit()?;
    Ok(match inserted {
        true => KeepOutcome::Kept,
        false => KeepOutcome::AlreadyKept,
    })
}

/// Notes, as an event of the run, that rows about to be removed hold a violation: a failure that was seen is not forgotten
/// with the row that shows it. Called before a later attempt's first rows replace an earlier attempt's.
pub(crate) fn note_dropped(tx: &mut Transaction, run_id: &str, now: i64) -> Result<()> {
    let first = tx.query_opt(
        "SELECT seed, seq, reason FROM trials WHERE run_id=$1 AND verdict='violation' ORDER BY seq LIMIT 1",
        &[&run_id],
    )?;
    if let Some(row) = first {
        let payload = dropped_payload(row.get(0), row.get(1), row.get(2));
        tx.execute(
            "INSERT INTO events(run_id,ts,kind,payload_json) VALUES ($1,$2,$3,$4)",
            &[&run_id, &now, &FAILING_TRIAL_DROPPED, &payload],
        )?;
    }
    Ok(())
}
