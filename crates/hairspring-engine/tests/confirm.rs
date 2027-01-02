//! The confirmation pipeline's vocabulary: check results, the finding state derived from them, the request limits and
//! the logging guard.
use hairspring_engine::backend_info::BackendLimits;
use hairspring_engine::confirm::*;
use hairspring_props::claim_text::FindingState;
use std::collections::BTreeMap;

fn check(kind: CheckKind, status: CheckStatus) -> CheckResult {
    CheckResult::new(kind, status)
}

fn replay(status: CheckStatus, environment_changed: bool) -> CheckResult {
    check(CheckKind::BundleReplay, status)
        .with_detail("environment_changed", environment_changed.to_string())
}

fn status_of(checks: &[CheckResult]) -> FindingStatus {
    finding_status(checks)
}

#[test]
fn a_failure_with_no_checks_is_a_candidate() {
    assert_eq!(status_of(&[]), FindingStatus::Candidate);
}

#[test]
fn matching_reruns_alone_make_a_failure_rerun_repeated_not_confirmed() {
    let checks = [check(CheckKind::SameSeedRerun, CheckStatus::Pass)];
    assert_eq!(status_of(&checks), FindingStatus::RerunRepeated);
}

#[test]
fn reruns_and_a_replay_on_the_same_environment_confirm_it() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
    ];
    assert_eq!(status_of(&checks), FindingStatus::Confirmed);
}

#[test]
fn a_passing_strict_verify_on_top_of_that_verifies_it() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
        check(CheckKind::StrictVerify, CheckStatus::Pass),
    ];
    assert_eq!(status_of(&checks), FindingStatus::Verified);
}

#[test]
fn a_failed_strict_verify_leaves_it_confirmed() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
        check(CheckKind::StrictVerify, CheckStatus::Fail),
    ];
    assert_eq!(status_of(&checks), FindingStatus::Confirmed);
}

#[test]
fn a_strict_verify_without_the_earlier_checks_verifies_nothing() {
    let checks = [check(CheckKind::StrictVerify, CheckStatus::Pass)];
    assert_eq!(status_of(&checks), FindingStatus::Candidate);
}

#[test]
fn reruns_that_do_not_match_make_it_not_reproducible() {
    let checks = [check(CheckKind::SameSeedRerun, CheckStatus::Fail)];
    assert_eq!(status_of(&checks), FindingStatus::NotReproducible);
}

#[test]
fn a_replay_that_missed_on_an_unchanged_environment_makes_it_not_reproducible() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Fail, false),
    ];
    assert_eq!(status_of(&checks), FindingStatus::NotReproducible);
}

#[test]
fn a_replay_inconclusive_because_the_environment_differs_is_not_a_miss() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Inconclusive, true),
    ];
    assert_eq!(status_of(&checks), FindingStatus::RerunRepeated);
}

#[test]
fn inconclusive_reruns_prove_nothing() {
    let checks = [check(CheckKind::SameSeedRerun, CheckStatus::Inconclusive)];
    assert_eq!(status_of(&checks), FindingStatus::Candidate);
}

#[test]
fn a_control_that_still_fails_flags_the_finding() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
        check(CheckKind::FixedControl, CheckStatus::Fail),
    ];
    assert_eq!(status_of(&checks), FindingStatus::ControlFailed);
}

#[test]
fn a_clean_or_inconclusive_control_does_not_change_the_state() {
    for control in [CheckStatus::Pass, CheckStatus::Inconclusive] {
        let checks = [
            check(CheckKind::SameSeedRerun, CheckStatus::Pass),
            replay(CheckStatus::Pass, false),
            check(CheckKind::FixedControl, control),
        ];
        assert_eq!(status_of(&checks), FindingStatus::Confirmed, "{control:?}");
    }
}

#[test]
fn the_latest_check_of_a_kind_wins() {
    let checks = [
        check(CheckKind::SameSeedRerun, CheckStatus::Fail),
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
    ];
    assert_eq!(status_of(&checks), FindingStatus::RerunRepeated);
}

#[test]
fn only_confirmed_and_verified_findings_reach_the_claim_ladder() {
    let claimable = |s: FindingStatus| s.claim_state();
    assert_eq!(claimable(FindingStatus::Confirmed), FindingState::Confirmed);
    assert_eq!(claimable(FindingStatus::Verified), FindingState::Verified);
    for s in [
        FindingStatus::Candidate,
        FindingStatus::RerunRepeated,
        FindingStatus::NotReproducible,
        FindingStatus::ControlFailed,
    ] {
        assert_eq!(claimable(s), FindingState::SingleRun, "{s:?}");
    }
}

