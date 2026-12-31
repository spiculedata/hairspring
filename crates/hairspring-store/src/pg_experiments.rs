//! Experiments on PostgreSQL. See [`crate::experiments`].
use crate::experiments::{create_sql, ExperimentRecord, NewExperiment, COLUMNS};
use crate::pg::MIGRATION_LOCK;
use crate::types::Result;
use postgres::{GenericClient, Row};

fn from_row(r: &Row) -> ExperimentRecord {
    ExperimentRecord {
        id: r.get(0),
        run_id: r.get(1),
        trial: r.get::<_, i64>(2) as u64,
        who: r.get(3),
        request_json: r.get(4),
        started_at: r.get(5),
        finished_at: r.get(6),
        end_json: r.get(7),
    }
}

fn is_there<C: GenericClient>(c: &mut C) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
               WHERE table_schema = current_schema() AND table_name = 'experiments')";
    Ok(c.query_one(sql, &[])?.get(0))
}

pub(crate) fn begin(
    c: &mut postgres::Client,
    new: &NewExperiment,
    now: i64,
) -> Result<ExperimentRecord> {
    let record = ExperimentRecord::begun(new, now);
    let mut tx = c.transaction()?;
    if !is_there(&mut tx)? {
        // `IF NOT EXISTS` races when several start together; the lock of the migrations keeps them apart until the commit.
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK])?;
        tx.batch_execute(&create_sql("BIGINT"))?;
    }
    tx.execute(
        "INSERT INTO experiments(id,run_id,trial,who,request_json,started_at) VALUES ($1,$2,$3,$4,$5,$6)",
        &[&record.id, &record.run_id, &(record.trial as i64), &record.who, &record.request_json, &now],
    )?;
    tx.commit()?;
    Ok(record)
}

pub(crate) fn end<C: GenericClient>(c: &mut C, id: &str, end_json: &str, now: i64) -> Result<bool> {
    if !is_there(c)? {
        return Ok(false);
    }
    let changed = c.execute(
        "UPDATE experiments SET finished_at=$1, end_json=$2 WHERE id=$3 AND finished_at IS NULL",
        &[&now, &end_json, &id],
    )?;
    Ok(changed == 1)
}

pub(crate) fn get<C: GenericClient>(c: &mut C, id: &str) -> Result<Option<ExperimentRecord>> {
    if !is_there(c)? {
        return Ok(None);
    }
    let sql = format!("SELECT {COLUMNS} FROM experiments WHERE id=$1");
    Ok(c.query_opt(&sql, &[&id])?.map(|r| from_row(&r)))
}

pub(crate) fn list<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    limit: u32,
) -> Result<Vec<ExperimentRecord>> {
    if !is_there(c)? {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {COLUMNS} FROM experiments WHERE run_id=$1 ORDER BY started_at DESC, id DESC LIMIT $2"
    );
    let rows = c.query(&sql, &[&run_id, &i64::from(limit)])?;
    Ok(rows.iter().map(from_row).collect())
}
