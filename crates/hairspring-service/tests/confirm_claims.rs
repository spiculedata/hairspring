//! A run's claim uses the recorded check results only. A failure with no checks, or checks that do not reach confirmed,
//! gets no sentence; one the checks confirm gets the environment-pinned wording; and the words the rules forbid never
//! appear.
mod common;

use common::fixture::*;
use common::*;
use hairspring_core::bundle::Bundle;
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus};
use hairspring_engine::trial_log::TrialReport;
use hairspring_props::claim_text::{BuildRecord, Label, SeedSelection};
use hairspring_service::{PropertyPage, PropertyQuery, RunCompletion, Service};
use hairspring_store::{NewFailure, RunState, Store};
use std::sync::Arc;

fn declared() -> Label {
    Label {
        build: BuildRecord {
            instrumented: false,
            behaviour_changes: false,
        },
        knowledge: Some(vec![]),
        seed_selection: SeedSelection::Blind,
    }
}

/// The run of `trial_set` (seed 3 fails `b.broken`) reported by a trusted remote worker, with a stored failure for seed 3.
struct Rig {
    svc: Service,
    store: Arc<dyn Store>,
    run_id: String,
    failure_id: String,
}

fn rig() -> Rig {
    rig_with(|_| {})
}

/// The same run, with `spoil` applied to what the worker sends.
fn rig_with(spoil: impl Fn(&mut Vec<TrialReport>)) -> Rig {
    let (svc, store, engine) = setup();
    let (remote, secret) = svc.register_remote_worker("remote", "{}").unwrap();
    svc.set_worker_trust(&remote.id, true).unwrap();
    let job = lease_with_budget(&svc, &engine, &remote.id, 6);
    let mut reports = trial_set(&mut Recorder::new());
    spoil(&mut reports);
    svc.ingest_trials_with_secret(&job.job_id, &remote.id, Some(&secret), &reports)
        .unwrap();
    finish(&svc, &job, &remote.id, passed(6, Some(6)));
    let bundle = Bundle::new(3, "t", vec![])
        .with_target("lock-lease")
        .with_param("sched_seed", "3")
        .encode();
    let failure = store
        .add_failure(
            &NewFailure {
                run_id: job.run_id.clone(),
                target: "lock-lease".into(),
                message: "m".into(),
                original_len: 1,
                shrunk_len: 1,
                bundle_hash: store.put_blob(bundle.as_bytes()).unwrap(),
                steps_json: "[]".into(),
            },
            9,
        )
        .unwrap();
    Rig {
        svc,
        store,
        run_id: job.run_id,
        failure_id: failure.id,
    }
}

fn pass(kind: CheckKind) -> CheckResult {
    CheckResult::new(kind, CheckStatus::Pass)
        .with_counts(1, 0, 0)
        .with_times(1, 2)
}

fn rerun(pinned: bool) -> CheckResult {
    let r = pass(CheckKind::SameSeedRerun);
    if pinned {
        r.with_environment("host.container", "none")
    } else {
        r
    }
}

fn skipped(kind: CheckKind) -> CheckResult {
    CheckResult::new(kind, CheckStatus::Skipped)
        .with_detail("skipped", "cancelled")
        .with_times(7, 7)
}

fn replay(pinned: bool) -> CheckResult {
    let r = pass(CheckKind::BundleReplay).with_detail("environment_changed", "false");
    if pinned {
        r.with_environment("host.container", "none")
    } else {
        r
    }
}

fn page(rig: &Rig) -> PropertyPage {
    rig.svc
        .property_page(&rig.run_id, &PropertyQuery::default(), Some(&declared()))
        .unwrap()
        .unwrap()
}

fn record(rig: &Rig, trusted: bool, checks: &[CheckResult]) {
    rig.svc
        .record_confirmation(&rig.failure_id, "cli-1", trusted, checks)
        .unwrap();
}

