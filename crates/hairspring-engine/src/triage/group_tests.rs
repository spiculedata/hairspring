use super::*;
use crate::verdict::{judge, TrialFacts, Verdict};

type Trial<'a> = (u64, &'a [&'a str], &'a str, Option<&'a [&'a str]>);

fn trial<'a>(
    seq: u64,
    properties: &'a [&'a str],
    reason: &'a str,
    lines: Option<&'a [&'a str]>,
) -> Trial<'a> {
    (seq, properties, reason, lines)
}

fn passing(trials: &[&[&str]]) -> PassingLines {
    let mut p = PassingLines::default();
    for t in trials {
        p.add_trial(t.iter().copied());
    }
    p
}

fn all(trials: &[Trial], passing: &PassingLines) -> Groups {
    let mut lines = FailingLines::default();
    let mut read = |seq: u64, printed: &[&str]| {
        let place = |line| Place {
            seq,
            service: None,
            stream: "stdout",
            line,
        };
        Printed::Lines(lines.add_trial((1..).map(place).zip(printed.iter().copied())))
    };
    let failed: Vec<FailedTrial> = trials
        .iter()
        .map(|(seq, properties, reason, printed)| FailedTrial {
            seq: *seq,
            seed: 100 + seq,
            properties: properties.iter().map(|p| Arc::from(*p)).collect(),
            reason: reason.to_string(),
            printed: printed.map_or(Printed::Missing, |p| read(*seq, p)),
            output_cut: false,
        })
        .collect();
    super::group(&failed, &lines, passing)
}

fn group(trials: &[Trial], passing: &PassingLines) -> Vec<Group> {
    all(trials, passing).shown
}