#[test]
fn the_environment_is_pinned_only_by_a_recorded_identity_that_still_matches() {
    let identity = |c: CheckResult| c.with_environment("host.container", "none");
    let pinned = [
        identity(check(CheckKind::SameSeedRerun, CheckStatus::Pass)),
        identity(replay(CheckStatus::Pass, false)),
    ];
    assert!(environment_pinned(&pinned));
    let unrecorded = [
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
    ];
    assert!(!environment_pinned(&unrecorded));
    let changed = [
        identity(check(CheckKind::SameSeedRerun, CheckStatus::Pass)),
        identity(replay(CheckStatus::Pass, true)),
    ];
    assert!(!environment_pinned(&changed));
    assert!(!environment_pinned(&[]));
}

#[test]
fn kinds_and_statuses_have_stable_wire_names() {
    for (kind, name) in [
        (CheckKind::SameSeedRerun, "same_seed_rerun"),
        (CheckKind::BundleReplay, "bundle_replay"),
        (CheckKind::FixedControl, "fixed_control"),
        (CheckKind::StrictVerify, "strict_verify"),
        (CheckKind::NeededFaults, "needed_faults"),
    ] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(CheckKind::parse(name), Some(kind));
    }
    for (status, name) in [
        (CheckStatus::Pass, "pass"),
        (CheckStatus::Fail, "fail"),
        (CheckStatus::Inconclusive, "inconclusive"),
        (CheckStatus::Skipped, "skipped"),
    ] {
        assert_eq!(status.as_str(), name);
        assert_eq!(CheckStatus::parse(name), Some(status));
    }
    assert_eq!(CheckKind::parse("rerun"), None);
    assert_eq!(CheckStatus::parse("PASS"), None);
}

#[test]
fn a_result_serialises_with_its_wire_names() {
    let r = check(CheckKind::FixedControl, CheckStatus::Inconclusive);
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["kind"], "fixed_control");
    assert_eq!(v["status"], "inconclusive");
}

#[test]
fn a_result_bounds_everything_it_carries() {
    let long = "x".repeat(10_000);
    let mut r = check(CheckKind::SameSeedRerun, CheckStatus::Pass).with_command(long.clone());
    for i in 0..100 {
        r = r
            .with_detail(format!("key{i}-{long}"), long.clone())
            .with_artefact(long.clone())
            .with_environment(format!("name{i}"), long.clone());
    }
    let r = r.bounded();
    assert!(r.command.chars().count() <= MAX_COMMAND_CHARS);
    assert!(r.detail.len() <= MAX_DETAIL_ENTRIES);
    assert!(r
        .detail
        .iter()
        .all(|(k, v)| k.chars().count() <= MAX_DETAIL_KEY_CHARS
            && v.chars().count() <= MAX_DETAIL_VALUE_CHARS));
    assert!(r.artefacts.len() <= MAX_ARTEFACTS);
    assert!(r
        .artefacts
        .iter()
        .all(|a| a.chars().count() <= MAX_ARTEFACT_CHARS));
    assert!(r.environment.len() <= MAX_ENVIRONMENT_ENTRIES);
}

#[test]
fn bounding_strips_control_characters_from_text() {
    let r = check(CheckKind::BundleReplay, CheckStatus::Fail)
        .with_command("a\nb\u{202E}c")
        .with_detail("why", "line one\nline two\u{0007}")
        .bounded();
    assert_eq!(r.command, "a b c");
    assert_eq!(r.detail["why"], "line one line two ");
}

#[test]
fn the_default_request_runs_three_reruns_and_nothing_optional() {
    let r = ConfirmRequest::default()
        .validated(ConfirmLimits::default())
        .unwrap();
    assert_eq!(r.reruns, DEFAULT_RERUNS);
    assert_eq!(DEFAULT_RERUNS, 3);
    assert!(r.control.is_none() && !r.strict_verify && !r.allow_environment_change);
    assert_eq!(r.needed_faults, None);
}

#[test]
fn a_request_outside_the_limits_is_refused() {
    let with = |f: fn(&mut ConfirmRequest)| {
        let mut r = ConfirmRequest::default();
        f(&mut r);
        r.validated(ConfirmLimits::default())
    };
    assert!(with(|r| r.reruns = 0).is_err());
    assert!(with(|r| r.reruns = MAX_RERUNS + 1).is_err());
    assert!(with(|r| r.reruns = MAX_RERUNS).is_ok());
    assert!(with(|r| r.wall_secs = Some(0)).is_err());
    assert!(with(|r| r.wall_secs = Some(MAX_WALL_SECS + 1)).is_err());
    assert!(with(|r| r.control = Some(String::new())).is_err());
    assert!(with(|r| r.control = Some("x".repeat(65))).is_err());
    assert!(with(|r| r.control = Some("fixed-build".into())).is_ok());
    for (runs, is_taken) in [(0, false), (1, false), (2, true), (200, true), (201, false)] {
        let req = ConfirmRequest {
            needed_faults: Some(runs),
            ..ConfirmRequest::default()
        };
        let taken = req.validated(ConfirmLimits::default());
        assert_eq!(taken.is_ok(), is_taken, "{runs}");
    }
}

