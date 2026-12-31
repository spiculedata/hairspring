//! The rows a search of kept output walks, on PostgreSQL. See [`TrialOutputRow`].
use crate::pg_trials::after_bound;
use crate::trials::{KeptState, TrialOutputRow, TrialVerdict};
use crate::types::Result;
use postgres::Client;

pub(crate) fn list(
    c: &mut Client,
    run_id: &str,
    after: Option<u64>,
    limit: u32,
) -> Result<Vec<TrialOutputRow>> {
    let (after, limit) = (after_bound(after), i64::from(limit));
    Ok(c.query(
        "SELECT seq, seed, verdict, rated, degraded, report_missing, kept, output_ref FROM trials \
         WHERE run_id=$1 AND seq>$2 ORDER BY seq LIMIT $3",
        &[&run_id, &after, &limit],
    )?
    .iter()
    .map(|r| {
        let (verdict, kept): (String, String) = (r.get(2), r.get(6));
        TrialOutputRow {
            seq: r.get::<_, i64>(0) as u64,
            seed: r.get::<_, i64>(1) as u64,
            verdict: TrialVerdict::parse(&verdict).unwrap_or(TrialVerdict::Infra),
            rated: r.get(3),
            degraded: r.get(4),
            report_missing: r.get(5),
            kept: KeptState::parse(&kept).unwrap_or(KeptState::NotKept),
            output_ref: r.get(7),
        }
    })
    .collect())
}
