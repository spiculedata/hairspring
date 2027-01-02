//! Where a finding stands, derived from its recorded checks and nothing else.
//!
//! The ladder is `candidate -> rerun_repeated -> confirmed -> verified`, with two ends that are not rungs:
//! `not_reproducible` (the checks that should repeat it did not) and `control_failed` (the fixed build still fails at
//! the seed, so the failure is not what was blamed). Only `confirmed` and `verified` findings reach the claim wording.
use super::{CheckKind, CheckResult, CheckStatus};
use hairspring_props::claim_text::FindingState;
use serde::Serialize;
use std::collections::BTreeMap;

/// The detail key of a bundle replay that says whether the host differed from the recording.
pub const ENVIRONMENT_CHANGED_KEY: &str = "environment_changed";

/// The detail key of a check whose seed failed in another way than recorded, with how. Such a finding is never
/// `not_reproducible`: that would read as fixed.
pub const OTHER_FAILURE_KEY: &str = "other_failure";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    /// No check has repeated the failure.
    Candidate,
    /// Same-seed reruns all repeated it, and nothing more has: not yet a replay of the bundle.
    RerunRepeated,
    /// Reruns repeated it and a replay of the bundle did too.
    Confirmed,
    /// Confirmed, and Hermit's strict determinism verify agreed.
    Verified,
    NotReproducible,
    ControlFailed,
}

impl FindingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            FindingStatus::Candidate => "candidate",
            FindingStatus::RerunRepeated => "rerun_repeated",
            FindingStatus::Confirmed => "confirmed",
            FindingStatus::Verified => "verified",
            FindingStatus::NotReproducible => "not_reproducible",
            FindingStatus::ControlFailed => "control_failed",
        }
    }

    /// The state named by its wire text (the text `as_str` gives), and nothing else.
    pub fn parse(text: &str) -> Option<FindingStatus> {
        [
            FindingStatus::Candidate,
            FindingStatus::RerunRepeated,
            FindingStatus::Confirmed,
            FindingStatus::Verified,
            FindingStatus::NotReproducible,
            FindingStatus::ControlFailed,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }

    /// The rung the claim wording sees: only a confirmed or verified finding is one it may call reproduced. `rerun_repeated` is not.
    pub fn claim_state(self) -> FindingState {
        match self {
            FindingStatus::Confirmed => FindingState::Confirmed,
            FindingStatus::Verified => FindingState::Verified,
            _ => FindingState::SingleRun,
        }
    }
}

/// The newest result of each kind. `checks` are in the order they were recorded, so a later one replaces an earlier one.
fn latest(checks: &[CheckResult]) -> BTreeMap<&'static str, &CheckResult> {
    checks.iter().map(|c| (c.kind.as_str(), c)).collect()
}

fn status_of(
    latest: &BTreeMap<&'static str, &CheckResult>,
    kind: CheckKind,
) -> Option<CheckStatus> {
    latest.get(kind.as_str()).map(|c| c.status)
}

/// The finding's state from its checks, oldest first.
pub fn finding_status(checks: &[CheckResult]) -> FindingStatus {
    let latest = latest(checks);
    let rerun = status_of(&latest, CheckKind::SameSeedRerun);
    let replay = status_of(&latest, CheckKind::BundleReplay);
    let control = status_of(&latest, CheckKind::FixedControl);
    let strict = status_of(&latest, CheckKind::StrictVerify);
    let pass = Some(CheckStatus::Pass);
    if rerun == Some(CheckStatus::Fail) || replay == Some(CheckStatus::Fail) {
        return if saw_another_failure(checks) {
            FindingStatus::Candidate
        } else {
            FindingStatus::NotReproducible
        };
    }
    if rerun != pass {
        return FindingStatus::Candidate;
    }
    if control == Some(CheckStatus::Fail) {
        return FindingStatus::ControlFailed;
    }
    match (replay == pass, strict == pass) {
        (true, true) => FindingStatus::Verified,
        (true, false) => FindingStatus::Confirmed,
        (false, _) => FindingStatus::RerunRepeated,
    }
}