#[test]
fn a_failure_with_no_checks_makes_no_claim() {
    let rig = rig();
    let p = page(&rig);
    assert!(!p.claim.allowed);
    assert_eq!(p.claim.text, None);
    assert!(p.claim.caveats.contains(&"single_run"));
}

#[test]
fn confirming_checks_open_the_claim_with_the_environment_pinned_wording() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    let p = page(&rig);
    assert!(p.claim.allowed, "{:?}", p.claim.withheld);
    let text = p.claim.text.as_deref().expect("a sentence");
    assert!(
        text.starts_with(
            "Reproduced (confirmed): a property failed in seed 3 under the recorded environment;"
        ),
        "{text}"
    );
    assert!(!p.claim.caveats.contains(&"environment_not_pinned"));
}

#[test]
fn checks_without_a_recorded_environment_say_the_environment_is_not_pinned() {
    let rig = rig();
    record(&rig, true, &[rerun(false), replay(false)]);
    let p = page(&rig);
    let text = p.claim.text.as_deref().expect("a sentence");
    assert!(text.contains("environment not pinned"), "{text}");
    assert!(p.claim.caveats.contains(&"environment_not_pinned"));
}

#[test]
fn a_verified_failure_says_verified() {
    let rig = rig();
    record(
        &rig,
        true,
        &[rerun(true), replay(true), pass(CheckKind::StrictVerify)],
    );
    let text = page(&rig).claim.text.expect("a sentence");
    assert!(text.starts_with("Reproduced (verified):"), "{text}");
}

#[test]
fn reruns_alone_do_not_reach_the_claim() {
    let rig = rig();
    record(&rig, true, &[pass(CheckKind::SameSeedRerun)]);
    let p = page(&rig);
    assert!(!p.claim.allowed);
    assert_eq!(p.claim.text, None);
}

#[test]
fn checks_that_say_not_reproducible_withdraw_the_claim() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    assert!(page(&rig).claim.text.is_some());
    let miss = CheckResult::new(CheckKind::SameSeedRerun, CheckStatus::Fail)
        .with_counts(0, 3, 0)
        .with_times(5, 6);
    record(&rig, true, &[miss]);
    let p = page(&rig);
    assert_eq!(
        p.claim.text, None,
        "the newest rerun check says it did not repeat"
    );
    assert!(!p.claim.allowed);
}

#[test]
fn a_control_that_still_fails_withdraws_the_claim() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    let control = CheckResult::new(CheckKind::FixedControl, CheckStatus::Fail)
        .with_counts(0, 1, 0)
        .with_times(5, 6);
    record(&rig, true, &[control]);
    let p = page(&rig);
    assert_eq!(p.claim.text, None);
}

#[test]
fn checks_from_an_untrusted_runner_never_open_the_claim() {
    let rig = rig();
    record(&rig, false, &[rerun(true), replay(true)]);
    let p = page(&rig);
    assert!(!p.claim.allowed);
    assert_eq!(p.claim.text, None);
    assert!(
        p.claim
            .withheld
            .iter()
            .any(|w| w.contains("no reproduction on a trusted worker")),
        "{:?}",
        p.claim.withheld
    );
}

