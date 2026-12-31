//! One record that the server cannot take costs that record and no other. It is stored as a marked stand-in, counts for
//! nothing, and a run that holds one never ends as passed.
mod common;

use common::*;
use hairspring_engine::report::RunOutcome;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_props::{AssertKind, Loc, TrialDigest};
use hairspring_service::{
    RunCompletion, Service, ServiceConfig, ServiceError, TrialQuery, ROW_REFUSED_REASON,
};
use hairspring_store::{RunState, Store, TrialRecord};

const HUGE: u64 = u64::MAX;

/// Four passing trials: the first brings the id `a.id`, the third `b.id`, the fourth uses both.
fn four() -> Vec<TrialReport> {
    let mut rec = Recorder::new();
    let a = props("a.id", AssertKind::Always, 3, 0);
    let b = props("b.id", AssertKind::Always, 2, 0);
    let both = props_multi(&[
        ("a.id", AssertKind::Always, "", 1, 0),
        ("b.id", AssertKind::Always, "", 1, 0),
    ]);
    vec![
        rec.pass(1, &a),
        rec.pass(2, &a),
        rec.pass(3, &b),
        rec.pass(4, &both),
    ]
}

fn trials(store: &dyn Store, run: &str) -> Vec<TrialRecord> {
    store.list_trials(run, None, 100).unwrap()
}

fn is_refused(t: &TrialRecord) -> bool {
    t.reason.starts_with(ROW_REFUSED_REASON)
}

fn refused_seqs(store: &dyn Store, run: &str) -> Vec<u64> {
    let all = trials(store, run);
    all.iter()
        .filter(|t| is_refused(t))
        .map(|t| t.seq)
        .collect()
}

#[test]
fn a_bad_row_is_stored_as_a_stand_in_and_the_others_as_they_are() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[1].work_ops = HUGE;
    reports[1].verdict = ReportedVerdict::Violation;
    reports[1].reason = "it broke".into();
    reports[1].output = Some(r#"{"stdout":"x","stderr":""}"#.into());
    let got = svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!((got.inserted, got.duplicates, got.refused), (4, 0, 1));
    let rows = trials(&*store, &job.run_id);
    assert_eq!(rows.len(), 4);
    assert!([0, 2, 3]
        .iter()
        .all(|i| rows[*i].rated && !is_refused(&rows[*i])));
    let bad = &rows[1];
    assert_eq!(
        (bad.seq, bad.seed, bad.verdict.as_str()),
        (1, 2, "violation")
    );
    assert!(
        bad.reason.contains("a counter is out of range"),
        "{}",
        bad.reason
    );
    assert!(
        bad.reason.ends_with("Worker's reason: it broke"),
        "{}",
        bad.reason
    );
    assert!(!bad.rated && !bad.claimable && bad.output_ref.is_none() && bad.detail_ref.is_none());
    assert_eq!((bad.work_ops, bad.syscalls, bad.exit_code), (0, 0, None));
    assert!(TrialDigest::decode(&bad.digest).unwrap().flags.excluded);
    let page = svc
        .trial_page(&job.run_id, &TrialQuery::default())
        .unwrap()
        .unwrap();
    let shown: Vec<bool> = page.trials.iter().map(|t| t.refused).collect();
    assert_eq!(shown, [false, true, false, false]);
}

#[test]
fn a_reason_that_cannot_be_shown_is_left_out_and_a_pass_its_digest_denies_is_unusable() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[0].reason = "a\u{1b}[31m\u{202e}b".into();
    let mut digest = TrialDigest::decode(&reports[1].digest).unwrap();
    digest.flags.inconclusive = true;
    reports[1].digest = digest.encode();
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    let rows = trials(&*store, &job.run_id);
    assert!(is_refused(&rows[0]) && !rows[0].reason.contains('\u{1b}'));
    assert!(
        !rows[0].reason.contains("Worker's reason"),
        "{}",
        rows[0].reason
    );
    assert_eq!(rows[0].verdict.as_str(), "pass");
    assert_eq!(rows[1].verdict.as_str(), "unusable");
}

#[test]
fn a_long_reason_of_a_refused_row_is_cut_to_what_a_row_may_hold() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[0].reason = "r".repeat(500);
    reports[0].work_ops = HUGE;
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    let row = &trials(&*store, &job.run_id)[0];
    assert!(is_refused(row));
    assert_eq!(row.reason.chars().count(), 500);
}