/// Whether the checks ran in an environment the bundle's recorded identity pins: the checks recorded one, the replay
/// that compared it saw no difference, and the reruns passed in that same environment (they are checks of the same
/// confirmation, so they share the identity the replay compared). A finding checked without a recorded identity, or on
/// a host that differs, is not environment-pinned and its wording says so.
pub fn environment_pinned(checks: &[CheckResult]) -> bool {
    let latest = latest(checks);
    let (Some(replay), Some(rerun)) = (
        latest.get(CheckKind::BundleReplay.as_str()),
        latest.get(CheckKind::SameSeedRerun.as_str()),
    ) else {
        return false;
    };
    let unchanged = |c: &CheckResult, key: &str| c.detail.get(key).is_none_or(|v| v != "true");
    replay.status == CheckStatus::Pass
        && replay
            .detail
            .get(ENVIRONMENT_CHANGED_KEY)
            .is_some_and(|v| v == "false")
        && !replay.environment.is_empty()
        && rerun.status == CheckStatus::Pass
        && unchanged(rerun, ENVIRONMENT_CHANGED_KEY)
        && rerun.environment == replay.environment
}

/// Where a finding stands after all its confirmations, and which one says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub status: FindingStatus,
    pub pinned: bool,
    /// The confirmation the state was derived from, as an index into the slice given; `None` when there is none.
    pub confirmation: Option<usize>,
}

/// A confirmation that ran every check it set out to: nothing was skipped (cancelled, or out of time).
fn finished(checks: &[CheckResult]) -> bool {
    checks.iter().all(|c| c.status != CheckStatus::Skipped)
}

fn any(checks: &[CheckResult], status: CheckStatus) -> bool {
    checks.iter().any(|c| c.status == status)
}

/// Whether the seed was seen to fail, but not as recorded. The check is inconclusive then: this is neither the finding
/// nor a fix.
pub fn saw_another_failure(checks: &[CheckResult]) -> bool {
    let latest = latest(checks);
    [CheckKind::SameSeedRerun, CheckKind::BundleReplay]
        .iter()
        .filter_map(|k| latest.get(k.as_str()))
        .any(|c| {
            matches!(c.status, CheckStatus::Inconclusive | CheckStatus::Fail)
                && c.detail.contains_key(OTHER_FAILURE_KEY)
        })
}

/// Whether any check of the confirmation says something about the seed. An inconclusive check does so only when it saw
/// another failure, and a skipped one did not run.
fn has_answer(checks: &[CheckResult]) -> bool {
    any(checks, CheckStatus::Pass) || any(checks, CheckStatus::Fail) || saw_another_failure(checks)
}

/// What one confirmation shows taken alone, whatever came before it. `None` when a check of it gave no answer or did not
/// run, or when it has no checks: then it is not the whole answer that was asked for.
pub fn answer_of(checks: &[CheckResult]) -> Option<FindingStatus> {
    let is_whole =
        !checks.is_empty() && finished(checks) && !any(checks, CheckStatus::Inconclusive);
    is_whole.then(|| finding_status(checks))
}

/// Whether one of the checks answers against `before` or beyond it. Asked only of a confirmation in which another check
/// gave no answer, which must not change the finding by what it lacks.
fn says_more(before: FindingStatus, checks: &[CheckResult]) -> bool {
    use CheckKind::{BundleReplay, FixedControl, SameSeedRerun, StrictVerify};
    let latest = latest(checks);
    let passed = |kind| status_of(&latest, kind) == Some(CheckStatus::Pass);
    let failed = |kind| status_of(&latest, kind) == Some(CheckStatus::Fail);
    let missed = failed(SameSeedRerun) || failed(BundleReplay);
    match before {
        // Another failure counts too: a seed that fails is not one to look away from.
        FindingStatus::NotReproducible => {
            passed(SameSeedRerun) || passed(BundleReplay) || saw_another_failure(checks)
        }
        FindingStatus::ControlFailed => missed || passed(FixedControl),
        FindingStatus::Candidate
        | FindingStatus::RerunRepeated
        | FindingStatus::Confirmed
        | FindingStatus::Verified => {
            missed
                || failed(FixedControl)
                || (before == FindingStatus::Verified && failed(StrictVerify))
                || rung(finding_status(checks)) > rung(before)
        }
    }
}