/// Which faults a failure needs says nothing of whether it repeats, whatever came of it.
#[test]
fn the_needed_faults_change_nothing_in_where_a_finding_stands() {
    use CheckKind::{BundleReplay, NeededFaults, SameSeedRerun};
    use CheckStatus::{Fail, Inconclusive, Pass, Skipped};
    for (rerun, replay) in [
        (Pass, Pass),
        (Pass, Fail),
        (Fail, Fail),
        (Inconclusive, Inconclusive),
    ] {
        let without = vec![check(SameSeedRerun, rerun), check(BundleReplay, replay)];
        for needed in [Pass, Inconclusive, Skipped] {
            let with = [without.clone(), vec![check(NeededFaults, needed)]].concat();
            let earlier = complete();
            let before = standing(&[earlier.clone(), without.clone()]);
            assert_eq!(standing(&[earlier, with.clone()]), before);
            assert_eq!(standing(&[with]), standing(std::slice::from_ref(&without)));
        }
    }
    // It was asked for, so a confirmation in which it gave no answer is not a whole one.
    let confirmed = vec![check(SameSeedRerun, Pass), check(BundleReplay, Pass)];
    let with = |status| [confirmed.clone(), vec![check(NeededFaults, status)]].concat();
    assert_eq!(answer_of(&with(Pass)), Some(FindingStatus::Confirmed));
    assert_eq!(answer_of(&with(Inconclusive)), None);
    assert_eq!(answer_of(&with(Skipped)), None);
}

#[test]
fn a_backend_that_states_no_confirmation_limits_has_the_ones_every_backend_had() {
    let limits = ConfirmLimits::of(&BackendLimits::default());
    assert_eq!(limits, ConfirmLimits::default());
    assert_eq!((limits.default_secs, limits.max_secs), (120, 600));
    let r = ConfirmRequest::default().validated(limits).unwrap();
    assert_eq!(r.wall_secs, Some(120));
    assert_eq!(r.wall(), std::time::Duration::from_secs(120));
}

#[test]
fn a_backend_whose_confirmation_takes_minutes_states_its_own_limits() {
    let limits = ConfirmLimits::of(&BackendLimits {
        default_confirm_seconds: Some(1_800),
        max_confirm_seconds: Some(7_200),
        ..BackendLimits::default()
    });
    let ask = |secs| {
        ConfirmRequest {
            wall_secs: secs,
            ..ConfirmRequest::default()
        }
        .validated(limits)
    };
    assert_eq!(ask(None).unwrap().wall_secs, Some(1_800));
    assert_eq!(ask(Some(7_200)).unwrap().wall_secs, Some(7_200));
    let why = ask(Some(7_201)).unwrap_err().to_string();
    assert!(why.contains("1-7200"), "{why}");
    assert!(ask(Some(0)).is_err());
}

#[test]
fn logging_options_are_refused_in_arguments_and_environment() {
    let none = BTreeMap::new();
    for bad in [
        "--log",
        "--log=debug",
        "--log=hermit=trace",
        "-v",
        "-vv",
        "--verbose",
    ] {
        let args = vec!["--chaos-target-races".to_string(), bad.to_string()];
        assert!(forbidden_logging(&args, &none).is_some(), "{bad}");
    }
    for fine in [
        "--chaos-target-races",
        "--logical-clock",
        "--base-env=minimal",
        "-x",
    ] {
        assert!(
            forbidden_logging(&[fine.to_string()], &none).is_none(),
            "{fine}"
        );
    }
    let env = BTreeMap::from([("HERMIT_LOG".to_string(), "debug".to_string())]);
    assert!(forbidden_logging(&[], &env).is_some());
    let other = BTreeMap::from([("HERMIT_LOGGING".to_string(), "x".to_string())]);
    assert!(forbidden_logging(&[], &other).is_none());
}

fn identity(c: CheckResult) -> CheckResult {
    c.with_environment("host.container", "none")
}

fn complete() -> Vec<CheckResult> {
    vec![
        identity(check(CheckKind::SameSeedRerun, CheckStatus::Pass)),
        identity(replay(CheckStatus::Pass, false)),
    ]
}

fn skipped(kind: CheckKind) -> CheckResult {
    check(kind, CheckStatus::Skipped).with_detail("skipped", "cancelled")
}

#[test]
fn a_replay_in_another_environment_than_the_reruns_does_not_pin_it() {
    let rerun = check(CheckKind::SameSeedRerun, CheckStatus::Pass)
        .with_environment("host.container", "docker");
    let checks = [rerun, identity(replay(CheckStatus::Pass, false))];
    assert!(!environment_pinned(&checks));
}