fn members(groups: &[Group]) -> Vec<Vec<usize>> {
    groups.iter().map(|g| g.way.members.clone()).collect()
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
    assert_eq!(g[0].way.signs, [Sign::Property("stock.ok".into())]);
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
        g[0].way.signs,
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
    assert_eq!(g[0].way.signs, [Sign::Property("stock.ok".into())]);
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
fn an_exit_status_is_told_apart_by_the_error_line_that_no_passing_trial_printed() {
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
        matches!(&g[0].way.signs[..], [Sign::ExitWithLine { line, .. }] if line.starts_with("ERROR stock")),
        "{:?}",
        g[0].way.signs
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
    assert_eq!(members(&g), [vec![0, 1], vec![2]]);
    assert_eq!(g[0].way.signs, [Sign::Reason(code.clone())]);
    assert_eq!(g[0].outputs_read, 2);
    assert_eq!(g[1].way.signs, [Sign::ExitUnread(code)], "nobody can say");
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
        g[0].new_lines
            .iter()
            .map(|l| (
                l.example.as_str(),
                l.trials,
                l.looks_like_error,
                l.place.line
            ))
            .collect::<Vec<_>>(),
        [
            ("ERROR stock -1", 2, true, 3),
            ("cache 1 rebuilt", 1, false, 2)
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

#[test]
fn the_order_of_two_error_lines_does_not_make_two_ways() {
    let code = ended(Some(1), None);
    let g = group(
        &[
            trial(1, &[], &code, Some(&["ERROR alpha", "ERROR beta"])),
            trial(2, &[], &code, Some(&["ERROR beta", "ERROR alpha"])),
            trial(3, &[], &code, Some(&["ERROR gamma"])),
        ],
        &passing(&[&["started"]]),
    );
    assert_eq!(members(&g), [vec![0, 1], vec![2]]);
}

#[test]
fn an_error_line_tells_nothing_apart_when_it_cannot_be_compared() {
    let code = ended(Some(1), None);
    let trials = [
        trial(1, &[], &code, Some(&["ERROR retry", "ERROR stock"])),
        trial(2, &[], &code, Some(&["ERROR retry", "ERROR user"])),
        trial(3, &[], &code, None),
    ];
    let mut lost = passing(&[&["ERROR retry"]]);
    assert_eq!(group(&trials, &lost).len(), 3);
    lost.lost_some();
    for none in [PassingLines::default(), lost] {
        let g = group(&trials, &none);
        assert_eq!(members(&g), [vec![0, 1, 2]]);
        assert_eq!(g[0].way.signs, [Sign::Reason(code.clone())]);
    }
}

#[test]
fn many_ways_are_all_counted_and_the_largest_are_shown() {
    let word = |n: usize| format!("lost {}", ["a", "b", "c", "d"][n % 4].repeat(1 + n / 4));
    let reasons: Vec<String> = (0..MAX_GROUPS + 20).map(word).collect();
    let mut trials: Vec<Trial> = reasons
        .iter()
        .enumerate()
        .map(|(i, r)| trial(i as u64, &[], r, None))
        .collect();
    trials.push(trial(900, &[], &reasons[MAX_GROUPS + 19], None));
    let g = all(&trials, &PassingLines::default());
    assert_eq!((g.total, g.shown.len()), (MAX_GROUPS + 20, MAX_GROUPS));
    let last = g.shown.last().unwrap();
    assert_eq!(last.way.members.len(), 2, "a large one is never left out");
    assert_eq!(
        g.shown[0].way.members,
        [0],
        "still in the order they failed"
    );
}

/// 300 trials that each print 8,000 lines and fail one of 400 properties each took over two minutes once.
#[test]
fn many_lines_in_many_groups_are_put_together_quickly() {
    let mut lines = FailingLines::default();
    let word = |n: usize| -> String {
        let letter = |d: u32| char::from(b'a' + (n / 26usize.pow(d) % 26) as u8);
        (0..4).map(letter).collect()
    };
    let text: Vec<String> = (0..8000).map(word).collect();
    let place = Place {
        seq: 0,
        service: None,
        stream: "stdout",
        line: 1,
    };
    let first = lines.add_trial(text.iter().map(|l| (place.clone(), l.as_str())));
    let failed: Vec<FailedTrial> = (0..300u64)
        .map(|seq| FailedTrial {
            seq,
            seed: seq,
            properties: (0..400u64)
                .filter(|p| (seq * 7 + p) % 3 != p % 2)
                .map(|p| Arc::from(format!("p{p}").as_str()))
                .collect(),
            reason: String::new(),
            printed: Printed::Lines(first.clone()),
            output_cut: false,
        })
        .collect();
    let began = std::time::Instant::now();
    let g = super::group(&failed, &lines, &passing(&[&["ok"]]));
    assert!(g.total > 1);
    assert!(began.elapsed().as_secs() < 30, "{:?}", began.elapsed());
}

/// The line that names a way is chosen by what the other trials printed. For another run every error line counts.
#[test]
fn what_was_printed_with_an_exit_status_is_all_its_error_lines_and_whether_any_can_be_missing() {
    let mut lines = FailingLines::default();
    let mut failed = |reason: &str, text: Option<&[&str]>, output_cut: bool| {
        let place = |line| Place {
            seq: 1,
            service: None,
            stream: "stdout",
            line,
        };
        FailedTrial {
            reason: reason.into(),
            printed: text.map_or(Printed::Missing, |t| {
                Printed::Lines(lines.add_trial((1..).map(place).zip(t.iter().copied())))
            }),
            output_cut,
            ..FailedTrial::default()
        }
    };
    let trials = [
        failed("exit code 1", Some(&["ERROR a", "started"]), false),
        failed("exit code 1", Some(&["ERROR b 7"]), false),
        failed("exit code 2", Some(&["ERROR a"]), true),
        failed("exit code 3", None, false),
        failed("lost an order", Some(&["ERROR c"]), false),
    ];
    let found = exits(&trials, &lines);
    let of = |reason: &str| {
        let e = &found[reason];
        let text: Vec<&str> = e.error_lines.iter().map(String::as_str).collect();
        (text, e.all)
    };
    assert_eq!(found.len(), 3, "a reason is not an exit status");
    assert_eq!(of("exit code 1"), (vec!["ERROR a", "ERROR b #"], true));
    assert_eq!(of("exit code 2"), (vec!["ERROR a"], false));
    assert_eq!(of("exit code 3"), (vec![], false));
}

#[test]
fn only_a_sign_of_an_exit_status_has_one() {
    let exit = |s: Sign| s.exit().map(str::to_owned);
    let (reason, line) = ("exit code 1".to_string(), "ERROR x".to_string());
    assert_eq!(exit(Sign::Reason(reason.clone())), Some(reason.clone()));
    assert_eq!(exit(Sign::ExitUnread(reason.clone())), Some(reason.clone()));
    assert_eq!(
        exit(Sign::ExitWithLine {
            reason: reason.clone(),
            line
        }),
        Some(reason)
    );
    assert_eq!(exit(Sign::Reason("lost # orders".into())), None);
    assert_eq!(exit(Sign::Property("a.id".into())), None);
}
