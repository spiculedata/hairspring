//! What failed in the runs of a target, once over all of them.
mod common;
use common::*;
use hairspring_core::bundle::Bundle;
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus};
use hairspring_engine::engine::Engine;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_props::AssertKind::Always;
use hairspring_service::{EarlierLimits, Problem, ProblemPage, ProblemQuery, Service};
use hairspring_store::{NewFailure, NewRun, RunState, Store};
use std::sync::Arc;
use std::time::Duration;
use ReportedVerdict::{Pass, Violation};

const TARGET: &str = "lock-lease";

struct Bench {
    svc: Service,
    store: Arc<dyn Store>,
    engine: Engine,
}

fn bench() -> Bench {
    let (svc, store, engine) = setup();
    Bench { svc, store, engine }
}

fn page_of(b: &Bench, target: Option<&str>) -> ProblemPage {
    let query = ProblemQuery {
        target: target.map(String::from),
        ..ProblemQuery::default()
    };
    b.svc
        .problem_page(&query, EarlierLimits::default())
        .unwrap()
}

fn named<'a>(page: &'a ProblemPage, text: &str) -> &'a Problem {
    let found = page.problems.iter().find(|p| p.guest.failed == text);
    found.unwrap_or_else(|| panic!("{text}: {:?}", page.problems))
}

impl Bench {
    fn end(&self, run_id: &str, state: RunState) {
        assert!(self.store.finish_run(run_id, state, 1, 1, None, 9).unwrap());
    }

    /// A run of trials with the seeds from 1, each of which failed for its reason or passed.
    fn run(&self, reasons: &[Option<&str>]) -> String {
        let job = lease_sweep(&self.svc, &self.engine, &local(), reasons.len() as u64);
        let rows: Vec<_> = reasons
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let verdict = if r.is_some() { Violation } else { Pass };
                let reason = r.unwrap_or_default();
                TrialReport::without_events(i as u64, i as u64 + 1, verdict, reason, 1)
            })
            .collect();
        self.svc
            .ingest_trials(&job.job_id, &local(), &rows)
            .unwrap();
        self.end(&job.run_id, RunState::Failed);
        job.run_id
    }

    /// A stored failure whose bundle has the seed.
    fn failure(&self, run_id: &str, seed: u64, message: &str) -> String {
        let bundle = Bundle::new(seed, "t", vec![]).with_target(TARGET).encode();
        let new = NewFailure {
            run_id: run_id.into(),
            target: TARGET.into(),
            message: message.into(),
            original_len: 1,
            shrunk_len: 1,
            bundle_hash: self.store.put_blob(bundle.as_bytes()).unwrap(),
            steps_json: "[]".into(),
        };
        self.store.add_failure(&new, 5).unwrap().id
    }

    /// A run of a search, which stores its failure and no trial.
    fn search(&self, message: &str) -> (String, String) {
        self.search_on("sim", message)
    }

    fn search_on(&self, backend: &str, message: &str) -> (String, String) {
        let new = NewRun {
            target: TARGET.into(),
            backend: backend.into(),
            seed: 1,
            config_json: "{}".into(),
        };
        let run = self.store.create_run(&new, 3).unwrap().id;
        let failure = self.failure(&run, 1, message);
        self.end(&run, RunState::Failed);
        (run, failure)
    }
}

#[test]
fn what_failed_is_one_row_over_the_runs() {
    let b = bench();
    let first = b.run(&[Some("order 7 was paid twice"), None]);
    let last = b.run(&[
        Some("order 9 was paid twice"),
        Some("order 3 was paid twice"),
        Some("crack"),
    ]);
    let page = page_of(&b, None);
    assert_eq!(page.problems.len(), 2);
    let p = named(&page, "order # was paid twice");
    assert_eq!((p.target.as_str(), p.runs, p.trials), (TARGET, 2, 3));
    assert_eq!(
        (p.runs_without_trials, p.failures, p.best_state),
        (0, 0, None)
    );
    assert_eq!(p.first_seen.run_id, first);
    assert_eq!(p.last_seen.run_id, last);
    assert!(p.told_apart);
    assert_eq!((page.looked_at.runs, page.looked_at.not_looked_at), (2, 0));
    assert!(page.can_keep && !page.looked_at.goes_on);
    assert_eq!(page_of(&b, Some(TARGET)).problems.len(), 2);
    assert!(page_of(&b, Some("other")).problems.is_empty());
}