#[test]
fn no_generated_sentence_uses_the_forbidden_words() {
    let rig = rig();
    record(
        &rig,
        true,
        &[rerun(true), replay(true), pass(CheckKind::StrictVerify)],
    );
    let text = page(&rig).claim.text.unwrap().to_lowercase();
    for word in ["found", "discovered", "unassisted"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let _ = &rig.store;
}

#[test]
fn an_untrusted_runners_checks_and_a_trusted_runners_control_do_not_open_the_claim() {
    let rig = rig();
    record(
        &rig,
        false,
        &[rerun(true), replay(true), pass(CheckKind::StrictVerify)],
    );
    record(&rig, true, &[pass(CheckKind::FixedControl)]);
    let p = page(&rig);
    assert!(!p.claim.allowed, "{:?}", p.claim.withheld);
    assert_eq!(p.claim.text, None);
}

#[test]
fn a_trusted_confirmation_still_opens_the_claim_beside_an_untrusted_one() {
    let rig = rig();
    record(&rig, false, &[rerun(true), replay(true)]);
    record(&rig, true, &[rerun(true), replay(true)]);
    assert!(page(&rig).claim.allowed);
}

#[test]
fn a_cancelled_confirmation_after_a_confirmed_one_leaves_it_confirmed() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    record(
        &rig,
        true,
        &[
            skipped(CheckKind::SameSeedRerun),
            skipped(CheckKind::BundleReplay),
        ],
    );
    let checks = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    assert_eq!(checks.finding, "confirmed");
    assert!(checks.environment_pinned);
    let text = page(&rig).claim.text.expect("a sentence");
    assert!(text.starts_with("Reproduced (confirmed):"), "{text}");
}

#[test]
fn an_old_strict_verify_does_not_lift_a_newer_confirmation_to_verified() {
    let rig = rig();
    record(
        &rig,
        true,
        &[rerun(true), replay(true), pass(CheckKind::StrictVerify)],
    );
    record(&rig, true, &[rerun(true), replay(true)]);
    let checks = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    assert_eq!(checks.finding, "confirmed");
    let text = page(&rig).claim.text.expect("a sentence");
    assert!(text.starts_with("Reproduced (confirmed):"), "{text}");
}

#[test]
fn reruns_and_a_replay_from_different_confirmations_do_not_pin_the_environment() {
    let rig = rig();
    record(&rig, true, &[replay(true)]);
    record(&rig, true, &[rerun(true)]);
    let checks = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    assert_eq!(checks.finding, "rerun_repeated");
    assert!(!checks.environment_pinned);
    assert_eq!(page(&rig).claim.text, None);
}

#[test]
fn the_finding_names_the_confirmation_it_comes_from() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    record(&rig, true, &[skipped(CheckKind::SameSeedRerun)]);
    let checks = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    let from = checks.confirmation_id.clone().expect("a confirmation");
    let first = checks.checks.iter().find(|c| c.kind == "bundle_replay");
    assert_eq!(first.map(|c| c.confirmation_id.clone()), Some(from));
}

#[test]
fn a_newer_confirmation_without_an_answer_leaves_the_claim_as_it_was() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    let before = page(&rig).claim.text.expect("a sentence");
    let no_answer = |kind| CheckResult::new(kind, CheckStatus::Inconclusive).with_times(50, 60);
    record(
        &rig,
        true,
        &[
            no_answer(CheckKind::SameSeedRerun),
            no_answer(CheckKind::BundleReplay),
        ],
    );
    assert_eq!(page(&rig).claim.text, Some(before));
}

