//! Failing trials put together by what failed, and the lines each group printed that no passing trial did.
use super::lines::{FailingLines, PassingLines, Place};
use super::shape::shape;
use crate::verdict::failed_ids;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Most new lines a group shows.
pub const MAX_NEW_LINES: usize = 5;
/// Most groups that are shown: those with the most trials. All are counted.
pub const MAX_GROUPS: usize = 50;

/// How the reason of a trial that only ended badly begins (see `verdict::judge`). It says how, not why.
const EXIT_REASONS: [&str; 2] = ["exit code ", "terminated "];
/// What a sweep writes after a reason about reruns of the seed, after this separator.
const NOTE_SEPARATOR: &str = " | ";
const NOTES: [&str; 2] = ["same-output reruns ", "not confirmed: "];

/// What is known of a trial's output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Printed {
    /// Its lines, by their numbers in [`FailingLines`].
    Lines(Vec<u32>),
    /// None was kept, or it could not be read.
    #[default]
    Missing,
}

/// One failing trial.
#[derive(Debug, Clone, Default)]
pub struct FailedTrial {
    pub seq: u64,
    pub seed: u64,
    /// The ids of the properties that failed in it. When there are none, `reason` decides.
    pub properties: Vec<Arc<str>>,
    pub reason: String,
    pub printed: Printed,
    /// Some of its output is missing, so it may have printed more than `printed` has.
    pub output_cut: bool,
}

/// What a group's trials have in common.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sign {
    /// This property failed.
    Property(Arc<str>),
    /// The shape of the reason.
    Reason(String),
    /// The trial ended with this exit status and printed this shape of error line, which no passing trial printed that was read.
    ExitWithLine { reason: String, line: String },
    /// The trial ended with this exit status and its output is missing, so nobody can say which of the others it is like.
    ExitUnread(String),
}

impl Sign {
    /// The exit status, for a trial that only ended badly: it says how the trial ended, not why.
    pub fn exit(&self) -> Option<&str> {
        match self {
            Sign::ExitWithLine { reason, .. } | Sign::ExitUnread(reason) => Some(reason),
            Sign::Reason(reason) => is_exit(reason).then_some(reason),
            Sign::Property(_) => None,
        }
    }
}

fn is_exit(reason: &str) -> bool {
    EXIT_REASONS.iter().any(|r| reason.starts_with(r))
}

/// A line that no passing trial printed that was read, apart from its numbers and ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    /// The line as the first of the trials printed it.
    pub example: String,
    pub place: Place,
    /// Trials of the group that printed it.
    pub trials: u64,
    pub looks_like_error: bool,
}

/// Trials that failed in the same way. That is not proof of one bug: two bugs can fail alike, and one bug in two ways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    /// More than one when properties failed in exactly the same trials.
    pub signs: Vec<Sign>,
    /// Places of its trials in the list that was given, in order of the trials' numbers. A trial in which several properties
    /// failed can be in several groups.
    pub members: Vec<usize>,
}

/// A way of failing with what is shown of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub way: Way,
    /// Trials of the group whose output could be read.
    pub outputs_read: u64,
    /// The lines most of its trials share come first. Empty when there was no passing output to compare with.
    pub new_lines: Vec<NewLine>,
}

/// The ways of failing: how many there are, and those that are shown, at most [`MAX_GROUPS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups {
    pub total: usize,
    pub shown: Vec<Group>,
}

/// A trial's reason without the note a sweep adds about reruns of its seed.
pub fn reason_without_note(reason: &str) -> &str {
    match reason.rsplit_once(NOTE_SEPARATOR) {
        Some((head, note)) if NOTES.iter().any(|n| note.starts_with(n)) => head,
        _ => reason,
    }
}

/// What a trial shows of itself before its output is looked at.
enum Seen {
    Signs(BTreeSet<Sign>),
    /// Only the shape of an exit status.
    Exit(String),
}