#[test]
fn a_bad_row_that_brings_an_id_costs_no_later_row() {
    // One batch, and a batch for each row; each sent twice.
    for size in [4, 1] {
        let (svc, store, engine) = setup();
        let job = lease_with_budget(&svc, &engine, &local(), 4);
        let mut reports = four();
        reports[0].elapsed_ms = HUGE;
        for batch in reports.chunks(size).chain(reports.chunks(size)) {
            svc.ingest_trials(&job.job_id, &local(), batch).unwrap();
        }
        assert_eq!(refused_seqs(&*store, &job.run_id), [0], "{size}");
        let held = store.get_catalog(&job.run_id).unwrap();
        let ids: Vec<_> = held.iter().map(|c| c.prop_id.as_str()).collect();
        assert_eq!(ids, ["a.id", "b.id"], "{size}");
    }
}

#[test]
fn rows_that_need_an_id_that_was_itself_refused_are_refused_too_and_no_id_is_mistaken() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[0].catalog[0].row.id = "a\u{1}b".into();
    for one in reports {
        svc.ingest_trials(&job.job_id, &local(), &[one]).unwrap();
    }
    assert_eq!(refused_seqs(&*store, &job.run_id), [0, 1, 2, 3]);
    assert!(
        store.get_catalog(&job.run_id).unwrap().is_empty(),
        "the gap is never filled"
    );
    // The first new id is good, the second is not: only the rows that use the second are refused.
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[2].catalog[0].row.id = "a\u{1}b".into();
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!(refused_seqs(&*store, &job.run_id), [2, 3]);
    let held = store.get_catalog(&job.run_id).unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].prop_id, "a.id");
}

#[test]
fn a_line_number_the_store_cannot_hold_costs_only_the_records_that_need_it() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[2].catalog[0].row.loc = Some(Loc {
        file: "f.c".into(),
        line: i64::MAX as u64 + 1,
        func: None,
    });
    reports[1].verdict = ReportedVerdict::Violation;
    let got = svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!((got.inserted, got.refused), (4, 2));
    assert_eq!(refused_seqs(&*store, &job.run_id), [2, 3]);
    let reason = &trials(&*store, &job.run_id)[2].reason;
    assert!(reason.contains("line number"), "{reason}");
    finish(&svc, &job, &local(), passed(4, Some(4)));
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert_eq!(run.state, RunState::Failed, "the violation was kept");
    // The largest that fits is no reason to refuse anything.
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    reports[2].catalog[0].row.loc.as_mut().unwrap().line = i64::MAX as u64;
    let got = svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!((got.inserted, got.refused), (4, 0));
}

#[test]
fn a_wrong_number_or_seed_still_refuses_the_whole_batch() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, &local(), 4);
    for forge in [
        |r: &mut TrialReport| r.seq = 9,
        |r: &mut TrialReport| r.seed = 99,
    ] {
        let mut reports = four();
        reports[0].work_ops = HUGE;
        forge(&mut reports[3]);
        let err = svc
            .ingest_trials(&job.job_id, &local(), &reports)
            .unwrap_err();
        assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err}");
        assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
    }
}