/// The place on the ladder, for the states that are on it.
fn rung(status: FindingStatus) -> u8 {
    match status {
        FindingStatus::Verified => 3,
        FindingStatus::Confirmed => 2,
        FindingStatus::RerunRepeated => 1,
        FindingStatus::Candidate
        | FindingStatus::NotReproducible
        | FindingStatus::ControlFailed => 0,
    }
}

/// The finding's state from its confirmations, oldest first. The state is derived from ONE confirmation, never from a
/// mix of checks taken at different times: the newest that finished. One in which a check is inconclusive is passed over
/// when its other checks show nothing against the finding so far and nothing beyond it (see [`says_more`]), so a machine
/// that gave no answer never takes a finding back.
///
/// A confirmation that did not finish (cancelled, or out of time) cannot revert an earlier finished one, with one
/// exception: a check of it that ran and failed (a real miss, whatever was skipped after it) counts. When none finished
/// with an answer, the newest that got one before it was cut is read, with its skipped checks counting for nothing. When none gave
/// an answer at all, the finding is a candidate, and the confirmation named is the newest that finished, or the newest.
///
/// A confirmation that ran nothing (a bundle from another backend: its checks say `ran` is `false`) is not read at all:
/// it cannot replace an earlier confirmation, lift it or withdraw it. When it is all there is, the finding is a candidate and no confirmation counts towards it.
///
/// Which faults the failure needs says nothing of whether it repeats, so that check is not read here, with or without an answer.
pub fn standing(confirmations: &[Vec<CheckResult>]) -> Standing {
    let repeats = |c: &&CheckResult| c.kind != CheckKind::NeededFaults;
    let read: Vec<Vec<CheckResult>> = confirmations
        .iter()
        .map(|checks| checks.iter().filter(repeats).cloned().collect())
        .collect();
    let confirmations = read.as_slice();
    let ran = |i: &usize| !ran_nothing(&confirmations[*i]);
    let mut decides: Option<usize> = None;
    // Whether one that counts was seen. Until then the finding is only that of a cut one, read because there was no other.
    let mut is_firm = false;
    for i in (0..confirmations.len()).filter(ran) {
        let checks = &confirmations[i];
        if !has_answer(checks) {
            continue;
        }
        let counts = finished(checks) || any(checks, CheckStatus::Fail);
        let is_whole = !any(checks, CheckStatus::Inconclusive);
        let is_news = decides
            .is_none_or(|d| is_whole || says_more(finding_status(&confirmations[d]), checks));
        if is_news && (counts || !is_firm) {
            decides = Some(i);
        }
        // Also when it was passed over: it let the finding stand, so a cut one that comes later cannot replace it.
        is_firm |= counts;
    }
    let newest = || {
        let mut tried = (0..confirmations.len()).filter(ran).rev();
        let finished_one = tried.clone().find(|&i| finished(&confirmations[i]));
        finished_one.or_else(|| tried.next())
    };
    let confirmation = decides.or_else(newest);
    Standing {
        status: confirmation.map_or(FindingStatus::Candidate, |i| {
            finding_status(&confirmations[i])
        }),
        pinned: confirmation.is_some_and(|i| environment_pinned(&confirmations[i])),
        confirmation,
    }
}

/// The detail key of a check that ran nothing, and its value.
pub const RAN_KEY: &str = "ran";

/// A confirmation made only of checks that did not run.
fn ran_nothing(checks: &[CheckResult]) -> bool {
    !checks.is_empty()
        && checks
            .iter()
            .all(|c| c.detail.get(RAN_KEY).is_some_and(|v| v == "false"))
}

#[cfg(test)]
mod parse_tests {
    use super::FindingStatus;

    const ALL: [FindingStatus; 6] = [
        FindingStatus::Candidate,
        FindingStatus::RerunRepeated,
        FindingStatus::Confirmed,
        FindingStatus::Verified,
        FindingStatus::NotReproducible,
        FindingStatus::ControlFailed,
    ];

    #[test]
    fn every_status_parses_from_its_own_wire_text() {
        for status in ALL {
            assert_eq!(FindingStatus::parse(status.as_str()), Some(status));
        }
    }

    #[test]
    fn anything_else_is_not_a_status() {
        for text in [
            "",
            "Confirmed",
            "confirmed ",
            "reproduced",
            "rerun-repeated",
            "pass",
        ] {
            assert_eq!(FindingStatus::parse(text), None, "{text:?}");
        }
    }
}