/// A property has one row, whether it failed alone or with others, and a trial in which two failed is counted for both.
#[test]
fn a_property_has_one_row_whatever_failed_beside_it() {
    let b = bench();
    for falses in [[1, 1], [1, 0]] {
        let job = lease_sweep(&b.svc, &b.engine, &local(), 1);
        let specs = [("a", falses[0]), ("b", falses[1])];
        let specs: Vec<_> = specs
            .iter()
            .map(|(id, f)| (*id, Always, *id, 4 - f, *f))
            .collect();
        let row = Recorder::new().trial(1, &props_multi(&specs), Violation, false);
        b.svc.ingest_trials(&job.job_id, &local(), &[row]).unwrap();
        b.end(&job.run_id, RunState::Failed);
    }
    let page = page_of(&b, None);
    let of = |name| {
        let p = named(&page, name);
        (p.runs, p.trials)
    };
    assert_eq!(of("property a"), (2, 2));
    assert_eq!(of("property b"), (1, 1));
}

#[test]
fn an_exit_status_alone_is_one_row_that_cannot_be_told_apart() {
    let b = bench();
    b.run(&[Some("exit code 1")]);
    b.run(&[Some("exit code 1"), Some("exit code 1")]);
    let page = page_of(&b, None);
    assert_eq!(page.problems.len(), 1);
    let p = named(&page, "exit code 1");
    assert_eq!((p.told_apart, p.runs, p.trials), (false, 2, 3));
}

/// A search stores no trial, so its failure is known by its message and adds no trial to the count.
#[test]
fn a_stored_failure_without_its_trial_is_listed_by_its_message() {
    let b = bench();
    b.run(&[Some("order 7 was paid twice")]);
    let (run, failure) = b.search("order 12 was paid twice");
    let page = page_of(&b, None);
    let p = named(&page, "order # was paid twice");
    assert_eq!((p.runs, p.trials, p.runs_without_trials), (2, 1, 1));
    assert_eq!((p.failures, p.best_state), (1, Some("candidate")));
    let found = b.svc.problem_examples(TARGET, &p.problem, None, None);
    let found = found.unwrap().unwrap();
    let example = found.runs.iter().find(|r| r.run_id == run).unwrap();
    assert_eq!((example.trials, example.first_seq), (0, None));
    assert_eq!(
        (example.failures[0].id.as_str(), example.failures[0].state),
        (failure.as_str(), "candidate")
    );
}

/// The state of a row is the best of its failures, and an example has its own.
#[test]
fn a_confirmed_failure_gives_its_state_to_the_row_of_each_thing_that_failed_with_it() {
    let b = bench();
    let (_, first) = b.search("order 1 was paid twice");
    let (_, second) = b.search("order 2 was paid twice");
    let pass = |kind| CheckResult::new(kind, CheckStatus::Pass).with_counts(1, 0, 0);
    let checks = [
        pass(CheckKind::SameSeedRerun),
        pass(CheckKind::BundleReplay).with_detail("environment_changed", "false"),
    ];
    b.svc
        .record_confirmation(&first, "local", true, &checks)
        .unwrap();
    let page = page_of(&b, None);
    let p = named(&page, "order # was paid twice");
    assert_eq!((p.best_state, p.states_cut), (Some("confirmed"), false));
    let found = b.svc.problem_examples(TARGET, &p.problem, None, None);
    let states: Vec<_> = found
        .unwrap()
        .unwrap()
        .runs
        .into_iter()
        .map(|r| (r.failures[0].id.clone(), r.failures[0].state))
        .collect();
    assert!(states.contains(&(first, "confirmed")) && states.contains(&(second, "candidate")));
}

