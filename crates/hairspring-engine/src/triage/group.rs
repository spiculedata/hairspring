//! Failing trials put together by what failed, and the lines each group printed that no passing trial did.
use super::shape::{looks_like_error, printable, says_something, shape};
use crate::verdict::failed_ids;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Most new lines a group shows.
pub const MAX_NEW_LINES: usize = 5;
/// Most different line shapes of passing trials that are held.
pub const MAX_PASSING_SHAPES: usize = 200_000;

/// How the reason of a trial that only ended badly begins (see `verdict::judge`). It says how, not why.
const EXIT_REASONS: [&str; 2] = ["exit code ", "terminated "];
/// What a sweep writes after a reason about reruns of the seed, after this separator.
const NOTE_SEPARATOR: &str = " | ";
const NOTES: [&str; 2] = ["same-output reruns ", "not confirmed: "];

/// What the passing trials printed, as line shapes.
#[derive(Debug, Default)]
pub struct PassingLines {
    shapes: HashSet<String>,
    trials: u64,
    full: bool,
}

impl PassingLines {
    /// Adds what one passing trial printed.
    pub fn add_trial<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) {
        self.trials += 1;
        for line in lines {
            let shape = shape(line);
            if self.shapes.contains(&shape) {
                continue;
            }
            if self.shapes.len() >= MAX_PASSING_SHAPES {
                self.full = true;
                return;
            }
            self.shapes.insert(shape);
        }
    }

    pub fn trials(&self) -> u64 {
        self.trials
    }

    /// Whether some shapes were left out because there were too many. No line can then be called new.
    pub fn is_full(&self) -> bool {
        self.full
    }

    fn can_compare(&self) -> bool {
        self.trials > 0 && !self.full
    }
}

/// One failing trial.
#[derive(Debug, Clone, Default)]
pub struct FailedTrial {
    pub seq: u64,
    pub seed: u64,
    /// The ids of the properties that failed in it. When there are none, `reason` decides.
    pub properties: Vec<String>,
    pub reason: String,
    /// What it printed, in the order it was kept. `None` when no output was kept or read.
    pub lines: Option<Vec<String>>,
}

/// What a group's trials have in common.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sign {
    /// This property failed.
    Property(String),
    /// The shape of the reason.
    Reason(String),
    /// The trial ended with this exit status, and this is the shape of the first error line that no passing trial printed.
    ExitWithLine { reason: String, line: String },
}

/// A line that no passing trial printed, apart from its numbers and ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    /// The line as the first of the trials printed it.
    pub example: String,
    /// Trials of the group that printed it.
    pub trials: u64,
    pub looks_like_error: bool,
}

/// Trials that failed in the same way. That is not proof of one bug: two bugs can fail alike, and one bug in two ways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// More than one when properties failed in exactly the same trials.
    pub signs: Vec<Sign>,
    /// Places of its trials in the list that was given, in order of the trials' numbers. A trial in which several properties
    /// failed can be in several groups.
    pub members: Vec<usize>,
    /// Trials of the group whose output could be read.
    pub outputs_read: u64,
    /// The lines most of its trials share come first. Empty when there was no passing output to compare with.
    pub new_lines: Vec<NewLine>,
}

/// A trial's reason without the note a sweep adds about reruns of its seed.
pub fn reason_without_note(reason: &str) -> &str {
    match reason.rsplit_once(NOTE_SEPARATOR) {
        Some((head, note)) if NOTES.iter().any(|n| note.starts_with(n)) => head,
        _ => reason,
    }
}

/// A line of a failing trial, looked at once.
struct Looked<'a> {
    shape: String,
    line: &'a str,
}

/// The lines of a trial that no passing trial printed, each shape once, in the order printed.
fn unseen<'a>(trial: &'a FailedTrial, passing: &PassingLines) -> Vec<Looked<'a>> {
    let mut seen = HashSet::new();
    trial
        .lines
        .iter()
        .flatten()
        .map(|line| Looked {
            shape: shape(line),
            line,
        })
        .filter(|l| says_something(&l.shape) && !passing.shapes.contains(&l.shape))
        .filter(|l| seen.insert(l.shape.clone()))
        .collect()
}

fn signs_of(trial: &FailedTrial, unseen: &[Looked]) -> BTreeSet<Sign> {
    if !trial.properties.is_empty() {
        return trial
            .properties
            .iter()
            .cloned()
            .map(Sign::Property)
            .collect();
    }
    let reason = reason_without_note(&trial.reason);
    let named = failed_ids(reason);
    if !named.is_empty() {
        return named.into_iter().map(Sign::Property).collect();
    }
    let only_an_exit = EXIT_REASONS.iter().any(|r| reason.starts_with(r));
    let line = unseen
        .iter()
        .find(|l| looks_like_error(l.line))
        .filter(|_| only_an_exit);
    let reason = shape(reason);
    BTreeSet::from([match line {
        Some(l) => Sign::ExitWithLine {
            reason,
            line: l.shape.clone(),
        },
        None => Sign::Reason(reason),
    }])
}

