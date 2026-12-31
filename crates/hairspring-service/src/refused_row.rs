//! What the server stores in place of a trial record it cannot take.
//!
//! One bad record costs that record and not the batch it came in. The trial is still recorded under its own number and
//! seed, so nobody mistakes it for one that was never run, but nothing else of the record is kept than its verdict and,
//! when it may be shown, its reason. It is never rated, and a run that holds such a row
//! does not end as passed and is marked incomplete. The ids it adds to the run's catalog are kept when they are good by
//! themselves, all or none, because later records count on them; when they are not, those records are refused too.
//!
//! The marker is text the worker cannot send: a reason that starts with it is refused at ingest, so a stored reason that
//! starts with it was written here.
use crate::digest_cap::{excluded_digest, is_capped_reason};
use crate::{Result, Service};
use hairspring_props::valid::is_plain_text;
use hairspring_store::{NewTrial, TrialVerdict, MAX_TRIAL_REASON_CHARS};

/// The start of the reason of a trial that was not stored as its worker sent it.
pub const ROW_REFUSED_REASON: &str = "not stored as sent: ";
/// What stands between the rule and the worker's own reason.
const WORKERS_REASON: &str = ". Worker's reason: ";
/// Longest text of a rule that is stored.
const MAX_RULE_CHARS: usize = 200;

/// Whether a stored reason is the one [`stand_in`] writes.
pub(crate) fn is_refused_reason(reason: &str) -> bool {
    reason.starts_with(ROW_REFUSED_REASON)
}

/// Whether a worker may send this text as a trial's reason.
pub(crate) fn reason_rule(reason: &str) -> std::result::Result<(), &'static str> {
    if reason.chars().count() > MAX_TRIAL_REASON_CHARS || !is_plain_text(reason, usize::MAX) {
        return Err("reason is too long or has control or format characters");
    }
    if is_capped_reason(reason) || is_refused_reason(reason) {
        return Err("reason starts with text only the server writes");
    }
    Ok(())
}

/// The row stored for the trial `seq` whose record broke `rule`.
pub(crate) fn stand_in(
    seq: u64,
    seed: u64,
    verdict: TrialVerdict,
    reason: &str,
    rule: &str,
) -> NewTrial {
    // A rule may quote a decoder; text that could not be shown is not stored.
    let rule = match rule.chars().count() <= MAX_RULE_CHARS && is_plain_text(rule, usize::MAX) {
        true => rule,
        false => "a field is not valid",
    };
    let said = match !reason.is_empty() && reason_rule(reason).is_ok() {
        true => format!("{WORKERS_REASON}{reason}"),
        false => String::new(),
    };
    NewTrial {
        seq,
        seed,
        verdict,
        reason: format!("{ROW_REFUSED_REASON}{rule}{said}")
            .chars()
            .take(MAX_TRIAL_REASON_CHARS)
            .collect(),
        exit_code: None,
        signal: None,
        timed_out: false,
        degraded: false,
        perturbing: false,
        report_missing: false,
        rated: false,
        claimable: false,
        behaviour_hash: None,
        schedule_fp: None,
        syscalls: 0,
        work_ops: 0,
        elapsed_ms: 0,
        max_idx: None,
        digest: excluded_digest(),
        detail: None,
        output: None,
        on_digest_cap: None,
    }
}

/// The rule a stored stand-in names.
fn rule_of(reason: &str) -> &str {
    let rest = reason.strip_prefix(ROW_REFUSED_REASON).unwrap_or(reason);
    rest.split(WORKERS_REASON).next().unwrap_or(rest)
}

impl Service {
    /// The numbers of the run's trials that were not stored as sent, lowest first.
    pub(crate) fn refused_rows(&self, run_id: &str) -> Result<Vec<u64>> {
        Ok(self
            .store
            .trials_with_reason_start(run_id, ROW_REFUSED_REASON)?)
    }

    /// What a run says of its refused rows, or `None` when it has none.
    pub(crate) fn refused_rows_text(
        &self,
        run_id: &str,
        refused: &[u64],
    ) -> Result<Option<String>> {
        let Some(first) = refused.first() else {
            return Ok(None);
        };
        let held = self.store.count_trials(run_id)?;
        let row = self.store.get_trial(run_id, *first)?;
        let rule = row.as_ref().map_or("unknown", |t| rule_of(&t.reason));
        Ok(Some(format!(
            "{} of {held} trials were not stored as sent and back no result; the first is trial {first}: {rule}",
            refused.len()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason_for(reason: &str, rule: &str) -> String {
        stand_in(1, 2, TrialVerdict::Pass, reason, rule).reason
    }

    #[test]
    fn the_rule_is_read_back_from_the_stored_reason() {
        assert_eq!(rule_of(&reason_for("it broke", "a rule")), "a rule");
        assert_eq!(rule_of(&reason_for("", "a rule")), "a rule");
    }

    #[test]
    fn a_rule_that_could_not_be_shown_is_not_stored() {
        for rule in ["a\u{202e}b".to_owned(), "r".repeat(MAX_RULE_CHARS + 1)] {
            assert_eq!(rule_of(&reason_for("", &rule)), "a field is not valid");
        }
    }

    #[test]
    fn the_two_reserved_starts_and_text_that_cannot_be_shown_are_not_a_workers_reason() {
        assert!(reason_rule("plain").is_ok() && reason_rule("").is_ok());
        for bad in [
            crate::DIGEST_CAPPED_REASON.to_owned(),
            ROW_REFUSED_REASON.to_owned(),
            "a\nb".to_owned(),
            "r".repeat(MAX_TRIAL_REASON_CHARS + 1),
        ] {
            assert!(reason_rule(&bad).is_err(), "{bad}");
            assert_eq!(reason_for(&bad, "x"), "not stored as sent: x");
        }
    }
}
