//! What a way of failing is known by in another run: short digests of what its trials have in common.
//!
//! A failed property and the shape of a reason mean the same in every run. An exit status does not say why a trial ended, so two
//! runs never fail alike by it alone: an error line must be the same too. Where the records of a run cannot rule a way out, the
//! run has a digest that says so, and the answer is then that nobody knows.
use hairspring_engine::triage::{ExitPrinted, Sign, Way};
use hairspring_store::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The version of the rules for what makes two failures the same, here and in `hairspring_engine::triage`. Raise it when they
/// change: what was kept by other rules is then worked out again.
pub(super) const RULES: u32 = 2;

/// Why nobody knows of a property where a report was lost.
pub(super) const REPORTS_MISSING: &str = "reports_missing";

const DIGEST_CHARS: usize = 32;

fn digest(kind: &str, text: &str) -> String {
    let mut hex = sha256_hex(format!("{kind}\0{text}").as_bytes());
    hex.truncate(DIGEST_CHARS);
    hex
}

/// Some trial ended with this exit status.
fn any_exit(reason: &str) -> String {
    digest("any exit", reason)
}

/// Whether the text can be one of these digests.
pub(super) fn is_digest(text: &str) -> bool {
    let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    text.len() == DIGEST_CHARS && text.bytes().all(hex)
}

/// What a sign is known by in the list of problems, and whether all that have it failed alike. Everything that only ended with
/// one exit status is together.
pub(super) fn problem_of(sign: &Sign) -> (String, bool) {
    match KeptSign::of(sign).same {
        Some(same) => (same, true),
        None => (any_exit(sign.exit().unwrap_or_default()), false),
    }
}

/// Some trial ended with this exit status and not all of its output was read.
fn untold_exit(reason: &str) -> String {
    digest("untold exit", reason)
}

/// Some trial ended with this exit status and printed this error line, whatever line names its way.
fn printed(reason: &str, line: &str) -> String {
    digest("exit, printed", &format!("{reason}\0{line}"))
}

/// Some trial's report of its properties was lost, or not all of it came, so a property may have failed unseen.
fn lost_report() -> String {
    digest("lost report", "")
}

/// One sign of a way of failing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct KeptSign {
    /// A run that has it failed like this. None when that can never be said.
    pub same: Option<String>,
    /// A run that has one of these, and not `same`, may have failed like this.
    pub doubts: Vec<String>,
    /// Why nobody knows then.
    pub property: bool,
}

/// Whether a run failed like a sign says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Has {
    Yes,
    No,
    /// With the reason, a word of the API.
    Unsure(&'static str),
}

impl KeptSign {
    pub fn of(sign: &Sign) -> KeptSign {
        let (same, doubts) = match sign {
            Sign::Property(id) => (Some(digest("property", id)), vec![lost_report()]),
            Sign::ExitWithLine { reason, line } => (
                Some(digest("exit and line", &format!("{reason}\0{line}"))),
                vec![printed(reason, line), untold_exit(reason)],
            ),
            Sign::Reason(_) | Sign::ExitUnread(_) => match sign.exit() {
                Some(reason) => (None, vec![any_exit(reason)]),
                None => (Some(digest("reason", &text(sign))), Vec::new()),
            },
        };
        KeptSign {
            same,
            doubts,
            property: matches!(sign, Sign::Property(_)),
        }
    }

    pub fn is_in(&self, has: impl Fn(&str) -> bool) -> Has {
        match self.same.as_deref().is_some_and(&has) {
            true => Has::Yes,
            false if !self.doubts.iter().any(|d| has(d)) => Has::No,
            false if self.property => Has::Unsure(REPORTS_MISSING),
            false => Has::Unsure("cannot_tell"),
        }
    }
}

/// Everything a run is asked for later.
pub(super) fn all_signs(
    ways: &[Way],
    exits: &BTreeMap<String, ExitPrinted>,
    reports_lost: bool,
) -> BTreeSet<String> {
    let signs = ways.iter().flat_map(|w| &w.signs);
    let mut out: BTreeSet<String> = signs.filter_map(|s| KeptSign::of(s).same).collect();
    for (reason, of) in exits {
        out.insert(any_exit(reason));
        out.extend(of.error_lines.iter().map(|line| printed(reason, line)));
        if !of.all {
            out.insert(untold_exit(reason));
        }
    }
    if reports_lost {
        out.insert(lost_report());
    }
    out
}

/// What a sign says, for a digest: this must not change without [`RULES`].
fn text(sign: &Sign) -> String {
    match sign {
        Sign::Property(id) => id.to_string(),
        Sign::Reason(reason) | Sign::ExitUnread(reason) => reason.clone(),
        Sign::ExitWithLine { reason, line } => format!("{reason}\0{line}"),
    }
}

