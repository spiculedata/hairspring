//! Experiments on SQLite. See [`crate::experiments`].
use crate::experiments::{create_sql, ExperimentRecord, NewExperiment, COLUMNS};
use crate::sqlite_tx::write_tx;
use crate::types::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};

fn from_row(r: &Row<'_>) -> rusqlite::Result<ExperimentRecord> {
    Ok(ExperimentRecord {
        id: r.get(0)?,
        run_id: r.get(1)?,
        trial: r.get::<_, i64>(2)? as u64,
        who: r.get(3)?,
        request_json: r.get(4)?,
        started_at: r.get(5)?,
        finished_at: r.get(6)?,
        end_json: r.get(7)?,
    })
}

fn is_there(c: &Connection) -> Result<bool> {
    let sql =
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type='table' AND name='experiments')";
    Ok(c.query_row(sql, [], |r| r.get(0))?)
}

pub(crate) fn begin(c: &mut Connection, new: &NewExperiment, now: i64) -> Result<ExperimentRecord> {
    let record = ExperimentRecord::begun(new, now);
    let tx = write_tx(c)?;
    if !is_there(&tx)? {
        tx.execute_batch(&create_sql("INTEGER"))?;
    }
    tx.execute(
        "INSERT INTO experiments(id,run_id,trial,who,request_json,started_at) VALUES (?,?,?,?,?,?)",
        params![
            record.id,
            record.run_id,
            record.trial as i64,
            record.who,
            record.request_json,
            now
        ],
    )?;
    tx.commit()?;
    Ok(record)
}

pub(crate) fn end(c: &Connection, id: &str, end_json: &str, now: i64) -> Result<bool> {
    if !is_there(c)? {
        return Ok(false);
    }
    let changed = c.execute(
        "UPDATE experiments SET finished_at=?, end_json=? WHERE id=? AND finished_at IS NULL",
        params![now, end_json, id],
    )?;
    Ok(changed == 1)
}

pub(crate) fn get(c: &Connection, id: &str) -> Result<Option<ExperimentRecord>> {
    if !is_there(c)? {
        return Ok(None);
    }
    let sql = format!("SELECT {COLUMNS} FROM experiments WHERE id=?");
    Ok(c.query_row(&sql, [id], from_row).optional()?)
}

pub(crate) fn list(c: &Connection, run_id: &str, limit: u32) -> Result<Vec<ExperimentRecord>> {
    if !is_there(c)? {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {COLUMNS} FROM experiments WHERE run_id=? ORDER BY started_at DESC, id DESC LIMIT ?"
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(params![run_id, limit], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