#[test]
fn reruns_that_say_the_environment_changed_do_not_pin_it() {
    let rerun = identity(check(CheckKind::SameSeedRerun, CheckStatus::Pass))
        .with_detail("environment_changed", "true");
    let checks = [rerun, identity(replay(CheckStatus::Pass, false))];
    assert!(!environment_pinned(&checks));
}

#[test]
fn a_replay_with_no_passing_reruns_beside_it_does_not_pin_it() {
    assert!(!environment_pinned(&[identity(replay(
        CheckStatus::Pass,
        false
    ))]));
}

#[test]
fn the_state_comes_from_one_confirmation_never_a_mix_of_two() {
    let old_with_verify = vec![
        identity(check(CheckKind::SameSeedRerun, CheckStatus::Pass)),
        identity(replay(CheckStatus::Pass, false)),
        check(CheckKind::StrictVerify, CheckStatus::Pass),
    ];
    let newer = complete();
    let s = standing(&[old_with_verify, newer]);
    assert_eq!(s.status, FindingStatus::Confirmed);
    assert_eq!(s.confirmation, Some(1));
    assert!(s.pinned);
}

#[test]
fn a_newer_confirmation_that_did_not_finish_does_not_revert_an_older_complete_one() {
    let cancelled = vec![
        skipped(CheckKind::SameSeedRerun),
        skipped(CheckKind::BundleReplay),
    ];
    let s = standing(&[complete(), cancelled]);
    assert_eq!(s.status, FindingStatus::Confirmed);
    assert_eq!(s.confirmation, Some(0));
}

#[test]
fn when_no_confirmation_finished_the_newest_is_read_with_its_skipped_checks_ignored() {
    let cancelled = vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        skipped(CheckKind::BundleReplay),
    ];
    let s = standing(&[cancelled]);
    assert_eq!(s.status, FindingStatus::RerunRepeated);
    assert_eq!(s.confirmation, Some(0));
    assert!(!s.pinned);
}

#[test]
fn a_newer_complete_confirmation_that_misses_replaces_an_older_one_that_confirmed() {
    let miss = vec![check(CheckKind::SameSeedRerun, CheckStatus::Fail)];
    let s = standing(&[complete(), miss]);
    assert_eq!(s.status, FindingStatus::NotReproducible);
    assert_eq!(s.confirmation, Some(1));
}

#[test]
fn no_confirmations_leave_a_candidate() {
    let s = standing(&[]);
    assert_eq!(s.status, FindingStatus::Candidate);
    assert_eq!(s.confirmation, None);
    assert!(!s.pinned);
}

#[test]
fn what_is_stored_fits_the_column_even_for_wide_and_escaped_text() {
    let wide = "\u{1D11E}".repeat(MAX_DETAIL_VALUE_CHARS);
    let quotes = "\"".repeat(MAX_COMMAND_CHARS);
    let mut r = check(CheckKind::SameSeedRerun, CheckStatus::Pass).with_command(quotes);
    for i in 0..40 {
        r = r
            .with_detail(format!("{i:0>2}{}", "\u{1D11E}".repeat(30)), wide.clone())
            .with_environment(format!("{i:0>2}{}", "\u{1D11E}".repeat(30)), wide.clone());
    }
    let r = r.bounded();
    let json = |m: &BTreeMap<String, String>| serde_json::to_string(m).unwrap().len();
    assert!(json(&r.detail) <= MAX_COLUMN_BYTES, "{}", json(&r.detail));
    assert!(json(&r.environment) <= MAX_COLUMN_BYTES);
    assert!(r.command.len() <= MAX_COLUMN_BYTES);
    assert!(!r.detail.is_empty(), "some of it is kept");
}

#[test]
fn a_newer_confirmation_whose_reruns_failed_withdraws_an_older_finding_even_if_a_later_check_was_skipped(
) {
    let missed_then_skipped = vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Fail),
        skipped(CheckKind::StrictVerify),
    ];
    let s = standing(&[complete(), missed_then_skipped]);
    assert_eq!(s.status, FindingStatus::NotReproducible);
    assert_eq!(s.confirmation, Some(1));
}

#[test]
fn a_newer_control_that_failed_withdraws_it_too() {
    let newer = vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
        check(CheckKind::FixedControl, CheckStatus::Fail),
        skipped(CheckKind::StrictVerify),
    ];
    let s = standing(&[complete(), newer]);
    assert_eq!(s.status, FindingStatus::ControlFailed);
}

#[test]
fn a_newer_confirmation_with_only_skipped_checks_still_reverts_nothing() {
    let nothing_ran = vec![skipped(CheckKind::SameSeedRerun)];
    let s = standing(&[complete(), nothing_ran]);
    assert_eq!(s.status, FindingStatus::Confirmed);
    assert_eq!(s.confirmation, Some(0));
}

