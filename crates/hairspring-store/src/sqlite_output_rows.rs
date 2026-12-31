//! The rows a search of kept output walks, on SQLite. See [`TrialOutputRow`].
use crate::sqlite_trials::after_bound;
use crate::trials::{KeptState, TrialOutputRow, TrialVerdict};
use crate::types::Result;
use rusqlite::{params, Connection};

pub(crate) fn list(
    conn: &Connection,
    run_id: &str,
    after: Option<u64>,
    limit: u32,
) -> Result<Vec<TrialOutputRow>> {
    let mut stmt = conn.prepare(
        "SELECT seq, seed, verdict, rated, degraded, report_missing, kept, output_ref FROM trials \
         WHERE run_id=? AND seq>? ORDER BY seq LIMIT ?",
    )?;
    let rows = stmt
        .query_map(params![run_id, after_bound(after), limit], |r| {
            let (verdict, kept): (String, String) = (r.get(2)?, r.get(6)?);
            Ok(TrialOutputRow {
                seq: r.get::<_, i64>(0)? as u64,
                seed: r.get::<_, i64>(1)? as u64,
                verdict: TrialVerdict::parse(&verdict).unwrap_or(TrialVerdict::Infra),
                rated: r.get(3)?,
                degraded: r.get(4)?,
                report_missing: r.get(5)?,
                kept: KeptState::parse(&kept).unwrap_or(KeptState::NotKept),
                output_ref: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