fn new_lines(members: &[usize], unseen: &[Vec<Looked>]) -> Vec<NewLine> {
    let mut found: Vec<NewLine> = Vec::new();
    let mut place: HashMap<&str, usize> = HashMap::new();
    for looked in members.iter().flat_map(|i| &unseen[*i]) {
        match place.get(looked.shape.as_str()) {
            Some(at) => found[*at].trials += 1,
            None => {
                place.insert(&looked.shape, found.len());
                found.push(NewLine {
                    example: printable(looked.line),
                    trials: 1,
                    looks_like_error: looks_like_error(looked.line),
                });
            }
        }
    }
    // Stable, so lines that tie stay in the order printed.
    found.sort_by_key(|l| std::cmp::Reverse((l.trials, l.looks_like_error)));
    found.truncate(MAX_NEW_LINES);
    found
}

/// Puts failing trials together by what failed, in the order the groups first failed.
pub fn group(failed: &[FailedTrial], passing: &PassingLines) -> Vec<Group> {
    let mut order: Vec<usize> = (0..failed.len()).collect();
    order.sort_by_key(|i| failed[*i].seq);
    let unseen: Vec<Vec<Looked>> = failed.iter().map(|t| unseen(t, passing)).collect();
    let mut by_sign: BTreeMap<Sign, Vec<usize>> = BTreeMap::new();
    for i in order {
        for sign in signs_of(&failed[i], &unseen[i]) {
            by_sign.entry(sign).or_default().push(i);
        }
    }
    // Signs that were seen in exactly the same trials cannot be told apart yet, so they are one group.
    let mut by_members: BTreeMap<Vec<usize>, Vec<Sign>> = BTreeMap::new();
    for (sign, members) in by_sign {
        by_members.entry(members).or_default().push(sign);
    }
    let mut groups: Vec<Group> = by_members
        .into_iter()
        .map(|(members, signs)| Group {
            outputs_read: members
                .iter()
                .filter(|i| failed[**i].lines.is_some())
                .count() as u64,
            new_lines: match passing.can_compare() {
                true => new_lines(&members, &unseen),
                false => Vec::new(),
            },
            signs,
            members,
        })
        .collect();
    groups.sort_by(|a, b| {
        let first = |g: &Group| failed[g.members[0]].seq;
        (first(a), std::cmp::Reverse(a.members.len()), &a.signs).cmp(&(
            first(b),
            std::cmp::Reverse(b.members.len()),
            &b.signs,
        ))
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::{judge, TrialFacts, Verdict};

    fn trial(seq: u64, properties: &[&str], reason: &str, lines: Option<&[&str]>) -> FailedTrial {
        FailedTrial {
            seq,
            seed: 100 + seq,
            properties: properties.iter().map(|s| s.to_string()).collect(),
            reason: reason.into(),
            lines: lines.map(|l| l.iter().map(|s| s.to_string()).collect()),
        }
    }

    fn passing(trials: &[&[&str]]) -> PassingLines {
        let mut p = PassingLines::default();
        for t in trials {
            p.add_trial(t.iter().copied());
        }
        p
    }

    fn members(groups: &[Group]) -> Vec<Vec<usize>> {
        groups.iter().map(|g| g.members.clone()).collect()
    }

    /// The reason the engine gives a trial that ended with this code or signal.
    fn ended(code: Option<i32>, signal: Option<i32>) -> String {
        match judge(&TrialFacts {
            exit_code: code,
            signal,
            ..TrialFacts::default()
        }) {
            Verdict::Violation(reason) => reason,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nothing_failed_nothing_grouped() {
        assert!(group(&[], &PassingLines::default()).is_empty());
    }

    #[test]
    fn the_same_property_is_one_group_whatever_the_reason_says() {
        let g = group(
            &[
                trial(
                    3,
                    &["stock.ok"],
                    "always 'stock.ok' was false 1 time(s)",
                    None,
                ),
                trial(
                    9,
                    &["stock.ok"],
                    "always 'stock.ok' was false 7 time(s)",
                    None,
                ),
                trial(10, &["paid.once"], "x", None),
            ],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![0, 1], vec![2]]);
        assert_eq!(g[0].signs, [Sign::Property("stock.ok".into())]);
    }

    #[test]
    fn properties_that_failed_in_exactly_the_same_trials_are_one_group() {
        let both = ["b", "a"];
        let g = group(
            &[trial(1, &both, "", None), trial(2, &both, "", None)],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![0, 1]]);
        assert_eq!(
            g[0].signs,
            [Sign::Property("a".into()), Sign::Property("b".into())]
        );
    }

    #[test]
    fn a_property_that_also_failed_alone_has_a_group_of_its_own() {
        let g = group(
            &[trial(1, &["a", "b"], "", None), trial(2, &["a"], "", None)],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![0, 1], vec![0]]);
    }

    #[test]
    fn a_reason_is_compared_without_its_numbers_and_without_the_note_about_reruns() {
        let g = group(
            &[
                trial(
                    1,
                    &[],
                    "order 17 was paid 2 times | same-output reruns 3/3",
                    None,
                ),
                trial(
                    2,
                    &[],
                    "order 4 was paid 3 times | not confirmed: out of budget",
                    None,
                ),
                trial(3, &[], "order 4 was lost", None),
            ],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![0, 1], vec![2]]);
        assert_eq!(
            reason_without_note("a | b"),
            "a | b",
            "the program's own text"
        );
    }

    #[test]
    fn a_property_named_only_in_the_reason_counts_as_that_property() {
        // A backend that stores no property counts still names the failed ids in the reason.
        let reason = |thread: &str, n: u32| {
            format!("always 'stock.ok' was false {n} time(s) (proc p1, thread {thread}, ordinal {n}): stock went below zero")
        };
        let g = group(
            &[
                trial(1, &[], &reason("main", 1), None),
                trial(2, &[], &reason("worker", 5), None),
            ],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![0, 1]]);
        assert_eq!(g[0].signs, [Sign::Property("stock.ok".into())]);
    }

    #[test]
    fn different_exit_codes_and_signals_are_different_groups() {
        let reasons = [
            ended(Some(3), None),
            ended(Some(4), None),
            ended(None, Some(6)),
            ended(None, Some(11)),
            ended(None, None),
        ];
        let trials: Vec<_> = reasons
            .iter()
            .enumerate()
            .map(|(i, r)| trial(i as u64, &[], r, None))
            .collect();
        assert_eq!(group(&trials, &PassingLines::default()).len(), 5);
    }

    #[test]
    fn an_exit_status_is_told_apart_by_the_first_error_line_that_no_passing_trial_printed() {
        let code = ended(Some(1), None);
        let p = passing(&[&["started 1", "ERROR retrying 3"]]);
        let g = group(
            &[
                trial(
                    1,
                    &[],
                    &code,
                    Some(&["started 5", "ERROR retrying 9", "ERROR stock is -1"]),
                ),
                trial(
                    2,
                    &[],
                    &code,
                    Some(&["started 6", "ERROR cannot read order 7"]),
                ),
                trial(3, &[], &code, Some(&["started 7", "ERROR stock is -4"])),
            ],
            &p,
        );
        assert_eq!(members(&g), [vec![0, 2], vec![1]]);
        assert!(
            matches!(&g[0].signs[..], [Sign::ExitWithLine { line, .. }] if line.starts_with("ERROR stock")),
            "{:?}",
            g[0].signs
        );
    }

    #[test]
    fn an_exit_status_with_no_error_line_of_its_own_stays_as_coarse_as_it_is() {
        let code = ended(Some(1), None);
        let g = group(
            &[
                trial(1, &[], &code, Some(&["a new line"])),
                trial(2, &[], &code, Some(&["another line"])),
                trial(3, &[], &code, None),
            ],
            &passing(&[&["started"]]),
        );
        assert_eq!(members(&g), [vec![0, 1, 2]]);
        assert_eq!(g[0].signs, [Sign::Reason(code)]);
        assert_eq!(g[0].outputs_read, 2);
    }

    #[test]
    fn the_output_never_splits_a_group_that_has_a_better_sign() {
        let g = group(
            &[
                trial(1, &["a"], "", Some(&["ERROR one thing"])),
                trial(2, &["a"], "", Some(&["ERROR other thing"])),
            ],
            &passing(&[&["ok"]]),
        );
        assert_eq!(members(&g), [vec![0, 1]]);
    }

    #[test]
    fn new_lines_are_those_no_passing_trial_printed_with_the_most_shared_first() {
        let g = group(
            &[
                trial(
                    1,
                    &["a"],
                    "",
                    Some(&[
                        "started 9",
                        "cache 1 rebuilt",
                        "ERROR stock -1",
                        "cache 2 rebuilt",
                    ]),
                ),
                trial(
                    2,
                    &["a"],
                    "",
                    Some(&["started 9", "late 3", "ERROR stock -2"]),
                ),
            ],
            &passing(&[&["started 1"], &["started 2", "late 1"]]),
        );
        assert_eq!(
            g[0].new_lines,
            [
                NewLine {
                    example: "ERROR stock -1".into(),
                    trials: 2,
                    looks_like_error: true
                },
                NewLine {
                    example: "cache 1 rebuilt".into(),
                    trials: 1,
                    looks_like_error: false
                },
            ]
        );
    }

    #[test]
    fn with_no_passing_output_no_line_is_called_new() {
        let g = group(
            &[trial(1, &["a"], "", Some(&["ERROR x"]))],
            &PassingLines::default(),
        );
        assert!(g[0].new_lines.is_empty());
    }

    #[test]
    fn a_group_shows_a_bounded_number_of_new_lines() {
        let words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];
        let g = group(&[trial(1, &["a"], "", Some(&words))], &passing(&[&["ok"]]));
        assert_eq!(g[0].new_lines.len(), MAX_NEW_LINES);
        assert_eq!(g[0].new_lines[0].example, "alpha", "in the order printed");
    }

    #[test]
    fn groups_come_in_the_order_their_first_trials_failed_whatever_the_order_given() {
        let g = group(
            &[trial(8, &["b"], "", None), trial(2, &["a"], "", None)],
            &PassingLines::default(),
        );
        assert_eq!(members(&g), [vec![1], vec![0]]);
    }
}