fn no_answer() -> Vec<CheckResult> {
    vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Inconclusive),
        check(CheckKind::BundleReplay, CheckStatus::Inconclusive),
    ]
}

/// A try that gave no answer says nothing about the failure, so it leaves every state as it was: a confirmed finding,
/// and also one that did not repeat or whose control failed.
#[test]
fn a_newer_confirmation_without_an_answer_leaves_the_state_as_it_was() {
    let verified = [
        complete(),
        vec![check(CheckKind::StrictVerify, CheckStatus::Pass)],
    ]
    .concat();
    let missed = vec![check(CheckKind::SameSeedRerun, CheckStatus::Fail)];
    let control = [
        complete(),
        vec![check(CheckKind::FixedControl, CheckStatus::Fail)],
    ]
    .concat();
    for (earlier, status) in [
        (complete(), FindingStatus::Confirmed),
        (verified, FindingStatus::Verified),
        (missed, FindingStatus::NotReproducible),
        (control, FindingStatus::ControlFailed),
    ] {
        let before = standing(std::slice::from_ref(&earlier));
        assert_eq!(before.status, status);
        let after = standing(&[earlier, no_answer(), no_answer()]);
        assert_eq!(after, before, "{status:?}");
    }
}

#[test]
fn a_clear_answer_after_one_without_an_answer_still_changes_the_state_either_way() {
    let missed = || vec![check(CheckKind::SameSeedRerun, CheckStatus::Fail)];
    let s = standing(&[complete(), no_answer(), missed()]);
    assert_eq!(
        (s.status, s.confirmation),
        (FindingStatus::NotReproducible, Some(2))
    );
    let s = standing(&[missed(), no_answer(), complete()]);
    assert_eq!(
        (s.status, s.confirmation),
        (FindingStatus::Confirmed, Some(2))
    );
}

#[test]
fn a_failure_that_never_had_an_answer_is_a_candidate_of_its_newest_try() {
    let s = standing(&[no_answer(), no_answer()]);
    assert_eq!(s.status, FindingStatus::Candidate);
    assert_eq!(s.confirmation, Some(1));
    assert!(!s.pinned);
}

/// What a newer confirmation makes of each state, for every combination of answers. A check without an answer (`?`)
/// neither lowers nor lifts a finding; a miss or a failed control always counts.
#[test]
fn a_newer_confirmation_moves_each_state_as_the_table_says() {
    use CheckKind::{BundleReplay, FixedControl, SameSeedRerun, StrictVerify};
    let checks = |marks: &[(CheckKind, &str)]| -> Vec<CheckResult> {
        let asked = marks.iter().filter(|(_, mark)| *mark != ".");
        let checks = asked.map(|(kind, mark)| match *mark {
            "+" => check(*kind, CheckStatus::Pass),
            "-" => check(*kind, CheckStatus::Fail),
            "o" => failed_otherwise(*kind),
            _ => check(*kind, CheckStatus::Inconclusive),
        });
        checks.collect()
    };
    let states = [
        (
            FindingStatus::Candidate,
            checks(&[(SameSeedRerun, "?"), (BundleReplay, "+")]),
        ),
        (
            FindingStatus::RerunRepeated,
            checks(&[(SameSeedRerun, "+")]),
        ),
        (FindingStatus::Confirmed, complete()),
        (
            FindingStatus::Verified,
            [complete(), checks(&[(StrictVerify, "+")])].concat(),
        ),
        (
            FindingStatus::NotReproducible,
            checks(&[(SameSeedRerun, "-")]),
        ),
        (
            FindingStatus::ControlFailed,
            [complete(), checks(&[(FixedControl, "-")])].concat(),
        ),
    ];
    let of_letter = |letter: &str| states["CRKVNF".find(letter).unwrap()].0;
    let table = include_str!("data/newer_confirmation.txt");
    let rows = table.lines().filter(|l| !l.starts_with('#'));
    let mut seen = 0;
    for row in rows {
        let words: Vec<&str> = row.split_whitespace().collect();
        let marks = [
            (SameSeedRerun, words[0]),
            (BundleReplay, words[1]),
            (FixedControl, words[2]),
        ];
        let newer = checks(&marks);
        for ((before, earlier), after) in states.iter().zip(&words[3..]) {
            assert_eq!(standing(std::slice::from_ref(earlier)).status, *before);
            let found = standing(&[earlier.clone(), newer.clone()]);
            assert_eq!(found.status, of_letter(after), "{before:?}, then {row}");
            // The confirmation named is the one whose own checks give the state.
            let named = [earlier, &newer][found.confirmation.unwrap()];
            assert_eq!(
                finding_status(named),
                found.status,
                "{before:?}, then {row}"
            );
            // Trying again without an answer changes nothing, and nor does the same try a second time.
            for again in [no_answer(), newer.clone()] {
                let later = standing(&[earlier.clone(), newer.clone(), again]);
                assert_eq!(later.status, found.status, "{before:?}, then {row}, again");
            }
            seen += 1;
        }
    }
    assert_eq!(seen, 43 * 6);
}

