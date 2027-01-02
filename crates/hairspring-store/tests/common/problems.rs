//! The problems of a target over its runs: the same on both backends.
use hairspring_store::*;
use std::collections::BTreeSet;
use std::sync::Arc;

const RULES: u32 = 1;

fn run(s: &dyn Store, target: &str, at: i64, state: RunState) -> String {
    let new = NewRun {
        target: target.into(),
        backend: "sim".into(),
        seed: 1,
        config_json: "{}".into(),
    };
    let id = s.create_run(&new, at).unwrap().id;
    assert!(s.finish_run(&id, state, 1, 1, None, at + 1).unwrap());
    id
}

fn failure(s: &dyn Store, run_id: &str, at: i64) -> String {
    let new = NewFailure {
        run_id: run_id.into(),
        target: "t".into(),
        message: "m".into(),
        original_len: 1,
        shrunk_len: 1,
        bundle_hash: "0".repeat(64),
        steps_json: "[]".into(),
    };
    s.add_failure(&new, at).unwrap().id
}

fn confirmation(failure_id: &str) -> NewConfirmation {
    NewConfirmation {
        id: format!("conf_{failure_id}"),
        failure_id: failure_id.into(),
        runner: "local-1".into(),
        runner_trusted: true,
        checks: vec![NewCheck {
            kind: "same_seed_rerun".into(),
            status: "pass".into(),
            passed: 1,
            failed: 0,
            inconclusive: 0,
            command: String::new(),
            detail_json: "{}".into(),
            artefacts_json: "[]".into(),
            environment_json: "{}".into(),
            started_at: 1,
            finished_at: 2,
        }],
    }
}

fn problem(name: &str, trials: u64, failures: &[&str]) -> RunProblem {
    RunProblem {
        problem: name.into(),
        name: format!("{name} failed"),
        told_apart: name != "exit",
        trials,
        first_seq: (trials > 0).then_some(3),
        failures: failures.iter().map(|f| f.to_string()).collect(),
    }
}

fn keep(s: &dyn Store, run_id: &str, problems: Vec<RunProblem>, from_branch: bool) {
    let new = NewRunWays {
        run_id: run_id.into(),
        rules: RULES,
        whole: true,
        answered: true,
        reports_lost: false,
        out_of_time: false,
        summary_json: "{}".into(),
        signs: BTreeSet::new(),
        problems,
        problems_left_out: 0,
        from_branch,
    };
    assert!(s.put_run_ways(&new).unwrap());
}

fn page(s: &dyn Store, target: Option<&str>) -> Vec<ProblemRow> {
    s.list_problems(target, RULES, 0, 50).unwrap()
}

fn names(rows: &[ProblemRow]) -> Vec<(&str, &str)> {
    let pairs = rows.iter();
    pairs
        .map(|r| (r.target.as_str(), r.problem.as_str()))
        .collect()
}

pub fn all(make: &dyn Fn() -> Arc<dyn Store>) {
    a_problem_is_one_row_over_the_runs_of_its_target(&*make());
    only_what_is_kept_by_these_rules_of_runs_that_are_there_counts(&*make());
    the_runs_and_the_checked_failures_of_a_problem_are_listed(&*make());
    runs_to_look_at_are_the_finished_ones_that_did_not_pass(&*make());
}

fn a_problem_is_one_row_over_the_runs_of_its_target(s: &dyn Store) {
    let [a, b, c] = [10, 20, 30].map(|at| run(s, "t", at, RunState::Failed));
    let other = run(s, "u", 25, RunState::Failed);
    keep(
        s,
        &a,
        vec![problem("x", 2, &[]), problem("y", 1, &[])],
        false,
    );
    keep(s, &b, vec![problem("x", 3, &[])], true);
    keep(
        s,
        &c,
        vec![problem("x", 0, &[]), problem("exit", 1, &[])],
        false,
    );
    keep(s, &other, vec![problem("x", 7, &[])], false);
    let rows = page(s, None);
    assert_eq!(
        names(&rows),
        [("t", "exit"), ("t", "x"), ("u", "x"), ("t", "y")],
        "the last seen first"
    );
    let x = &rows[1];
    assert_eq!((x.runs, x.trials), (3, 5));
    assert_eq!((x.runs_without_trials, x.runs_from_branch), (1, 1));
    assert_eq!(
        (x.first.run_id.as_str(), x.first.created_at),
        (a.as_str(), 10)
    );
    assert_eq!(
        (x.last.run_id.as_str(), x.last.created_at),
        (c.as_str(), 30)
    );
    assert_eq!((x.name.as_str(), x.told_apart), ("x failed", true));
    assert!(!rows[0].told_apart);
    assert_eq!(names(&page(s, Some("u"))), [("u", "x")]);
    assert!(page(s, Some("none")).is_empty());
    let second = s.list_problems(None, RULES, 1, 2).unwrap();
    assert_eq!(names(&second), [("t", "x"), ("u", "x")]);
}

