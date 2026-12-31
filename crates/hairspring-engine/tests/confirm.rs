//! The confirmation pipeline's vocabulary: check results, the finding state derived from them, the request limits and
//! the logging guard.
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
    let r = ConfirmRequest::default().validated().unwrap();
    assert_eq!(r.reruns, DEFAULT_RERUNS);
    assert_eq!(DEFAULT_RERUNS, 3);
    assert!(r.control.is_none() && !r.strict_verify && !r.allow_environment_change);
}

#[test]
fn a_request_outside_the_limits_is_refused() {
    let with = |f: fn(&mut ConfirmRequest)| {
        let mut r = ConfirmRequest::default();
        f(&mut r);
        r.validated()
    };
    assert!(with(|r| r.reruns = 0).is_err());
    assert!(with(|r| r.reruns = MAX_RERUNS + 1).is_err());
    assert!(with(|r| r.reruns = MAX_RERUNS).is_ok());
    assert!(with(|r| r.wall_secs = 0).is_err());
    assert!(with(|r| r.wall_secs = MAX_WALL_SECS + 1).is_err());
    assert!(with(|r| r.control = Some(String::new())).is_err());
    assert!(with(|r| r.control = Some("x".repeat(65))).is_err());
    assert!(with(|r| r.control = Some("fixed-build".into())).is_ok());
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
    assert_eq!(seen, 36 * 6);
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
