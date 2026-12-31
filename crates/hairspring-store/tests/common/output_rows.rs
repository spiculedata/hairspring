//! The rows a search of kept output walks: what was kept for each trial, without its digest or its text.
use super::trials::{batch, leased, row, trial};
use hairspring_store::*;
use std::sync::Arc;

pub fn run_all_output_rows(make: &dyn Fn() -> Arc<dyn Store>) {
    output_rows_say_what_each_trial_kept_in_sequence_order(&*make());
    output_rows_page_and_belong_to_one_run(&*make());
}

fn output_rows_say_what_each_trial_kept_in_sequence_order(s: &dyn Store) {
    let (r, job) = leased(s, "w1");
    let mut kept = trial(1);
    kept.output = Some(b"{\"stdout\":\"a\",\"stderr\":\"\"}".to_vec());
    kept.verdict = TrialVerdict::Violation;
    // A seed above 2^63 is stored as its bit pattern and must read back as the same number.
    kept.seed = u64::MAX - 5;
    let mut detail_only = trial(2);
    detail_only.detail = Some(b"{}".to_vec());
    detail_only.degraded = true;
    let mut over = trial(3);
    over.output = Some(vec![b'x'; 200]);
    over.rated = false;
    over.report_missing = true;
    let mut b = batch(
        vec![row(0, "a.b", true)],
        vec![trial(0), kept, detail_only, over],
    );
    b.kept_bytes_cap = 100;
    s.ingest_trials(&job.id, "w1", true, &b, 20).unwrap();

    let rows = s.list_trial_output_rows(&r.id, None, 10).unwrap();
    let got: Vec<_> = rows
        .iter()
        .map(|t| (t.seq, t.seed, t.verdict, t.kept, t.output_ref.is_some()))
        .collect();
    assert_eq!(
        got,
        vec![
            (0, 100, TrialVerdict::Pass, KeptState::NotKept, false),
            (
                1,
                u64::MAX - 5,
                TrialVerdict::Violation,
                KeptState::Kept,
                true
            ),
            (2, 102, TrialVerdict::Pass, KeptState::Kept, false),
            (3, 103, TrialVerdict::Pass, KeptState::DroppedCap, false),
        ]
    );
    let flags: Vec<_> = rows
        .iter()
        .map(|t| (t.rated, t.degraded, t.report_missing))
        .collect();
    assert_eq!(
        flags,
        vec![
            (true, false, false),
            (true, false, false),
            (true, true, false),
            (false, false, true)
        ]
    );
    let blob = s.get_blob(rows[1].output_ref.as_deref().unwrap()).unwrap();
    assert_eq!(
        blob.as_deref(),
        Some(&b"{\"stdout\":\"a\",\"stderr\":\"\"}"[..])
    );
}

fn output_rows_page_and_belong_to_one_run(s: &dyn Store) {
    let (r, job) = leased(s, "w1");
    let trials = (0..5).map(trial).collect();
    s.ingest_trials(
        &job.id,
        "w1",
        true,
        &batch(vec![row(0, "a.b", true)], trials),
        20,
    )
    .unwrap();
    let seqs = |after, limit| -> Vec<u64> {
        s.list_trial_output_rows(&r.id, after, limit)
            .unwrap()
            .iter()
            .map(|t| t.seq)
            .collect()
    };
    assert_eq!(seqs(None, 2), vec![0, 1]);
    assert_eq!(seqs(Some(1), 2), vec![2, 3]);
    assert_eq!(seqs(Some(3), 2), vec![4]);
    assert!(seqs(Some(4), 2).is_empty());
    assert!(s
        .list_trial_output_rows("run_none", None, 10)
        .unwrap()
        .is_empty());
}
