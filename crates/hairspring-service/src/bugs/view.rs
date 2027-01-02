//! What `hairspring bugs` and its API answer. Everything a program printed or named is under `guest`.
use hairspring_engine::triage::{printable, FailedTrial, Group, Sign, Way};
use serde::Serialize;

/// Most seeds a group names. Its count is always whole.
pub const MAX_GROUP_SEEDS: usize = 10;
/// Most properties a group names that failed together.
pub const MAX_GROUP_SIGNS: usize = 10;
/// Longest line or reason that is shown, in characters.
const MAX_LINE_CHARS: usize = 300;

/// Trials of one kind, and how much of what they printed could be looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OutputsRead {
    pub trials: u64,
    pub outputs_read: u64,
    /// Of `outputs_read`, those with a part missing.
    pub outputs_cut: u64,
    /// Of `outputs_cut`, those that lost output before it could be kept. One among the passing trials is enough for no line to
    /// be called new: the lost part may have held it.
    pub outputs_incomplete: u64,
    /// Trials whose output was not kept.
    pub not_kept: u64,
    /// Trials whose output was left out because the run had used up its room for output.
    pub over_allowance: u64,
    /// Trials whose stored output is gone or is no record of output.
    pub unreadable: u64,
    /// Trials whose output was kept and not read here, because this answer had read as much as it may.
    pub not_read: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BugLine {
    pub text: String,
    /// Trials of the group that printed it, whatever its numbers.
    pub trials: u64,
    pub looks_like_error: bool,
    /// Where it is first: the trial, the service (none for the one under test), the stream and the line in what was kept.
    pub first_seq: u64,
    pub service: Option<String>,
    /// The number that a trial page and its API know the service by.
    pub service_number: Option<usize>,
    pub stream: &'static str,
    pub line: u64,
}

/// What a program printed or named. Untrusted text.
#[derive(Debug, Clone, Serialize)]
pub struct GuestBug {
    /// What the trials have in common, at most [`MAX_GROUP_SIGNS`].
    pub failed: Vec<String>,
    /// The reason of the first of them.
    pub example: String,
    pub new_lines: Vec<BugLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BugGroup {
    /// A digest of what its trials have in common: [`crate::EarlierWays`] names the way by it.
    pub way: String,
    pub trials: u64,
    pub first_seq: u64,
    /// The first seeds, as decimal strings, at most [`MAX_GROUP_SEEDS`].
    pub seeds: Vec<String>,
    pub outputs_read: u64,
    /// How many things its trials have in common; `guest.failed` names the first.
    pub failed_in_all: u64,
    /// The command that runs the first seed again as it ran; `no_command` of the run says why there is none.
    pub run_again: Option<String>,
    pub guest: GuestBug,
}

/// The failures of a run by what failed.
#[derive(Debug, Clone, Serialize)]
pub struct RunBugs {
    pub run_id: String,
    pub target: String,
    pub state: &'static str,
    pub finished: bool,
    /// Trial rows looked at. A run can have none and still have failed: see `failures_without_trials`.
    pub trials: u64,
    /// Trials that neither passed nor failed. They are in no group.
    pub no_answer: u64,
    /// The failures of a run that stored no trials. They are not in `groups`.
    pub failures_without_trials: u64,
    /// Trials whose verdict is a pass, whether or not they count towards a failure rate.
    pub passing: OutputsRead,
    pub failing: OutputsRead,
    /// Whether a line can be said to be in no passing output that was read. If not, no line is called new, and trials that only
    /// ended with the same exit code are one group.
    pub can_compare: bool,
    /// False when something was not looked at or is not there: `limits` says what.
    pub whole: bool,
    pub limits: Vec<&'static str>,
    /// How many ways of failing there are. `groups` has the largest of them.
    pub ways: u64,
    pub groups: Vec<BugGroup>,
    /// Why no group has a command that runs its first seed again.
    pub no_command: Option<&'static str>,
    pub guest_note: &'static str,
}

/// A guest's text as one printable line of bounded length.
pub(super) fn shown(text: &str) -> String {
    printable(text).chars().take(MAX_LINE_CHARS).collect()
}

pub(super) fn sign_text(sign: &Sign) -> String {
    match sign {
        Sign::Property(id) => format!("property {}", shown(id)),
        Sign::Reason(reason) => shown(reason),
        Sign::ExitWithLine { reason, line } => format!("{}: {}", shown(reason), shown(line)),
        Sign::ExitUnread(reason) => format!(
            "{}, output not kept or not read: it cannot be told apart",
            shown(reason)
        ),
    }
}

/// The names of a way of failing, for people.
pub(super) fn names(way: &Way) -> Vec<String> {
    way.signs
        .iter()
        .take(MAX_GROUP_SIGNS)
        .map(sign_text)
        .collect()
}

pub(super) fn group(g: Group, failed: &[FailedTrial], run_again: Option<String>) -> BugGroup {
    let members = &g.way.members;
    let first = &failed[members[0]];
    let seeds = members.iter().take(MAX_GROUP_SEEDS);
    BugGroup {
        way: super::signs::way_id(&g.way),
        trials: members.len() as u64,
        first_seq: first.seq,
        seeds: seeds.map(|i| failed[*i].seed.to_string()).collect(),
        outputs_read: g.outputs_read,
        failed_in_all: g.way.signs.len() as u64,
        run_again,
        guest: GuestBug {
            failed: names(&g.way),
            example: shown(&first.reason),
            new_lines: g
                .new_lines
                .into_iter()
                .map(|l| BugLine {
                    text: shown(&l.example),
                    trials: l.trials,
                    looks_like_error: l.looks_like_error,
                    first_seq: l.place.seq,
                    service: l.place.service.as_ref().map(|s| shown(&s.name)),
                    service_number: l.place.service.as_ref().map(|s| s.number),
                    stream: l.place.stream,
                    line: l.place.line,
                })
                .collect(),
        },
    }
}
