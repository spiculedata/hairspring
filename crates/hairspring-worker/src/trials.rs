//! Sending a run's per-trial records to the server in batches that fit its request limits.
use crate::CallError;
use hairspring_engine::trial_log::TrialReport;
use hairspring_props::CatalogUpdate;
use serde::Serialize;
use serde_json::{json, Value};

/// Most records in one request (the server refuses more).
pub const MAX_TRIALS_PER_REQUEST: usize = 256;
/// Most catalog rows in the records of one request (the server refuses more).
pub const MAX_CATALOG_ROWS_PER_REQUEST: usize = 16 * 1024;
/// Most bytes of JSON for the records in one request. The server's body limit is 2 MiB; this leaves room for the
/// envelope.
pub const MAX_REQUEST_RECORD_BYTES: usize = 1536 * 1024;

/// Most bytes in the body of one request (`MAX_BODY_BYTES` in `hairspring-server`).
const MAX_REQUEST_BODY_BYTES: usize = 2 * 1024 * 1024;

/// The size of `v` as JSON.
fn json_size<T: Serialize>(v: &T) -> usize {
    // Serialising can only fail for a map with non-string keys; a record has none.
    serde_json::to_vec(v).map_or(0, |v| v.len())
}

/// Splits `reports` into consecutive runs that each fit one request. A single record is never split here; one that is
/// alone over the limit is a batch of its own, and [`send_batch`] sends its catalog ahead.
pub fn request_batches(reports: &[TrialReport]) -> Vec<&[TrialReport]> {
    let mut out = Vec::new();
    let (mut start, mut bytes, mut rows) = (0usize, 0usize, 0usize);
    for (i, r) in reports.iter().enumerate() {
        let size = json_size(r) + 1;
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

/// Splits catalog rows, in order, into parts of at most [`MAX_REQUEST_RECORD_BYTES`] of JSON.
fn catalog_parts(rows: &[CatalogUpdate]) -> Vec<&[CatalogUpdate]> {
    let mut out = Vec::new();
    let (mut start, mut bytes) = (0usize, 0usize);
    for (i, row) in rows.iter().enumerate() {
        let size = json_size(row) + 1;
        if i > start && bytes + size > MAX_REQUEST_RECORD_BYTES {
            out.push(&rows[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += size;
    }
    if start < rows.len() {
        out.push(&rows[start..]);
    }
    out
}

type Posted = Result<(u16, String), CallError>;

/// Sends one batch of [`request_batches`] with `post`. A record that does not fit in a request has its catalog sent ahead
/// of it, in parts, which the server takes only whole and in order; the record then follows without a catalog.
pub(crate) fn send_batch(
    post: &dyn Fn(&Value) -> Posted,
    (worker_id, secret): (&str, &str),
    batch: &[TrialReport],
) -> Result<(), CallError> {
    let body = |trials: &[TrialReport]| json!({ "worker_id": worker_id, "worker_secret": secret, "trials": trials });
    let [big] = batch else {
        return post(&body(batch)).map(|_| ());
    };
    let room = MAX_REQUEST_BODY_BYTES.saturating_sub(json_size(&body(&[])));
    if json_size(big) <= room {
        return post(&body(batch)).map(|_| ());
    }
    // The catalog goes even when the rest turns out not to fit: later trials name its ids, and the server sees from the
    // number of trials that this one is missing.
    for part in catalog_parts(&big.catalog) {
        let (_, reply) = post(&json!({
            "worker_id": worker_id, "worker_secret": secret, "trials": [], "catalog": part,
        }))?;
        if !took_catalog(&reply) {
            return Err(CallError::Undeliverable(format!(
                "the property catalog of trial {} does not fit in one request, and this server is too old to take it in parts; \
                 upgrade the server",
                big.seq
            )));
        }
    }
    let rest = TrialReport {
        catalog: Vec::new(),
        ..big.clone()
    };
    let size = json_size(&rest);
    if size > room {
        return Err(CallError::Undeliverable(format!(
            "the record of trial {} is {size} bytes without its property catalog, over the {room} that \
             fit in one request",
            big.seq
        )));
    }
    post(&body(&[rest])).map(|_| ())
}

/// Whether the server says that it took catalog rows. One that does not know them ignores them and says nothing of them.
fn took_catalog(reply: &str) -> bool {
    serde_json::from_str::<Value>(reply).is_ok_and(|v| v["catalog_rows"].is_u64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::trial_log::ReportedVerdict;
    use hairspring_props::{AssertKind, CatalogRow};
    use std::cell::RefCell;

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

    /// A record whose catalog of `rows` rows takes about 1 KiB of JSON a row.
    fn with_catalog(rows: u32, digest_bytes: usize) -> TrialReport {
        TrialReport {
            catalog: (0..rows)
                .map(|idx| CatalogUpdate {
                    idx,
                    row: CatalogRow {
                        id: idx.to_string(),
                        kind: AssertKind::Always,
                        msg: "m".repeat(1024),
                        loc: None,
                        decided: true,
                    },
                })
                .collect(),
            digest: vec![1; digest_bytes],
            ..report(7, 0)
        }
    }

    /// The bodies sent for `big`, and the result, with a server that gives `reply`.
    fn sent(big: TrialReport, reply: &str) -> (Vec<Value>, Result<(), String>) {
        let bodies = RefCell::new(Vec::new());
        let post = |b: &Value| {
            assert!(b.to_string().len() <= MAX_REQUEST_BODY_BYTES);
            bodies.borrow_mut().push(b.clone());
            Ok((200, reply.to_string()))
        };
        let result = send_batch(&post, ("w", "s"), &[big]).map_err(|e| e.to_string());
        (bodies.into_inner(), result)
    }

    #[test]
    fn a_catalog_too_large_for_one_request_goes_ahead_in_parts() {
        let big = with_catalog(4096, 4);
        let (bodies, result) = sent(big.clone(), r#"{"ok":true,"catalog_rows":1}"#);
        assert_eq!(result, Ok(()));
        let (last, parts) = bodies.split_last().unwrap();
        assert!(parts.len() > 1, "{}", parts.len());
        let rows: Vec<Value> = parts
            .iter()
            .flat_map(|p| p["catalog"].as_array().unwrap().clone())
            .collect();
        assert_eq!(json!(rows), json!(big.catalog), "whole and in order");
        assert!(parts.iter().all(|p| p["trials"] == json!([])));
        let rest = TrialReport {
            catalog: Vec::new(),
            ..big
        };
        assert_eq!(last["trials"], json!([rest]));
    }

    #[test]
    fn a_record_that_fits_is_sent_as_it_is() {
        let small = with_catalog(1000, 4);
        let (bodies, result) = sent(small.clone(), r#"{"ok":true}"#);
        assert_eq!(result, Ok(()));
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["trials"], json!([small]));
        assert!(bodies[0].get("catalog").is_none());
    }

    #[test]
    fn a_server_that_ignores_the_parts_is_named_as_too_old() {
        let (bodies, result) = sent(with_catalog(4096, 4), r#"{"ok":true,"inserted":0}"#);
        assert_eq!(bodies.len(), 1, "nothing more is sent");
        let why = result.unwrap_err();
        assert!(
            why.contains("trial 7") && why.contains("upgrade the server"),
            "{why}"
        );
    }

    #[test]
    fn a_record_that_is_too_large_without_its_catalog_says_its_size_and_the_limit() {
        let (_, result) = sent(
            with_catalog(1, 1024 * 1024),
            r#"{"ok":true,"catalog_rows":1}"#,
        );
        let why = result.unwrap_err();
        let room = 2 * 1024 * 1024 - r#"{"worker_id":"w","worker_secret":"s","trials":[]}"#.len();
        assert!(why.contains("trial 7"), "{why}");
        assert!(why.contains(&format!("over the {room} that")), "{why}");
    }

    #[test]
    fn a_record_is_split_only_when_its_request_is_over_the_limit() {
        let mut big = with_catalog(1800, 4);
        let envelope = r#"{"worker_id":"w","worker_secret":"s","trials":[]}"#.len();
        big.reason = "r".repeat(MAX_REQUEST_BODY_BYTES - envelope - json_size(&big));
        let mut over = big.clone();
        over.reason.push('r');
        let (whole, _) = sent(big, r#"{"ok":true}"#);
        assert_eq!(whole.len(), 1);
        assert_eq!(whole[0].to_string().len(), MAX_REQUEST_BODY_BYTES);
        let (split, result) = sent(over, r#"{"ok":true,"catalog_rows":1}"#);
        assert_eq!(result, Ok(()));
        assert!(split.len() > 1 && split[0].get("catalog").is_some());
    }

    /// As `send_judged` does when the server fails: the whole record again, from the first part.
    #[test]
    fn a_record_whose_second_part_failed_is_sent_again_from_the_first() {
        let big = with_catalog(4096, 4);
        let bodies = RefCell::new(Vec::new());
        let post = |b: &Value| {
            bodies.borrow_mut().push(b.clone());
            match bodies.borrow().len() {
                2 => Err(CallError::Status(503, String::new())),
                _ => Ok((200, r#"{"ok":true,"catalog_rows":1}"#.to_string())),
            }
        };
        let batch = [big];
        let failed = send_batch(&post, ("w", "s"), &batch).unwrap_err();
        assert!(failed.transient(), "{failed}");
        let again = send_batch(&post, ("w", "s"), &batch);
        assert!(again.is_ok(), "{:?}", again.err().map(|e| e.to_string()));
        let bodies = bodies.borrow();
        assert_eq!(
            bodies[2..4],
            bodies[0..2],
            "the same parts in the same order"
        );
        assert_eq!(bodies.last().unwrap()["trials"][0]["seq"], json!(7));
    }

    #[test]
    fn no_records_means_no_requests() {
        assert!(request_batches(&[]).is_empty());
    }
}
