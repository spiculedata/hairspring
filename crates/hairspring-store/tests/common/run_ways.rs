//! What a store keeps of the ways a finished run failed, and how the earlier runs of a target are found: the same on both
//! backends.
use hairspring_store::*;
use std::collections::BTreeSet;

const RULES: u32 = 1;

fn run(s: &dyn Store, target: &str, at: i64, state: Option<RunState>) -> String {
    let new = NewRun {
        target: target.into(),
        backend: "sim".into(),
        seed: 1,
        config_json: format!("{{\"at\":{at}}}"),
    };
    let id = s.create_run(&new, at).unwrap().id;
    if let Some(state) = state {
        assert!(s.finish_run(&id, state, 1, 1, None, at + 1).unwrap());
    }
    id
}

fn set(signs: &[&str]) -> BTreeSet<String> {
    signs.iter().map(|s| s.to_string()).collect()
}

fn put(s: &dyn Store, run_id: &str, rules: u32, whole: bool, signs: &[&str]) -> bool {
    s.put_run_ways(&NewRunWays {
        run_id: run_id.into(),
        rules,
        whole,
        answered: true,
        reports_lost: false,
        out_of_time: false,
        summary_json: format!("{{\"n\":{}}}", signs.len()),
        signs: set(signs),
        ..Default::default()
    })
    .unwrap()
}

fn left(s: &dyn Store, run_id: &str) -> Vec<String> {
    let found = s.earlier_runs_without_ways(run_id, RULES, 9).unwrap();
    found.into_iter().map(|r| r.run_id).collect()
}

fn first(s: &dyn Store, run_id: &str, sign: &str) -> Option<String> {
    let asked = [sign.to_string(), "never".to_string()];
    let found = s.first_runs_with_signs(run_id, RULES, &asked).unwrap();
    assert!(!found.contains_key("never"));
    found.get(sign).map(|f| f.run_id.clone())
}

pub fn all(make: &dyn Fn() -> std::sync::Arc<dyn Store>) {
    earlier_runs_are_the_finished_ones_of_the_target_newest_first(&*make());
    ways_are_kept_for_a_finished_run_and_found_by_sign(&*make());
    another_version_of_the_rules_counts_as_not_looked_at(&*make());
    ways_go_with_their_run(&*make());
    a_run_that_time_runs_out_for_is_tried_in_turn_and_then_left(&*make());
    runs_that_time_ran_out_for_come_after_those_nobody_looked_at(&*make());
}

fn runs_that_time_ran_out_for_come_after_those_nobody_looked_at(s: &dyn Store) {
    let [a, b, c] = [10, 20, 20].map(|at| run(s, "t", at, Some(RunState::Failed)));
    let now = run(s, "t", 40, Some(RunState::Failed));
    let keep = |id: &str, out_of_time: bool, answered: bool| {
        let new = NewRunWays {
            run_id: id.into(),
            rules: RULES,
            whole: !out_of_time,
            answered,
            reports_lost: true,
            out_of_time,
            summary_json: "{}".into(),
            signs: set(&["x"]),
            ..Default::default()
        };
        assert!(s.put_run_ways(&new).unwrap());
    };
    assert!(s.keeps_run_ways().unwrap());
    keep(&c, true, true);
    assert_eq!(left(s, &now), [b.as_str(), &a, &c]);
    keep(&b, false, false);
    assert_eq!(left(s, &now), [a.as_str(), &c]);
    let count = s.count_earlier_runs(&now, RULES).unwrap();
    assert_eq!((count.not_looked_at, count.in_part), (1, 1));
    assert_eq!(count.with_answers, 0, "b has no answer and c is in part");
    keep(&b, false, true);
    let count = s.count_earlier_runs(&now, RULES).unwrap();
    assert_eq!((count.with_answers, count.reports_lost), (1, 1));
    // Made in the same millisecond: the order of storing decides.
    let firsts = s.first_runs_with_signs(&now, RULES, &["x".to_string()]);
    assert_eq!(firsts.unwrap()["x"].run_id, b);
}

fn timed(s: &dyn Store, id: &str, out_of_time: bool) {
    let new = NewRunWays {
        run_id: id.into(),
        rules: RULES,
        whole: !out_of_time,
        answered: true,
        reports_lost: false,
        out_of_time,
        summary_json: format!("{{\"cut\":{out_of_time}}}"),
        signs: set(&["x"]),
        ..Default::default()
    };
    assert!(s.put_run_ways(&new).unwrap());
}

fn a_run_that_time_runs_out_for_is_tried_in_turn_and_then_left(s: &dyn Store) {
    let [a, b] = [10, 20].map(|at| run(s, "t", at, Some(RunState::Failed)));
    let now = run(s, "t", 30, Some(RunState::Failed));
    timed(s, &a, true);
    timed(s, &b, true);
    assert_eq!(left(s, &now), [b.as_str(), &a]);
    timed(s, &b, true);
    assert_eq!(
        left(s, &now),
        [a.as_str()],
        "the last try is for somebody who opens it"
    );
    timed(s, &b, true);
    let count = s.count_earlier_runs(&now, RULES).unwrap();
    assert_eq!((count.not_looked_at, count.in_part), (0, 2));
    // A look that saw everything stays when another one runs out of time.
    timed(s, &a, false);
    timed(s, &a, true);
    assert!(left(s, &now).is_empty());
    let kept = s.get_run_ways(&a, RULES).unwrap().unwrap();
    assert_eq!(
        (kept.summary_json.as_str(), kept.tries),
        ("{\"cut\":false}", 0)
    );
    assert_eq!(s.get_run_ways(&b, RULES).unwrap().unwrap().tries, MAX_TRIES);
    assert_eq!(s.count_earlier_runs(&now, RULES).unwrap().with_answers, 1);
    // Other rules start from nothing.
    let count = s.count_earlier_runs(&now, RULES + 1).unwrap();
    assert_eq!(count.not_looked_at, 2);
}