fn only_what_is_kept_by_these_rules_of_runs_that_are_there_counts(s: &dyn Store) {
    let a = run(s, "t", 10, RunState::Failed);
    let b = run(s, "t", 20, RunState::Failed);
    keep(s, &a, vec![problem("x", 2, &[])], false);
    keep(s, &b, vec![problem("x", 2, &[])], false);
    // The same again takes its place.
    keep(s, &b, vec![problem("x", 1, &[])], false);
    assert_eq!(page(s, None)[0].trials, 3);
    assert!(s.list_problems(None, RULES + 1, 0, 9).unwrap().is_empty());
    let gone = s.retention_delete(&[b], 1_000, false).unwrap();
    assert!(gone.error.is_none(), "{:?}", gone.error);
    let rows = page(s, None);
    assert_eq!((rows[0].runs, rows[0].trials), (1, 2));
    assert_eq!(rows[0].last.run_id, a);
}

fn the_runs_and_the_checked_failures_of_a_problem_are_listed(s: &dyn Store) {
    let [a, b] = [10, 20].map(|at| run(s, "t", at, RunState::Failed));
    let (f, g) = (failure(s, &a, 11), failure(s, &b, 21));
    keep(s, &a, vec![problem("x", 2, &[&f])], false);
    keep(
        s,
        &b,
        vec![problem("x", 1, &[&g]), problem("y", 1, &[&g])],
        true,
    );
    let seen = s.problem_runs("t", "x", RULES, 0, 9).unwrap();
    let ids: Vec<&str> = seen.iter().map(|r| r.run.run_id.as_str()).collect();
    assert_eq!(ids, [b.as_str(), &a], "the newest first");
    assert_eq!((seen[1].trials, seen[1].first_seq), (2, Some(3)));
    assert_eq!(seen[1].failures, [f.as_str()]);
    assert_eq!(
        (seen[0].state, seen[0].from_branch),
        (RunState::Failed, true)
    );
    assert_eq!(s.problem_runs("t", "x", RULES, 1, 9).unwrap().len(), 1);
    assert!(s.problem_runs("u", "x", RULES, 0, 9).unwrap().is_empty());
    let row = &page(s, None)[0];
    assert_eq!(row.failures, 2);
    let checked = || s.checked_failures_of_problem("t", "x", RULES, 9).unwrap();
    assert!(checked().is_empty());
    for (id, at) in [(&f, 31), (&g, 32)] {
        s.add_confirmation(&confirmation(id), at).unwrap();
    }
    assert_eq!(checked(), [g.as_str(), &f], "those of the newest run first");
    let of = |target, problem, limit| {
        s.checked_failures_of_problem(target, problem, RULES, limit)
            .unwrap()
    };
    assert_eq!(of("t", "x", 1), [g.as_str()]);
    assert_eq!(of("t", "y", 9), [g.as_str()]);
    assert!(of("u", "x", 9).is_empty());
}

fn runs_to_look_at_are_the_finished_ones_that_did_not_pass(s: &dyn Store) {
    let [a, b] = [10, 20].map(|at| run(s, "t", at, RunState::Failed));
    run(s, "t", 30, RunState::Passed);
    let c = run(s, "u", 40, RunState::Cancelled);
    let going = NewRun {
        target: "t".into(),
        backend: "sim".into(),
        seed: 1,
        config_json: "{}".into(),
    };
    s.create_run(&going, 50).unwrap();
    let left = |target| -> Vec<String> {
        let found = s.runs_without_problems(target, RULES, 9).unwrap();
        found.into_iter().map(|r| r.run_id).collect()
    };
    assert_eq!(left(None), [c.as_str(), &b, &a]);
    assert_eq!(left(Some("t")), [b.as_str(), &a]);
    keep(s, &b, Vec::new(), false);
    assert_eq!(left(Some("t")), [a.as_str()]);
    let count = s.count_problem_runs(None, RULES).unwrap();
    assert_eq!((count.runs, count.not_looked_at, count.in_part), (3, 2, 0));
    assert_eq!(s.count_problem_runs(Some("t"), RULES).unwrap().runs, 2);
}