fn seen(trial: &FailedTrial) -> Seen {
    if !trial.properties.is_empty() {
        let ids = trial.properties.iter().cloned();
        return Seen::Signs(ids.map(Sign::Property).collect());
    }
    let reason = reason_without_note(&trial.reason);
    let named = failed_ids(reason);
    if !named.is_empty() {
        let ids = named.into_iter().map(|id| Arc::from(id.as_str()));
        return Seen::Signs(ids.map(Sign::Property).collect());
    }
    match is_exit(reason) {
        true => Seen::Exit(shape(reason)),
        false => Seen::Signs(BTreeSet::from([Sign::Reason(shape(reason))])),
    }
}

/// What the trials that ended with one exit status printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitPrinted {
    /// The shape of every error line of theirs, also of one that passing trials printed.
    pub error_lines: BTreeSet<String>,
    /// The whole output of each of them was read.
    pub all: bool,
}

/// What was printed with each exit status. [`ways`] names such a trial by one line, chosen by what the others of its run
/// printed, so another run that knows the same failure by another line can only be recognised by all of them.
pub fn exits(failed: &[FailedTrial], lines: &FailingLines) -> BTreeMap<String, ExitPrinted> {
    let mut out: BTreeMap<String, ExitPrinted> = BTreeMap::new();
    for trial in failed {
        let Seen::Exit(reason) = seen(trial) else {
            continue;
        };
        let of = out.entry(reason).or_insert_with(|| ExitPrinted {
            error_lines: BTreeSet::new(),
            all: true,
        });
        let Printed::Lines(ids) = &trial.printed else {
            of.all = false;
            continue;
        };
        of.all &= !trial.output_cut;
        let held = ids.iter().map(|id| &lines.held[*id as usize]);
        let errors = held.filter(|h| h.looks_like_error);
        of.error_lines.extend(errors.map(|h| h.shape.clone()));
    }
    out
}

/// The error lines that tell trials with the same exit status apart. Of those a trial printed, the one that most of the others
/// printed too counts, and not the first: which comes first is what changes when threads run in another order.
struct Telling<'a> {
    lines: &'a FailingLines,
    /// For each shape, whether it is an error line that no passing trial printed.
    tells: Vec<bool>,
    can_compare: bool,
    /// For each exit status, how many trials printed each shape.
    shared: HashMap<String, Vec<u32>>,
}

impl<'a> Telling<'a> {
    fn new(lines: &'a FailingLines, passing: &PassingLines) -> Telling<'a> {
        let unseen = lines.unseen(passing);
        let held = lines.held.iter().zip(unseen);
        Telling {
            lines,
            tells: held.map(|(h, new)| new && h.looks_like_error).collect(),
            can_compare: passing.can_compare(),
            shared: HashMap::new(),
        }
    }

    fn count(&mut self, reason: &str, printed: &Printed) {
        let (Printed::Lines(ids), true) = (printed, self.can_compare) else {
            return;
        };
        let counts = self
            .shared
            .entry(reason.to_owned())
            .or_insert_with(|| vec![0; self.tells.len()]);
        for id in ids.iter().filter(|id| self.tells[**id as usize]) {
            counts[*id as usize] += 1;
        }
    }

    fn sign(&self, reason: String, printed: &Printed) -> Sign {
        if !self.can_compare {
            return Sign::Reason(reason);
        }
        let Printed::Lines(ids) = printed else {
            return Sign::ExitUnread(reason);
        };
        let counts = &self.shared[&reason];
        let most_shared = ids
            .iter()
            .filter(|id| self.tells[**id as usize])
            .max_by_key(|id| (counts[**id as usize], Reverse(**id)));
        match most_shared {
            Some(id) => Sign::ExitWithLine {
                reason,
                line: self.lines.held[*id as usize].shape.clone(),
            },
            None => Sign::Reason(reason),
        }
    }
}

/// Every way in which `failed` failed, in the order of the first trial of each.
pub fn ways(failed: &[FailedTrial], lines: &FailingLines, passing: &PassingLines) -> Vec<Way> {
    let mut order: Vec<usize> = (0..failed.len()).collect();
    order.sort_by_key(|i| failed[*i].seq);
    let mut telling = Telling::new(lines, passing);
    let seen: Vec<Seen> = failed.iter().map(seen).collect();
    for (trial, seen) in failed.iter().zip(&seen) {
        if let Seen::Exit(reason) = seen {
            telling.count(reason, &trial.printed);
        }
    }
    let mut by_sign: BTreeMap<Sign, Vec<usize>> = BTreeMap::new();
    for i in order {
        match &seen[i] {
            Seen::Signs(signs) => {
                for sign in signs {
                    by_sign.entry(sign.clone()).or_default().push(i);
                }
            }
            Seen::Exit(reason) => {
                let sign = telling.sign(reason.clone(), &failed[i].printed);
                by_sign.entry(sign).or_default().push(i);
            }
        }
    }
    // Signs that were seen in exactly the same trials cannot be told apart yet, so they are one group.
    let mut by_members: HashMap<Vec<usize>, Vec<Sign>> = HashMap::new();
    for (sign, members) in by_sign {
        by_members.entry(members).or_default().push(sign);
    }
    let mut ways: Vec<Way> = by_members
        .into_iter()
        .map(|(members, signs)| Way { signs, members })
        .collect();
    ways.sort_by(|a, b| {
        let key = |w: &Way| (failed[w.members[0]].seq, Reverse(w.members.len()));
        key(a).cmp(&key(b)).then_with(|| a.signs.cmp(&b.signs))
    });
    ways
}

/// Counts, for one group at a time, how many of its trials printed each new shape.
struct NewLines<'a> {
    lines: &'a FailingLines,
    unseen: Vec<bool>,
    counts: Vec<u64>,
}

