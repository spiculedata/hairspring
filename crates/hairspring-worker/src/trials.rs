//! Sending a run's per-trial records to the server in batches that fit its request limits.
use hairspring_engine::trial_log::TrialReport;

/// Most records in one request (the server refuses more).
pub const MAX_TRIALS_PER_REQUEST: usize = 256;
/// Most catalog rows in the records of one request (the server refuses more).
pub const MAX_CATALOG_ROWS_PER_REQUEST: usize = 16 * 1024;
/// Most bytes of JSON for the records in one request. The server's body limit is 2 MiB; this leaves room for the
/// envelope.
pub const MAX_REQUEST_RECORD_BYTES: usize = 1536 * 1024;

/// Splits `reports` into consecutive runs that each fit one request. A single record is never split; one that is
/// alone over the limit is sent alone and left for the server to refuse.
pub fn request_batches(reports: &[TrialReport]) -> Vec<&[TrialReport]> {
    let mut out = Vec::new();
    let (mut start, mut bytes, mut rows) = (0usize, 0usize, 0usize);
    for (i, r) in reports.iter().enumerate() {
        // Serialising can only fail for a map with non-string keys; a record has none.
        let size = serde_json::to_vec(r).map_or(0, |v| v.len() + 1);
        let full = i - start >= MAX_TRIALS_PER_REQUEST
            || bytes + size > MAX_REQUEST_RECORD_BYTES
            || rows + r.catalog.len() > MAX_CATALOG_ROWS_PER_REQUEST;
        if i > start && full {
            out.push(&reports[start..i]);
            (start, bytes, rows) = (i, 0, 0);
        }
        bytes += size;
        rows += r.catalog.len();
    }
    if start < reports.len() {
        out.push(&reports[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::trial_log::ReportedVerdict;
    use hairspring_props::{AssertKind, CatalogRow, CatalogUpdate};

    fn report(seq: u64, detail_bytes: usize) -> TrialReport {
        TrialReport {
            seq,
            seed: seq,
            verdict: ReportedVerdict::Pass,
            reason: String::new(),
            exit_code: Some(0),
            signal: None,
            behaviour_hash: None,
            schedule_fp: None,
            syscalls: 0,
            work_ops: 0,
            elapsed_ms: 0,
            catalog: Vec::new(),
            digest: vec![1, 0, 0, 0],
            detail: (detail_bytes > 0).then(|| "x".repeat(detail_bytes)),
            output: None,
            kept_dropped: false,
        }
    }

    fn lengths(reports: &[TrialReport]) -> Vec<usize> {
        request_batches(reports).iter().map(|b| b.len()).collect()
    }

    #[test]
    fn small_records_are_batched_by_count() {
        let reports: Vec<_> = (0..600).map(|i| report(i, 0)).collect();
        assert_eq!(lengths(&reports), vec![256, 256, 88]);
    }

    #[test]
    fn big_records_are_batched_by_size_and_every_batch_fits() {
        let reports: Vec<_> = (0..20).map(|i| report(i, 200 * 1024)).collect();
        let batches = request_batches(&reports);
        assert!(batches.len() > 1);
        for b in &batches {
            let body = serde_json::to_vec(
                &serde_json::json!({"worker_id": "wrk_0123456789abcdef", "trials": b}),
            )
            .unwrap();
            assert!(body.len() < 2 * 1024 * 1024, "{} bytes", body.len());
        }
        assert_eq!(batches.iter().map(|b| b.len()).sum::<usize>(), 20);
    }

    #[test]
    fn order_is_kept_and_nothing_is_lost_or_repeated() {
        let reports: Vec<_> = (0..700)
            .map(|i| report(i, if i % 50 == 0 { 100 * 1024 } else { 0 }))
            .collect();
        let seqs: Vec<u64> = request_batches(&reports)
            .iter()
            .flat_map(|b| b.iter().map(|r| r.seq))
            .collect();
        assert_eq!(seqs, (0..700).collect::<Vec<_>>());
    }

    /// An id can have a row from a trial that did not decide it and one from a trial that did.
    #[test]
    fn a_request_holds_no_more_catalog_rows_than_the_server_takes() {
        let half = MAX_CATALOG_ROWS_PER_REQUEST as u32 / 2;
        let sizes = |rows: [u32; 3]| {
            let reports: Vec<_> = (0..)
                .zip(rows)
                .map(|(seq, n)| TrialReport {
                    catalog: (0..n)
                        .map(|idx| CatalogUpdate {
                            idx,
                            row: CatalogRow {
                                id: idx.to_string(),
                                kind: AssertKind::Always,
                                msg: String::new(),
                                loc: None,
                                decided: seq > 0,
                            },
                        })
                        .collect(),
                    ..report(seq, 0)
                })
                .collect();
            lengths(&reports)
        };
        assert_eq!(sizes([half, half, 0]), [3]);
        assert_eq!(sizes([half, half + 1, 0]), [1, 2]);
    }

    #[test]
    fn no_records_means_no_requests() {
        assert!(request_batches(&[]).is_empty());
    }
}