/// The Hermit backend writes the seed and its reruns round what failed. They say nothing of what failed, so the row is that of
/// the trials that failed so. Another backend writes no frame, so there the text is the program's own.
#[test]
fn the_frame_of_a_hermit_failure_is_no_part_of_what_failed() {
    let b = bench();
    b.run(&[Some("order 7 was paid twice (again)")]);
    for message in [
        "property violated at sched-seed 3 (order 9 was paid twice (again)); reproduced 3/3",
        "deadlock at sched-seed 12 (order 9 was paid twice (again)); reproduced 1/3; 1 rerun inconclusive - not reproducible",
    ] {
        b.search_on("hermit", message);
    }
    let page = page_of(&b, None);
    assert_eq!(page.problems.len(), 1, "{:?}", page.problems);
    let p = named(&page, "order # was paid twice (again)");
    assert_eq!((p.runs, p.trials, p.runs_without_trials), (3, 1, 2));
    b.search("property violated at sched-seed 3 (boom); reproduced 3/3");
    b.search_on("hermit", "property violated at sched-seed x (boom)");
    assert_eq!(page_of(&b, None).problems.len(), 3);
}

/// The failure of a seed belongs to what the trial of that seed failed with, whatever its own message says.
#[test]
fn a_stored_failure_is_put_to_the_trial_of_its_seed() {
    let b = bench();
    let job = lease_sweep(&b.svc, &b.engine, &local(), 2);
    let rows = [
        TrialReport::without_events(0, 1, Violation, "crack", 1),
        TrialReport::without_events(1, 2, Violation, "boom", 1),
    ];
    b.svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
    let id = b.failure(&job.run_id, 2, "the worker words it otherwise");
    b.end(&job.run_id, RunState::Failed);
    let page = page_of(&b, None);
    assert_eq!(page.problems.len(), 2);
    assert_eq!(named(&page, "crack").failures, 0);
    let boom = named(&page, "boom");
    assert_eq!((boom.failures, boom.runs_without_trials), (1, 0));
    let found = b.svc.problem_examples(TARGET, &boom.problem, None, None);
    let runs = found.unwrap().unwrap().runs;
    assert_eq!(
        (runs[0].first_seq, runs[0].failures[0].id.as_str()),
        (Some(1), id.as_str())
    );
}

#[test]
fn runs_are_looked_at_a_bounded_time_and_the_rest_is_counted() {
    let b = bench();
    for _ in 0..3 {
        b.run(&[Some("boom")]);
    }
    let no_time = EarlierLimits {
        fill: Duration::ZERO,
        ..EarlierLimits::default()
    };
    let page = b
        .svc
        .problem_page(&ProblemQuery::default(), no_time)
        .unwrap();
    assert!(page.problems.is_empty());
    assert_eq!((page.looked_at.runs, page.looked_at.not_looked_at), (3, 3));
    assert!(page.looked_at.goes_on);
    assert_eq!(page_of(&b, None).problems[0].runs, 3);
}

#[test]
fn pages_follow_each_other_and_odd_requests_are_refused() {
    let b = bench();
    b.run(&[Some("crack"), Some("boom"), Some("bang")]);
    let ask = |cursor: Option<&str>, limit| {
        let query = ProblemQuery {
            cursor: cursor.map(String::from),
            limit,
            ..ProblemQuery::default()
        };
        b.svc.problem_page(&query, EarlierLimits::default())
    };
    let first = ask(None, Some(2)).unwrap();
    assert_eq!(
        (first.problems.len(), first.next_cursor.as_deref()),
        (2, Some("2"))
    );
    let second = ask(Some("2"), Some(2)).unwrap();
    assert_eq!((second.problems.len(), second.next_cursor), (1, None));
    assert!(ask(Some("x"), None).is_err());
    assert!(ask(Some("999999999"), None).is_err());
    let none = "0".repeat(32);
    for id in [none.as_str(), "", "'"] {
        let found = b.svc.problem_examples(TARGET, id, None, None).unwrap();
        assert!(found.is_none(), "{id}");
    }
}

/// A run whose look ran out of time keeps what was seen of it when the next look sees no more.
#[test]
fn a_look_that_ran_out_of_time_keeps_its_rows() {
    let b = bench();
    b.run(&[Some("boom")]);
    let mut limits = EarlierLimits::default();
    limits.each.time = Duration::ZERO;
    let ask = || {
        b.svc
            .problem_page(&ProblemQuery::default(), limits)
            .unwrap()
    };
    let (first, second) = (ask(), ask());
    assert_eq!(first.looked_at.in_part, 1);
    assert_eq!(first.problems, second.problems);
}