/// A name for the way among those of its run.
pub(super) fn way_id(way: &Way) -> String {
    let signs = way.signs.iter().map(|s| {
        let kind = match s {
            Sign::Property(_) => "property",
            Sign::Reason(_) => "reason",
            Sign::ExitWithLine { .. } => "exit and line",
            Sign::ExitUnread(_) => "exit unread",
        };
        digest(kind, &text(s))
    });
    digest("way", &signs.collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANNOT_TELL: Has = Has::Unsure("cannot_tell");

    /// What one trial that ended badly left: the line that names its way, every error line, and whether all was read.
    struct Exit(Option<&'static str>, &'static [&'static str], bool);

    fn sign(e: &Exit) -> Sign {
        let reason = "exit code 1".to_string();
        match e.0 {
            Some(line) => Sign::ExitWithLine {
                reason,
                line: line.into(),
            },
            None => Sign::Reason(reason),
        }
    }

    fn way(sign: Sign) -> Vec<Way> {
        vec![Way {
            signs: vec![sign],
            members: vec![0],
        }]
    }

    fn seen(this: &Sign, held: &BTreeSet<String>) -> Has {
        KeptSign::of(this).is_in(|s| held.contains(s))
    }

    /// What a run that failed like `this` says of an earlier one that failed like `that`.
    fn exit_seen(this: Exit, that: Exit) -> Has {
        let printed = ExitPrinted {
            error_lines: that.1.iter().map(|l| l.to_string()).collect(),
            all: that.2,
        };
        let exits = BTreeMap::from([("exit code 1".to_string(), printed)]);
        seen(&sign(&this), &all_signs(&way(sign(&that)), &exits, false))
    }

    #[test]
    fn properties_and_reasons_are_the_same_in_every_run() {
        let (a, b) = (Sign::Property("a".into()), Sign::Property("b".into()));
        let held = |s: &Sign, lost| all_signs(&way(s.clone()), &BTreeMap::new(), lost);
        assert_eq!(seen(&a, &held(&a, false)), Has::Yes);
        assert_eq!(seen(&a, &held(&b, false)), Has::No);
        let reason = Sign::Reason("a".into());
        assert_eq!(seen(&reason, &held(&reason, true)), Has::Yes);
        assert_eq!(seen(&reason, &held(&a, false)), Has::No, "not a property");
        assert_ne!(way_id(&way(reason)[0]), way_id(&way(a)[0]));
    }

    #[test]
    fn a_property_may_have_failed_where_a_report_was_lost() {
        let (a, b) = (Sign::Property("a".into()), Sign::Property("b".into()));
        let held = all_signs(&way(a.clone()), &BTreeMap::new(), true);
        assert_eq!(seen(&b, &held), Has::Unsure("reports_missing"));
        assert_eq!(seen(&a, &held), Has::Yes);
    }

    #[test]
    fn an_exit_status_alone_is_never_the_same_failure() {
        let bare = || Exit(None, &[], true);
        assert_eq!(exit_seen(bare(), bare()), CANNOT_TELL);
        assert_eq!(exit_seen(bare(), Exit(None, &[], false)), CANNOT_TELL);
        assert_eq!(
            exit_seen(bare(), Exit(Some("x"), &["x"], true)),
            CANNOT_TELL
        );
        let unread = Sign::ExitUnread("exit code 1".into());
        let exits = BTreeMap::from([(
            "exit code 1".to_string(),
            ExitPrinted {
                error_lines: BTreeSet::new(),
                all: false,
            },
        )]);
        let held = all_signs(&way(unread.clone()), &exits, false);
        assert_eq!(seen(&unread, &held), CANNOT_TELL);
        assert_eq!(
            seen(&sign(&Exit(Some("x"), &["x"], true)), &held),
            CANNOT_TELL
        );
        // A status that no trial ended with is another matter.
        assert_eq!(seen(&Sign::Reason("exit code 2".into()), &held), Has::No);
    }

    #[test]
    fn an_error_line_is_new_only_when_no_trial_of_that_status_can_have_printed_it() {
        let x = || Exit(Some("x"), &["x"], true);
        assert_eq!(exit_seen(x(), x()), Has::Yes);
        assert_eq!(exit_seen(x(), Exit(Some("y"), &["y"], true)), Has::No);
        assert_eq!(exit_seen(x(), Exit(None, &[], true)), Has::No);
        // The earlier run is named by y and printed x too, or a passing trial of it printed x.
        assert_eq!(
            exit_seen(x(), Exit(Some("y"), &["x", "y"], true)),
            CANNOT_TELL
        );
        assert_eq!(exit_seen(x(), Exit(None, &["x"], true)), CANNOT_TELL);
        // Some of its output is gone.
        assert_eq!(exit_seen(x(), Exit(Some("y"), &["y"], false)), CANNOT_TELL);
    }
}