/// The same table as the engine's own test, through the store in use (SQLite, or PostgreSQL when the tests are given one).
#[test]
fn a_newer_stored_confirmation_moves_each_state_as_the_table_says() {
    use CheckKind::{BundleReplay, FixedControl, SameSeedRerun, StrictVerify};
    let rig = rig();
    let kinds = [SameSeedRerun, BundleReplay, FixedControl, StrictVerify];
    let checks = |marks: &[&str], at: i64| -> Vec<CheckResult> {
        let asked = kinds
            .into_iter()
            .zip(marks)
            .filter(|(_, mark)| **mark != ".");
        let checks = asked.map(|(kind, mark)| match *mark {
            "+" => CheckResult::new(kind, CheckStatus::Pass).with_times(at, at),
            "-" => CheckResult::new(kind, CheckStatus::Fail)
                .with_counts(0, 1, 0)
                .with_times(at, at),
            "o" => CheckResult::new(kind, CheckStatus::Inconclusive)
                .with_detail("other_failure", "exit 4, not exit 3")
                .with_times(at, at),
            _ => CheckResult::new(kind, CheckStatus::Inconclusive).with_times(at, at),
        });
        checks.collect()
    };
    let states = [
        ("C", "candidate", ["?", "+", ".", "."]),
        ("R", "rerun_repeated", ["+", ".", ".", "."]),
        ("K", "confirmed", ["+", "+", ".", "."]),
        ("V", "verified", ["+", "+", ".", "+"]),
        ("N", "not_reproducible", ["-", ".", ".", "."]),
        ("F", "control_failed", ["+", "+", "-", "."]),
    ];
    let name = |letter: &str| states.iter().find(|s| s.0 == letter).unwrap().1;
    let bundle_hash = rig.store.put_blob(b"b").unwrap();
    let table = include_str!("../../hairspring-engine/tests/data/newer_confirmation.txt");
    let rows = table.lines().filter(|l| !l.starts_with('#'));
    let mut seen = 0;
    for (n, row) in rows.enumerate() {
        let words: Vec<&str> = row.split_whitespace().collect();
        for ((letter, before, earlier), after) in states.iter().zip(&words[3..]) {
            let failure = NewFailure {
                run_id: rig.run_id.clone(),
                target: "lock-lease".into(),
                message: format!("{n} {letter}"),
                original_len: 1,
                shrunk_len: 1,
                bundle_hash: bundle_hash.clone(),
                steps_json: "[]".into(),
            };
            let id = rig.store.add_failure(&failure, 9).unwrap().id;
            let store = |checks: &[CheckResult]| {
                let stored = rig.svc.record_confirmation(&id, "cli-1", true, checks);
                let newest = stored.unwrap().confirmation_id;
                (newest, rig.svc.failure_checks(&id).unwrap().unwrap())
            };
            assert_eq!(store(&checks(earlier, 1)).1.finding, *before);
            let (newest, now) = store(&checks(&words[..3], 5));
            assert_eq!(now.finding, name(after), "{before}, then {row}");
            let changed_nothing = now.confirmation_id.as_ref() != Some(&newest);
            assert_eq!(
                now.latest_without_answer.is_some(),
                changed_nothing,
                "{before}, then {row}"
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 43 * 6);
}

/// It neither hides that the other checks gave no answer, nor is its own missing answer taken for one of theirs.
#[test]
fn the_needed_faults_do_not_say_whether_a_confirmation_changed_anything() {
    use CheckStatus::{Inconclusive, Pass};
    for (others, needed, is_named) in [
        (Inconclusive, Pass, true),
        (Inconclusive, Inconclusive, true),
        (Pass, Inconclusive, false),
        (Pass, Pass, false),
    ] {
        let rig = rig();
        let check = |kind, status| match status {
            Pass => pass(kind),
            other => CheckResult::new(kind, other).with_times(1, 2),
        };
        let checks = [
            check(CheckKind::SameSeedRerun, others),
            check(CheckKind::BundleReplay, others),
            check(CheckKind::NeededFaults, needed),
        ];
        record(&rig, true, &checks);
        let now = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
        let said = now.latest_without_answer.is_some();
        assert_eq!(said, is_named, "{others:?}, {needed:?}");
    }
    let rig = rig();
    let alone = CheckResult::new(CheckKind::NeededFaults, Inconclusive).with_times(5, 5);
    record(&rig, true, &[alone]);
    let now = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    assert!(now.latest_without_answer.is_none());
}

/// Tries that change nothing fill a failure's room for checks many times over, and the finding still stands on its own.
#[test]
fn tries_that_change_nothing_never_push_out_the_confirmation_that_decides() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    let first = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    let none = |kind, at| CheckResult::new(kind, CheckStatus::Inconclusive).with_times(at, at);
    for at in 10..=10 + hairspring_store::MAX_CHECKS_PER_FAILURE as i64 {
        let some = pass(CheckKind::SameSeedRerun).with_times(at, at);
        record(&rig, true, &[some, none(CheckKind::BundleReplay, at)]);
    }
    let now = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
    assert!(now.checks.len() as u64 <= hairspring_store::MAX_CHECKS_PER_FAILURE);
    assert_eq!(
        (&now.finding, &now.confirmation_id),
        (&first.finding, &first.confirmation_id)
    );
    let newest = now.checks.last().map(|c| &c.confirmation_id);
    assert_eq!(now.latest_without_answer.as_ref(), newest);
    assert!(page(&rig).claim.allowed);
}

/// An untrusted runner's checks open no claim, also when the only trusted try gave no answer.
#[test]
fn a_trusted_try_without_an_answer_does_not_let_untrusted_checks_open_a_claim() {
    let rig = rig();
    record(&rig, false, &[rerun(true), replay(true)]);
    let none = CheckResult::new(CheckKind::SameSeedRerun, CheckStatus::Inconclusive);
    record(&rig, true, &[none.with_times(50, 60)]);
    let p = page(&rig);
    assert!(!p.claim.allowed);
    assert_eq!(p.claim.text, None);
}

#[test]
fn an_untrusted_newer_confirmation_cannot_withdraw_a_trusted_claim() {
    let rig = rig();
    record(&rig, true, &[rerun(true), replay(true)]);
    let miss = CheckResult::new(CheckKind::SameSeedRerun, CheckStatus::Fail)
        .with_counts(0, 3, 0)
        .with_times(50, 60);
    record(&rig, false, &[miss]);
    let p = page(&rig);
    assert!(p.claim.allowed, "{:?}", p.claim.withheld);
    assert!(p.claim.text.is_some());
}

#[test]
fn a_confirmation_that_ran_nothing_leaves_a_verified_claim_open() {
    let rig = rig();
    record(
        &rig,
        true,
        &[rerun(true), replay(true), pass(CheckKind::StrictVerify)],
    );
    let before = page(&rig).claim.text.expect("a sentence");
    assert!(before.starts_with("Reproduced (verified):"), "{before}");
    let not_run = CheckResult::new(CheckKind::BundleReplay, CheckStatus::Inconclusive)
        .with_detail("ran", "false")
        .with_detail("environment_changed", "true")
        .with_times(8, 8);

    record(&rig, true, &[not_run]);

    let p = page(&rig);
    assert!(p.claim.allowed, "{:?}", p.claim.withheld);
    assert_eq!(p.claim.text.as_deref(), Some(before.as_str()));
}

/// A confirmation goes by the failure and its bundle, not by the run's rows. It confirms the finding, and leaves the run
/// what it was: failed, with some trials not stored as sent, and with no claim.
#[test]
fn a_confirmation_confirms_a_finding_of_a_run_with_refused_rows_and_leaves_the_run_as_it_was() {
    // The refused row is another trial's, then the failing trial's own.
    for refused in [0, 2] {
        let rig = rig_with(|reports| reports[refused].work_ops = u64::MAX);
        let run_now = || {
            let run = rig.store.get_run(&rig.run_id).unwrap().unwrap();
            let p = page(&rig);
            assert_eq!(p.header.completion, RunCompletion::RowsRefused);
            (run.state, p.header.trials_rated, p.notes, run.error)
        };
        let before = run_now();
        assert_eq!(before.0, RunState::Failed);

        record(&rig, true, &[rerun(true), replay(true)]);

        let checks = rig.svc.failure_checks(&rig.failure_id).unwrap().unwrap();
        assert_eq!(checks.finding, "confirmed");
        assert_eq!(run_now(), before);
        // Trial data is missing, so there is no sentence about the run, whatever the confirmation says of its failure.
        let claim = page(&rig).claim;
        assert_eq!(claim.text, None);
        let why = claim.withheld.join("; ");
        assert!(why.contains("some trials were not stored as sent"), "{why}");
    }
}