/// The two states that need the reruns and the replay never come from a try that lacks one of them.
#[test]
fn a_first_confirmation_with_a_check_without_an_answer_confirms_nothing() {
    for (kind, status) in [
        (CheckKind::SameSeedRerun, FindingStatus::Candidate),
        (CheckKind::BundleReplay, FindingStatus::RerunRepeated),
    ] {
        let mut checks = complete();
        checks.push(check(CheckKind::StrictVerify, CheckStatus::Pass));
        checks
            .iter_mut()
            .filter(|c| c.kind == kind)
            .for_each(|c| c.status = CheckStatus::Inconclusive);
        assert_eq!(standing(&[no_answer(), checks]).status, status);
    }
}

/// A verified finding whose next strict verify gave no answer stays verified; one that disagreed takes it to confirmed.
#[test]
fn a_strict_verify_without_an_answer_leaves_a_verified_finding() {
    let with = |status| [complete(), vec![check(CheckKind::StrictVerify, status)]].concat();
    let after = |status| standing(&[with(CheckStatus::Pass), with(status)]).status;
    assert_eq!(after(CheckStatus::Inconclusive), FindingStatus::Verified);
    assert_eq!(after(CheckStatus::Fail), FindingStatus::Confirmed);
}

/// A miss in a confirmation that was cut is not hidden by a later one without an answer.
#[test]
fn a_miss_that_was_cut_short_still_counts_after_a_try_without_an_answer() {
    let cut = vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Fail),
        skipped(CheckKind::BundleReplay),
    ];
    let s = standing(&[complete(), cut, no_answer()]);
    assert_eq!(
        (s.status, s.confirmation),
        (FindingStatus::NotReproducible, Some(1))
    );
}

/// When none finished, the one that got an answer before it was cut is read, not a later one that got none.
#[test]
fn a_cut_confirmation_with_an_answer_is_read_before_a_newer_one_without() {
    let cut = vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        skipped(CheckKind::BundleReplay),
    ];
    let nothing_ran = vec![skipped(CheckKind::SameSeedRerun)];
    for newer in [no_answer(), nothing_ran] {
        let s = standing(&[cut.clone(), newer]);
        assert_eq!(
            (s.status, s.confirmation),
            (FindingStatus::RerunRepeated, Some(0))
        );
    }
}

fn not_run() -> Vec<CheckResult> {
    vec![check(CheckKind::BundleReplay, CheckStatus::Inconclusive)
        .with_detail("ran", "false")
        .with_detail("environment_changed", "true")]
}

fn confirmed_set() -> Vec<CheckResult> {
    vec![
        check(CheckKind::SameSeedRerun, CheckStatus::Pass),
        replay(CheckStatus::Pass, false),
    ]
}

#[test]
fn a_confirmation_that_ran_nothing_does_not_replace_a_confirmed_finding() {
    let s = standing(&[confirmed_set(), not_run()]);
    assert_eq!(s.status, FindingStatus::Confirmed);
    assert_eq!(s.confirmation, Some(0));
}

#[test]
fn a_confirmation_that_ran_nothing_does_not_lift_a_not_reproducible_finding() {
    let missed = vec![check(CheckKind::SameSeedRerun, CheckStatus::Fail)];
    let s = standing(&[missed, not_run()]);
    assert_eq!(s.status, FindingStatus::NotReproducible);
    assert_eq!(s.confirmation, Some(0));
}

#[test]
fn a_failure_whose_only_confirmation_ran_nothing_is_a_candidate() {
    let s = standing(&[not_run()]);
    assert_eq!(s.status, FindingStatus::Candidate);
    assert_eq!(s.confirmation, None, "no confirmation counts towards it");
}

#[test]
fn checks_that_ran_nothing_never_read_as_passes_whatever_their_status_says() {
    let forged: Vec<CheckResult> = confirmed_set()
        .into_iter()
        .map(|c| c.with_detail("ran", "false"))
        .collect();
    let s = standing(&[forged]);
    assert_eq!(s.status, FindingStatus::Candidate);
    assert_eq!(s.confirmation, None);
}

/// The marks of one confirmation: rerun, replay, control and strict verify. `+` passed, `-` failed, `?` inconclusive,
/// `o` inconclusive because the seed failed in another way, `s` skipped (the confirmation was cut), `.` not asked for.
type Marks = [char; 4];

/// What a check stores when the seed failed, but not as recorded.
fn failed_otherwise(kind: CheckKind) -> CheckResult {
    check(kind, CheckStatus::Inconclusive).with_detail("other_failure", "exit 4, not exit 3")
}