#[test]
fn sending_a_batch_again_changes_nothing() {
    let (svc, _store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[0].work_ops = HUGE;
    svc.ingest_trials(&job.job_id, &local(), &reports[..2])
        .unwrap();
    svc.ingest_trials(&job.job_id, &local(), &reports[2..])
        .unwrap();
    let again = svc
        .ingest_trials(&job.job_id, &local(), &reports[..2])
        .unwrap();
    assert_eq!((again.inserted, again.duplicates, again.refused), (0, 2, 1));
}

#[test]
fn a_worker_cannot_send_the_reserved_text_as_its_own() {
    let (svc, store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[1].reason = format!("{ROW_REFUSED_REASON}forged");
    let got = svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!(got.refused, 1);
    let row = &trials(&*store, &job.run_id)[1];
    assert!(
        is_refused(row) && !row.reason.contains("forged"),
        "{}",
        row.reason
    );
}

#[test]
fn a_refused_row_keeps_its_mark_when_the_digest_allowance_is_used_up() {
    let (svc, store, engine) = setup();
    let svc = svc.with_config(ServiceConfig {
        digest_bytes_per_run: 1,
        ..ServiceConfig::default()
    });
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[1].work_ops = HUGE;
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!(refused_seqs(&*store, &job.run_id), [1]);
}

/// Runs a sweep of four whose rows `spoil` changes, says `outcome` of it, and gives the run as stored.
fn ended(
    outcome: RunOutcome,
    spoil: impl Fn(&mut Vec<TrialReport>),
) -> (Service, hairspring_store::RunRecord) {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, &local(), 4);
    let mut reports = four();
    spoil(&mut reports);
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    finish(&svc, &job, &local(), outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    (svc, run)
}

#[test]
fn a_run_with_a_refused_row_is_not_passed_and_says_how_many_and_why() {
    let (svc, whole) = ended(passed(4, Some(4)), |_| {});
    assert_eq!(whole.state, RunState::Passed);
    assert!(svc.outcome(&whole.id).unwrap().unwrap().warnings.is_empty());

    for verdict in [ReportedVerdict::Pass, ReportedVerdict::Cut] {
        let (svc, run) = ended(passed(4, Some(4)), |r| {
            r[1].work_ops = HUGE;
            r[1].verdict = verdict;
            r[3].elapsed_ms = HUGE;
        });
        assert_eq!(run.state, RunState::Inconclusive, "{verdict:?}");
        assert!(run.ingest_incomplete, "no claim that nothing is missing");
        let completion = svc.completion_for(&run).unwrap();
        assert_eq!(completion, RunCompletion::RowsRefused);
        assert!(!completion.allows_unmet(true));
        let page = svc
            .property_page(&run.id, &Default::default(), None)
            .unwrap()
            .unwrap();
        let notes = page.notes.join("\n");
        assert!(
            notes.contains("not stored as their worker sent them"),
            "{notes}"
        );
        assert!(!notes.contains("ended early"), "{notes}");
        let view = svc.get_run(&run.id).unwrap().unwrap();
        assert!(
            view.sweep.is_none(),
            "no rate over trials that count only when they fail"
        );
        let said = svc.outcome(&run.id).unwrap().unwrap().warnings.join("\n");
        assert!(
            said.contains("2 of 4 trials") && said.contains("trial 1"),
            "{said}"
        );
        assert!(said.contains("a counter is out of range"), "{said}");
    }
}

/// As an accepted violation would: the program cannot hide its finding behind a field the server refuses.
#[test]
fn a_violation_in_a_refused_row_fails_a_run_the_worker_calls_passed() {
    let (_, run) = ended(passed(4, Some(4)), |r| {
        r[1].work_ops = HUGE;
        r[1].verdict = ReportedVerdict::Violation;
        r[1].reason = "it broke".into();
    });
    assert_eq!(run.state, RunState::Failed);
}

#[test]
fn a_run_whose_every_row_was_refused_tested_nothing() {
    let (_, run) = ended(passed(4, Some(4)), |rows| {
        rows.iter_mut().for_each(|r| r.work_ops = HUGE);
    });
    assert_eq!(run.state, RunState::Error, "{:?}", run.error);
}

/// A run may carry 20 warnings. A worker that sends as many does not push the server's own off the end.
#[test]
fn the_warning_about_refused_rows_comes_before_all_the_workers_own() {
    let outcome = RunOutcome {
        warnings: (0..20).map(|n| format!("worker's {n}")).collect(),
        ..passed(4, Some(4))
    };
    let (svc, run) = ended(outcome, |r| r[1].work_ops = HUGE);
    let said = svc.outcome(&run.id).unwrap().unwrap().warnings;
    assert_eq!(said.len(), 20);
    assert!(said[0].contains("not stored as sent"), "{said:?}");
    assert_eq!((&*said[1], &*said[19]), ("worker's 0", "worker's 18"));
}

/// A trial that the run's own limit cut short is no reason to doubt a run, but one that was not stored as sent is.
#[test]
fn a_refused_row_that_its_worker_calls_cut_does_not_leave_the_run_passed() {
    for (spoiled, state) in [(false, RunState::Passed), (true, RunState::Inconclusive)] {
        let (svc, store, engine) = setup();
        let job = lease_with_budget(&svc, &engine, &local(), 4);
        let mut reports = four();
        reports[1].verdict = ReportedVerdict::Cut;
        if spoiled {
            reports[1].work_ops = HUGE;
        }
        svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
        finish(&svc, &job, &local(), passed(4, Some(4)));
        let run = store.get_run(&job.run_id).unwrap().unwrap();
        assert_eq!(run.state, state, "refused: {spoiled}");
    }
}

#[test]
fn a_refused_row_of_an_earlier_attempt_says_nothing_of_the_later_one() {
    let (svc, _store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 4);
    let mut reports = four();
    reports[1].work_ops = HUGE;
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    svc.fail(&job.job_id, &local(), "interrupted").unwrap();
    let again = svc.lease(&local()).unwrap().expect("requeued");
    assert_eq!(again.run_id, job.run_id);
    finish(&svc, &again, &local(), passed(4, None));
    let outcome = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
}