fn earlier_runs_are_the_finished_ones_of_the_target_newest_first(s: &dyn Store) {
    use RunState::*;
    let a = run(s, "t", 10, Some(Passed));
    let other = run(s, "T", 11, Some(Passed));
    let b = run(s, "t", 12, Some(Cancelled));
    // Three in the same millisecond: the order of storing decides.
    let c = run(s, "t", 20, Some(Failed));
    let now = run(s, "t", 20, Some(Failed));
    let later = run(s, "t", 20, Some(Failed));
    let open = run(s, "t", 15, None);
    let ids = |offset, limit| -> Vec<String> {
        let found = s.earlier_runs(&now, offset, limit).unwrap();
        found.into_iter().map(|r| r.id).collect()
    };
    assert_eq!(ids(0, 10), [c.as_str(), &b, &a]);
    assert_eq!(ids(1, 1), [b.as_str()]);
    let newest = &s.earlier_runs(&now, 1, 1).unwrap()[0];
    assert_eq!(
        (newest.state, newest.config_json.as_str()),
        (Cancelled, "{\"at\":12}")
    );
    for (id, earlier) in [
        (&a, true),
        (&c, true),
        (&now, false),
        (&later, false),
        (&other, false),
        (&open, false),
    ] {
        assert_eq!(s.is_earlier_run(&now, id).unwrap(), earlier, "{id}");
    }
    assert!(!s.is_earlier_run(&now, "run_none").unwrap());
    assert!(s.earlier_runs("run_none", 0, 10).unwrap().is_empty());
    let count = s.count_earlier_runs(&now, RULES).unwrap();
    assert_eq!((count.runs, count.not_looked_at, count.in_part), (3, 3, 0));
}

fn ways_are_kept_for_a_finished_run_and_found_by_sign(s: &dyn Store) {
    let [a, b, c] = [10, 20, 30].map(|at| run(s, "t", at, Some(RunState::Failed)));
    let other = run(s, "u", 5, Some(RunState::Failed));
    let open = run(s, "t", 7, None);
    let now = run(s, "t", 40, Some(RunState::Failed));
    assert!(s.get_run_ways(&a, RULES).unwrap().is_none());
    assert!(s.run_way_signs(&a, RULES).unwrap().is_empty());
    assert_eq!(first(s, &now, "x"), None);

    assert!(!put(s, &open, RULES, true, &["x"]), "it can still change");
    assert!(!put(s, "run_none", RULES, true, &["x"]));
    assert!(put(s, &c, RULES, true, &["x", "y"]));
    assert!(put(s, &other, RULES, true, &["x"]));
    assert_eq!(first(s, &now, "x").as_ref(), Some(&c));
    assert!(put(s, &b, RULES, false, &["x"]));
    assert_eq!(first(s, &now, "x").as_ref(), Some(&b));
    assert_eq!(
        first(s, &c, "y"),
        None,
        "only runs before the one asked about"
    );

    let count = s.count_earlier_runs(&now, RULES).unwrap();
    assert_eq!((count.runs, count.not_looked_at, count.in_part), (3, 1, 1));
    assert_eq!(count.with_answers, 1);
    assert_eq!(left(s, &now), [a.as_str()]);
    // The same again changes nothing, and other ones take their place whole.
    assert!(put(s, &c, RULES, true, &["x", "y"]));
    assert!(put(s, &c, RULES, true, &["z"]));
    assert_eq!(s.run_way_signs(&c, RULES).unwrap(), set(&["z"]));
    assert_eq!(
        s.get_run_ways(&c, RULES).unwrap().unwrap().summary_json,
        "{\"n\":1}"
    );
}

fn another_version_of_the_rules_counts_as_not_looked_at(s: &dyn Store) {
    let a = run(s, "t", 10, Some(RunState::Failed));
    let now = run(s, "t", 20, Some(RunState::Failed));
    assert!(put(s, &a, RULES + 1, true, &["x"]));
    assert!(s.get_run_ways(&a, RULES).unwrap().is_none());
    assert!(s.run_way_signs(&a, RULES).unwrap().is_empty());
    assert_eq!(first(s, &now, "x"), None);
    assert_eq!(s.count_earlier_runs(&now, RULES).unwrap().not_looked_at, 1);
    assert_eq!(left(s, &now), [a]);
}

fn ways_go_with_their_run(s: &dyn Store) {
    let a = run(s, "t", 10, Some(RunState::Failed));
    let now = run(s, "t", 20, Some(RunState::Failed));
    assert!(put(s, &a, RULES, true, &["x"]));
    let dry = s
        .retention_delete(std::slice::from_ref(&a), 1_000, true)
        .unwrap();
    assert!(dry.error.is_none());
    assert_eq!(first(s, &now, "x").as_ref(), Some(&a));
    let done = s
        .retention_delete(std::slice::from_ref(&a), 1_000, false)
        .unwrap();
    assert!(done.error.is_none(), "{:?}", done.error);
    assert_eq!(first(s, &now, "x"), None);
    assert!(s.run_way_signs(&a, RULES).unwrap().is_empty());
    assert_eq!(s.count_earlier_runs(&now, RULES).unwrap().runs, 0);
}