fn of_marks(marks: &Marks) -> Vec<CheckResult> {
    let kinds = [
        CheckKind::SameSeedRerun,
        CheckKind::BundleReplay,
        CheckKind::FixedControl,
        CheckKind::StrictVerify,
    ];
    let asked = kinds.into_iter().zip(marks).filter(|(_, m)| **m != '.');
    let checks = asked.map(|(kind, mark)| match mark {
        '+' => check(kind, CheckStatus::Pass),
        '-' => check(kind, CheckStatus::Fail),
        '?' => check(kind, CheckStatus::Inconclusive),
        'o' => failed_otherwise(kind),
        _ => skipped(kind),
    });
    checks.collect()
}

fn is_cut(m: &Marks) -> bool {
    m.contains(&'s')
}

fn is_answered(m: &Marks) -> bool {
    m.contains(&'+') || m.contains(&'-') || m.contains(&'o')
}

/// What one confirmation shows taken alone, as docs/determinism.md says it.
fn shown_alone([rerun, replay, control, strict]: Marks) -> FindingStatus {
    match (rerun, replay) {
        ('-', 'o') | ('o', '-') => FindingStatus::Candidate,
        ('-', _) | (_, '-') => FindingStatus::NotReproducible,
        ('+', _) if control == '-' => FindingStatus::ControlFailed,
        ('+', '+') if strict == '+' => FindingStatus::Verified,
        ('+', '+') => FindingStatus::Confirmed,
        ('+', _) => FindingStatus::RerunRepeated,
        _ => FindingStatus::Candidate,
    }
}

fn height(status: FindingStatus) -> Option<usize> {
    [
        FindingStatus::Candidate,
        FindingStatus::RerunRepeated,
        FindingStatus::Confirmed,
        FindingStatus::Verified,
    ]
    .iter()
    .position(|s| *s == status)
}

/// The rule a second time, in words: what `newest` makes of the finding that the `earlier` confirmations leave.
fn finding_in_words(history: &[Marks]) -> FindingStatus {
    let Some((newest, earlier)) = history.split_last() else {
        return FindingStatus::Candidate;
    };
    let before = finding_in_words(earlier);
    // No answer: nothing changes.
    if !is_answered(newest) {
        return before;
    }
    // The first answer is all there is to go by.
    if !earlier.iter().any(is_answered) {
        return shown_alone(*newest);
    }
    let [rerun, replay, control, strict] = *newest;
    let speaks_against = newest.contains(&'-');
    // One that was cut counts for what it saw go wrong. Else it cannot stand against one that finished, or against such a miss.
    let stands = |m: &Marks| is_answered(m) && (!is_cut(m) || m.contains(&'-'));
    if is_cut(newest) && !speaks_against && earlier.iter().any(stands) {
        return before;
    }
    // Every check that ran gave an answer: it decides.
    if !newest.contains(&'?') && !newest.contains(&'o') {
        return shown_alone(*newest);
    }
    // Some gave none: only an answer that speaks against the finding, or goes beyond it, changes it.
    let missed = rerun == '-' || replay == '-';
    let changes = match before {
        // The seed fails: as recorded, or in another way.
        FindingStatus::NotReproducible => "+o".contains(rerun) || "+o".contains(replay),
        FindingStatus::ControlFailed => missed || control == '+',
        _ => {
            missed
                || control == '-'
                || (before == FindingStatus::Verified && strict == '-')
                || height(shown_alone(*newest)) > height(before)
        }
    };
    if changes {
        shown_alone(*newest)
    } else {
        before
    }
}

fn check_history(history: &[Marks]) {
    let sets: Vec<Vec<CheckResult>> = history.iter().map(of_marks).collect();
    let found = standing(&sets).status;
    assert_eq!(found, finding_in_words(history), "{history:?}");
    // Said without the rule: a newest one that was cut or lacks an answer, and saw nothing go wrong, never lowers a finding
    // when one that finished with an answer came before it.
    let (newest, earlier) = history.split_last().unwrap();
    let finished = |m: &Marks| !is_cut(m) && is_answered(m);
    let is_partial = is_cut(newest) || newest.contains(&'?') || newest.contains(&'o');
    if is_partial && !newest.contains(&'-') && earlier.iter().any(finished) {
        let before = standing(&sets[..earlier.len()]).status;
        if height(before).is_some() {
            assert!(height(found) >= height(before), "{history:?}: {before:?}");
        }
        if is_cut(newest) || !is_answered(newest) {
            assert_eq!(found, before, "{history:?}");
        }
    }
}

fn every_history(of: &[Marks], length: usize, history: &mut Vec<Marks>, seen: &mut usize) {
    if !history.is_empty() {
        check_history(history);
        *seen += 1;
    }
    if history.len() < length {
        for marks in of {
            history.push(*marks);
            every_history(of, length, history, seen);
            history.pop();
        }
    }
}