impl NewLines<'_> {
    fn of(&mut self, members: &[usize], failed: &[FailedTrial]) -> Vec<NewLine> {
        // The shapes in the order printed, so that lines that tie stay in it.
        let mut found: Vec<u32> = Vec::new();
        for i in members {
            let Printed::Lines(ids) = &failed[*i].printed else {
                continue;
            };
            for id in ids.iter().filter(|id| self.unseen[**id as usize]) {
                let count = &mut self.counts[*id as usize];
                if *count == 0 {
                    found.push(*id);
                }
                *count += 1;
            }
        }
        found.sort_by_key(|id| Reverse(self.counts[*id as usize]));
        let out = found.iter().take(MAX_NEW_LINES).map(|id| {
            let held = &self.lines.held[*id as usize];
            NewLine {
                example: held.example.clone(),
                place: held.place.clone(),
                trials: self.counts[*id as usize],
                looks_like_error: held.looks_like_error,
            }
        });
        let out = out.collect();
        for id in found {
            self.counts[id as usize] = 0;
        }
        out
    }
}

/// Puts `failed` together by what failed. `passing` is what the passing trials of the same run printed.
pub fn group(failed: &[FailedTrial], lines: &FailingLines, passing: &PassingLines) -> Groups {
    let mut ways = ways(failed, lines, passing);
    let total = ways.len();
    if total > MAX_GROUPS {
        let mut largest: Vec<usize> = (0..total).collect();
        largest.sort_by_key(|i| Reverse(ways[*i].members.len()));
        let kept: BTreeSet<usize> = largest.into_iter().take(MAX_GROUPS).collect();
        let mut at = 0..;
        ways.retain(|_| at.next().is_some_and(|i| kept.contains(&i)));
    }
    let mut new_lines = NewLines {
        lines,
        unseen: lines.unseen(passing),
        counts: vec![0; lines.held.len()],
    };
    let shown = ways
        .into_iter()
        .map(|way| Group {
            outputs_read: way
                .members
                .iter()
                .filter(|i| failed[**i].printed != Printed::Missing)
                .count() as u64,
            new_lines: new_lines.of(&way.members, failed),
            way,
        })
        .collect();
    Groups { total, shown }
}

#[cfg(test)]
#[path = "group_tests.rs"]
mod tests;
