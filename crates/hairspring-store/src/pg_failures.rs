//! Storing the failures of a run, on PostgreSQL: as they are found, and with the job's result.
use crate::new_id;
use crate::types::{KeepOutcome, NewFailure, Result, RunState};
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