/// Every history of up to four confirmations, from one of each sort: finished, cut, without an answer, against.
#[test]
fn no_history_of_four_confirmations_breaks_the_rule() {
    let sorts = [
        "++..", "+...", "++.+", "+++.", "+++-", // finished
        "-+..", "+-..", "++-.", // finished and against
        "????", "?+..", "+?..", "++?.", "++.?", "?+-.", "-?..",
        "+?+.", // an answer is missing
        "oo..", "o...", "?o..", "+o..", "-o..", // the seed failed in another way
        "os..", "+s..", "++s.", "++.s", "s+..", "ssss", "-s..", "++-s", "?s..", "+?s.", // cut
    ];
    let sorts = sorts.map(|s| <Marks>::try_from(s.chars().collect::<Vec<_>>()).unwrap());
    let mut seen = 0;
    every_history(&sorts, 4, &mut Vec::new(), &mut seen);
    assert_eq!(
        seen,
        31 + 31_usize.pow(2) + 31_usize.pow(3) + 31_usize.pow(4)
    );
}

/// Every history of two confirmations over every combination of marks.
#[test]
fn no_pair_of_confirmations_breaks_the_rule() {
    let mut all = Vec::new();
    for n in 0..6_usize.pow(4) {
        let mark = |place: u32| ['+', '-', '?', 's', '.', 'o'][n / 6_usize.pow(place) % 6];
        all.push([mark(0), mark(1), mark(2), mark(3)]);
    }
    // Only a rerun and a replay compare how the seed failed.
    all.retain(|m| *m != ['.'; 4] && m[2] != 'o' && m[3] != 'o');
    let mut seen = 0;
    every_history(&all, 2, &mut Vec::new(), &mut seen);
    assert_eq!(seen, 899 + 899 * 899);
}

/// The finding of a cut confirmation that a finished one was passed over for stands as firmly as that one's own would.
#[test]
fn a_cut_confirmation_does_not_lower_a_finding_that_a_passed_over_one_left() {
    let cut = of_marks(&['+', '+', 's', '.']);
    let passed_over = of_marks(&['+', '+', '?', '.']);
    for newer in [['+', 's', '.', '.'], ['s', '+', '.', '.']] {
        let s = standing(&[cut.clone(), passed_over.clone(), of_marks(&newer)]);
        assert_eq!(s.status, FindingStatus::Confirmed, "{newer:?}");
    }
}

/// A seed that fails in another way is not one to look away from: a finding of not_reproducible goes to candidate and stays
/// there when a later try gives no answer. A stronger finding is not lowered by it, and one that was cut lifts nothing.
#[test]
fn a_seed_that_failed_in_another_way_lifts_not_reproducible_and_lowers_nothing() {
    let marks = |s: &str| <Marks>::try_from(s.chars().collect::<Vec<_>>()).unwrap();
    let found = |history: &[&str]| {
        let sets: Vec<_> = history.iter().map(|s| of_marks(&marks(s))).collect();
        standing(&sets)
    };
    for other in ["oo..", "o...", "?o..", "o?.."] {
        let s = found(&["-...", other]);
        assert_eq!(
            (s.status, s.confirmation),
            (FindingStatus::Candidate, Some(1)),
            "{other}"
        );
        let later = found(&["-...", other, "????"]);
        assert_eq!(later, s, "{other}");
        for (stronger, status) in [
            ("+...", FindingStatus::RerunRepeated),
            ("++..", FindingStatus::Confirmed),
            ("++.+", FindingStatus::Verified),
            ("++-.", FindingStatus::ControlFailed),
        ] {
            let s = found(&[stronger, other]);
            assert_eq!((s.status, s.confirmation), (status, Some(0)), "{other}");
        }
    }
    let cut = found(&["-...", "os.."]);
    assert_eq!(cut.status, FindingStatus::NotReproducible);
}

/// What a confirmation shows alone is known only when every check of it gave an answer.
#[test]
fn a_confirmation_has_an_answer_of_its_own_only_when_every_check_gave_one() {
    use hairspring_engine::confirm::answer_of;
    let answer = |s: &str| {
        let marks = <Marks>::try_from(s.chars().collect::<Vec<_>>()).unwrap();
        answer_of(&of_marks(&marks))
    };
    assert_eq!(answer("++.."), Some(FindingStatus::Confirmed));
    assert_eq!(answer("++.+"), Some(FindingStatus::Verified));
    assert_eq!(answer("--.."), Some(FindingStatus::NotReproducible));
    assert_eq!(answer("++-."), Some(FindingStatus::ControlFailed));
    for lacking in [
        "++.?", "++?.", "++.s", "-?..", "oo..", "-o..", "????", "....",
    ] {
        assert_eq!(answer(lacking), None, "{lacking}");
    }
}
