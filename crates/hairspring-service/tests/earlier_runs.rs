//! The ways a run failed set beside those of the earlier runs of its target.
mod common;
use common::*;
use hairspring_engine::config::Budget;
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_props::AssertKind::Always;
use hairspring_props::TrialDigest;
use hairspring_service::{EarlierLimits, EarlierWays, HistoryCell, Service, StartRun};
use hairspring_store::{now_ms, NewFailure, NewRunInputs, NewRunWays, RunState, Store, MAX_TRIES};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;
use ReportedVerdict::{Inconclusive, Pass, Violation};

/// The version of the rules that the service keeps by.
const RULES: u32 = 2;

struct Bench {
    svc: Service,
    store: Arc<dyn Store>,
    engine: Engine,
}

fn bench() -> Bench {
    let (svc, store, engine) = setup();
    Bench { svc, store, engine }
}

/// A trial of seed `seed` that failed for `reason`, or passed when there is none.
fn trial(seed: u64, reason: Option<&str>) -> (u64, ReportedVerdict, String, Option<String>) {
    match reason {
        Some(r) => (seed, Violation, r.to_string(), None),
        None => (seed, Pass, String::new(), None),
    }
}

type Row = (u64, ReportedVerdict, String, Option<String>);

impl Bench {
    fn start(&self, trials: u64) -> hairspring_service::LeasedJob {
        lease_sweep(&self.svc, &self.engine, &local(), trials)
    }

    fn going(&self, rows: &[Row]) -> String {
        let job = self.start(rows.len().max(1) as u64);
        let reports: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, (seed, verdict, reason, output))| TrialReport {
                output: output.clone(),
                ..TrialReport::without_events(i as u64, *seed, *verdict, reason, 1)
            })
            .collect();
        if !reports.is_empty() {
            self.svc
                .ingest_trials(&job.job_id, &local(), &reports)
                .unwrap();
        }
        job.run_id
    }

    fn end(&self, run_id: &str, state: RunState, trials: u64) {
        let now = now_ms();
        assert!(self
            .store
            .finish_run(run_id, state, trials, trials, None, now)
            .unwrap());
    }

    fn run(&self, rows: &[Row]) -> String {
        let id = self.going(rows);
        let failed = rows.iter().any(|r| r.1 == Violation);
        let state = if failed {
            RunState::Failed
        } else {
            RunState::Passed
        };
        self.end(&id, state, rows.len() as u64);
        id
    }

    /// One trial for each of `seeds`; those in `failing` failed for the reason beside them.
    fn sweep(&self, seeds: std::ops::Range<u64>, failing: &[(u64, &str)]) -> String {
        let rows: Vec<_> = seeds
            .map(|s| trial(s, failing.iter().find(|f| f.0 == s).map(|f| f.1)))
            .collect();
        self.run(&rows)
    }

    fn look(&self, run: &str) -> EarlierWays {
        self.look_with(run, None)
    }

    fn look_with(&self, run: &str, with: Option<&str>) -> EarlierWays {
        let found = self.svc.earlier_ways(run, with, EarlierLimits::default());
        found.unwrap().unwrap()
    }
}

/// Why each mark is not known.
fn whys(e: &EarlierWays) -> Vec<Option<&str>> {
    e.ways.iter().map(|w| w.why).collect()
}

/// A trial that ended with exit code 1 after it printed `text`, or whose output was not kept.
fn crash(seed: u64, text: Option<&str>) -> Row {
    (seed, Violation, "exit code 1".into(), text.and_then(out))
}

fn out(text: &str) -> Option<String> {
    Some(serde_json::json!({"stdout": text, "stderr": ""}).to_string())
}

fn passing(seed: u64) -> Row {
    (seed, Pass, String::new(), out("started\n"))
}

/// For each way of the run: when it was seen, and whether the run compared with has it.
fn marks(e: &EarlierWays) -> Vec<(Option<&str>, Option<&str>)> {
    e.ways.iter().map(|w| (w.seen, w.in_compared)).collect()
}

fn not_seen(e: &EarlierWays) -> Vec<(&str, &str)> {
    let ways = e.not_seen.iter();
    ways.map(|w| (w.guest.failed[0].as_str(), w.here)).collect()
}

fn alike(e: &EarlierWays, what: &str) -> Option<&'static str> {
    e.alike.iter().find(|a| a.what == what).map(|a| a.standing)
}

#[test]
fn an_unknown_run_has_no_answer_and_a_first_run_has_nothing_to_be_compared_with() {
    let b = bench();
    let none = b
        .svc
        .earlier_ways("run_0000000000000000", None, EarlierLimits::default());
    assert!(none.unwrap().is_none());
    let run = b.sweep(1..4, &[(2, "boom")]);
    let e = b.look(&run);
    assert!(e.compared.is_none());
    assert_eq!(e.earlier.runs, 0);
    assert_eq!(marks(&e), [(None, None)], "nothing is called new");
}

#[test]
fn a_way_is_new_or_seen_before_with_its_first_run_and_the_missing_ones_are_listed() {
    let b = bench();
    let first = b.sweep(1..5, &[(1, "lost 3 orders"), (2, "paid 2 times")]);
    let second = b.sweep(1..5, &[(3, "lost 9 orders"), (4, "stock is -1")]);
    let now = b.sweep(
        1..9,
        &[(1, "lost 4 orders"), (2, "no room"), (3, "paid 7 times")],
    );
    let e = b.look(&now);
    assert_eq!(
        marks(&e),
        [
            (Some("before"), Some("yes")),
            (Some("new"), Some("no")),
            (Some("before"), Some("no"))
        ]
    );
    let firsts: Vec<_> = e
        .ways
        .iter()
        .map(|w| w.first_seen.as_ref().map(|f| f.run_id.as_str()))
        .collect();
    assert_eq!(firsts, [Some(first.as_str()), None, Some(&first)]);
    let c = e.compared.as_ref().unwrap();
    assert_eq!(
        (c.run_id.as_str(), c.trials, c.no_answer),
        (second.as_str(), 4, 0)
    );
    assert_eq!((e.run.trials, e.earlier.runs), (8, 2));
    assert_eq!((e.earlier.not_looked_at, e.earlier.in_part), (0, 0));
    assert_eq!(not_seen(&e), [("stock is #", "no")]);
    let gone = &e.not_seen[0];
    assert_eq!(
        (gone.trials, gone.seeds.as_slice()),
        (1, &["4".to_string()][..])
    );
    assert_eq!(
        gone.seeds_ran_here,
        Some(1),
        "seed 4 ran again and did not fail so"
    );
    assert_eq!(gone.seeds_failed_here, Some(0));
}

#[test]
fn a_run_without_a_failure_still_lists_what_was_not_seen() {
    let b = bench();
    b.sweep(1..5, &[(4, "boom")]);
    let now = b.sweep(1..4, &[]);
    let e = b.look(&now);
    assert!(e.ways.is_empty());
    assert_eq!(not_seen(&e), [("boom", "no")]);
    assert_eq!(e.not_seen[0].seeds_ran_here, Some(0), "seed 4 was not run");
    assert_eq!(alike(&e, "seeds"), Some("differs"));
}

#[test]
fn a_seed_without_an_answer_did_not_run_here() {
    let b = bench();
    b.sweep(1..3, &[(1, "boom"), (2, "boom")]);
    let now = b.run(&[(1, Inconclusive, "timed out".into(), None), trial(2, None)]);
    let e = b.look(&now);
    assert_eq!(e.run.no_answer, 1);
    assert_eq!(e.not_seen[0].seeds_ran_here, Some(1));
    assert_eq!(alike(&e, "seeds"), Some("same"));
}

#[test]
fn the_run_compared_with_is_the_newest_that_came_to_a_result_and_can_be_chosen() {
    let b = bench();
    let first = b.sweep(1..3, &[(1, "boom")]);
    let second = b.sweep(1..3, &[(2, "bang")]);
    let cancelled = b.going(&[trial(1, Some("crack"))]);
    b.end(&cancelled, RunState::Cancelled, 1);
    let now = b.sweep(1..3, &[(1, "boom")]);
    let later = b.sweep(1..3, &[]);
    let e = b.look(&now);
    assert_eq!(e.compared.as_ref().unwrap().run_id, second);
    assert_eq!((e.passed_over, e.chosen), (1, false));
    let e = b.look_with(&now, Some(&first));
    assert_eq!(e.compared.as_ref().unwrap().run_id, first);
    assert_eq!(marks(&e), [(Some("before"), Some("yes"))]);
    assert!(e.chosen && e.not_seen.is_empty());
    assert!(b.look_with(&now, Some(&cancelled)).compared.is_some());
    for other in [later.as_str(), &now, "run_0000000000000000", "x'"] {
        let refused = b
            .svc
            .earlier_ways(&now, Some(other), EarlierLimits::default());
        let text = refused.unwrap_err().to_string();
        assert!(text.contains("`with`") && !text.contains(other), "{text}");
    }
}

#[test]
fn properties_that_failed_together_can_be_partly_new() {
    let b = bench();
    let sweep = |b_fails: bool| {
        let job = b.start(2);
        let mut rec = Recorder::new();
        let p = |bad: bool| {
            let (x, y) = (u64::from(bad), u64::from(bad && b_fails));
            props_multi(&[("a.id", Always, "m", 4, x), ("b.id", Always, "m", 4, y)])
        };
        let rows = [
            rec.trial(1, &p(true), Violation, false),
            rec.trial(2, &p(false), Pass, false),
        ];
        b.svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
        b.end(&job.run_id, RunState::Failed, 2);
        job.run_id
    };
    let first = sweep(false);
    let second = sweep(true);
    let e = b.look(&second);
    assert_eq!(marks(&e), [(Some("part"), Some("part"))]);
    assert_eq!(e.ways[0].guest.not_before, ["property b.id"]);
    let seen = e.ways[0].first_seen.as_ref().unwrap();
    assert_eq!((&seen.run_id, seen.whole_way), (&first, false));
    let third = sweep(false);
    let e = b.look(&third);
    assert_eq!(not_seen(&e), [("property a.id", "part")]);
    assert_eq!(e.not_seen[0].guest.not_here, ["property b.id"]);
}

#[test]
fn a_crash_that_cannot_be_told_apart_is_not_called_new() {
    let b = bench();
    // No output of this one was kept: nobody knows which crash it was.
    b.run(&[passing(1), crash(2, None)]);
    let now = b.run(&[passing(1), crash(2, Some("ERROR stock is -1\n"))]);
    let e = b.look(&now);
    assert_eq!(marks(&e), [(Some("not_known"), Some("not_known"))]);
    assert_eq!(whys(&e), [Some("cannot_tell")]);
    let gone = &e.not_seen[0];
    assert_eq!((gone.here, gone.why), ("not_known", Some("cannot_tell")));
    // Another exit status is another way, whatever was printed.
    let next = b.run(&[passing(1), (2, Violation, "exit code 7".into(), None)]);
    assert_eq!(marks(&b.look(&next)), [(Some("new"), Some("no"))]);
}

#[test]
fn a_run_that_stored_no_trial_of_its_failure_is_not_known() {
    let b = bench();
    let bare = b.going(&[]);
    b.end(&bare, RunState::Failed, 40);
    let now = b.sweep(1..3, &[(1, "boom")]);
    let e = b.look(&now);
    let c = e.compared.as_ref().unwrap();
    assert_eq!((c.whole, c.trials, c.trials_stored), (false, 40, 0));
    assert_eq!(marks(&e), [(Some("not_known"), Some("not_known"))]);
    assert_eq!(whys(&e), [Some("in_part")]);
    assert_eq!(alike(&e, "seeds"), Some("not_known"));
    // And the other way round.
    let bare = b.going(&[]);
    b.end(&bare, RunState::Failed, 40);
    assert_eq!(not_seen(&b.look(&bare)), [("boom", "not_known")]);
}

#[test]
fn a_run_that_goes_on_is_compared_as_far_as_it_is_and_nothing_is_kept_of_it() {
    let b = bench();
    b.sweep(1..3, &[(1, "boom"), (2, "bang")]);
    let now = b.going(&[trial(1, Some("boom"))]);
    let e = b.look(&now);
    assert!(!e.finished);
    assert_eq!(marks(&e), [(Some("before"), Some("yes"))]);
    assert_eq!(not_seen(&e), [("bang", "not_known")], "it may still come");
    assert_eq!(e.not_seen[0].why, Some("going_on"));
    b.end(&now, RunState::Failed, 1);
    assert_eq!(not_seen(&b.look(&now)), [("bang", "no")]);
}

#[test]
fn earlier_runs_are_looked_at_a_bounded_time_and_the_rest_is_counted() {
    let b = bench();
    let first = b.sweep(1..2, &[(1, "crack")]);
    for _ in 0..3 {
        b.sweep(1..2, &[(1, "boom")]);
    }
    let now = b.sweep(1..2, &[(1, "crack")]);
    let no_time = EarlierLimits {
        fill: Duration::ZERO,
        ..EarlierLimits::default()
    };
    let e = b.svc.earlier_ways(&now, None, no_time).unwrap().unwrap();
    // The run compared with is always looked at.
    assert_eq!((e.earlier.runs, e.earlier.not_looked_at), (4, 3));
    assert!(e.earlier.goes_on);
    assert_eq!(marks(&e), [(Some("not_before"), Some("no"))]);
    assert_eq!(e.earlier.complete, 1, "what the mark rests on");
    let e = b.look(&now);
    assert_eq!((e.earlier.not_looked_at, e.earlier.goes_on), (0, false));
    assert_eq!(marks(&e), [(Some("before"), Some("no"))]);
    assert_eq!(e.ways[0].first_seen.as_ref().unwrap().run_id, first);
}

#[test]
fn what_differs_between_the_runs_is_said_and_what_is_not_recorded_is_not_known() {
    let b = bench();
    let a = b.sweep(1..3, &[(1, "boom")]);
    let now = b.sweep(1..3, &[(1, "boom")]);
    let e = b.look(&now);
    for (what, standing) in [
        ("program", "not_known"),
        ("settings", "same"),
        ("seeds", "same"),
    ] {
        assert_eq!(alike(&e, what), Some(standing), "{what}");
    }
    let inputs = |run: &str, sha: &str| {
        let new = NewRunInputs {
            run_id: run.into(),
            scheme: "sim/1".into(),
            fields: BTreeMap::from([("hairspring_sha".to_string(), sha.repeat(64))]),
            missing: Vec::new(),
            reporter_id: "w".into(),
            reporter_trusted: true,
            attempt: 1,
        };
        b.store.put_run_inputs(&new, 1).unwrap();
    };
    inputs(&a, "a");
    assert_eq!(alike(&b.look(&now), "program"), Some("not_known"));
    inputs(&now, "b");
    let e = b.look(&now);
    assert_eq!(alike(&e, "program"), Some("differs"));
    assert_eq!(alike(&e, "environment"), None, "a simulation has none");
    let text = serde_json::to_string(&e).unwrap();
    assert!(!text.contains(&"a".repeat(64)), "a digest is never served");
}

#[test]
fn other_settings_are_named() {
    let b = bench();
    b.sweep(1..3, &[(1, "boom")]);
    let req = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 7,
            max_trials: 2,
            wall_secs: 30,
        }),
    };
    let run = b
        .svc
        .start_run_with_mode(&b.engine, &req, RunMode::Search)
        .unwrap();
    b.end(&run.id, RunState::Passed, 2);
    let e = b.look(&run.id);
    let settings = e.alike.iter().find(|a| a.what == "settings").unwrap();
    assert_eq!(settings.standing, "differs");
    assert_eq!(settings.fields, ["budget", "mode"]);
}

#[test]
fn the_bundles_of_two_failed_runs_tell_the_program_and_the_environment() {
    let b = bench();
    let with_bundle = |exe: &str, kernel: &str| {
        let run = b.sweep(1..3, &[(1, "boom")]);
        let bundle = hairspring_core::bundle::Bundle::new(1, "0", Vec::new())
            .with_param("target.exe.sha256", exe.repeat(64))
            .with_param("host.kernel_release", kernel);
        let failure = NewFailure {
            run_id: run.clone(),
            target: "lock-lease".into(),
            message: "boom".into(),
            original_len: 0,
            shrunk_len: 0,
            bundle_hash: b.store.put_blob(bundle.encode().as_bytes()).unwrap(),
            steps_json: "[]".into(),
        };
        b.store.add_failure(&failure, 1).unwrap();
        run
    };
    with_bundle("a", "6.1");
    let same = with_bundle("a", "6.1");
    let e = b.look(&same);
    assert_eq!(alike(&e, "program"), Some("same"));
    assert_eq!(alike(&e, "environment"), Some("same"));
    let other = with_bundle("b", "6.2");
    let e = b.look(&other);
    assert_eq!(alike(&e, "program"), Some("differs"));
    assert_eq!(alike(&e, "environment"), Some("differs"));
}

#[test]
fn the_history_of_a_target_has_its_properties_by_run_and_says_what_is_not_recorded() {
    let b = bench();
    let sweep = |bad: u64, extra: bool| {
        let job = b.start(2);
        let mut rec = Recorder::new();
        let mut ids = vec![("a.id", Always, "m", 4, bad), ("z.id", Always, "m", 4, 0)];
        if extra {
            ids.push(("b.id", Always, "m", 4, 0));
        }
        let p = props_multi(&ids);
        let verdict = if bad > 0 { Violation } else { Pass };
        let rows = [
            rec.trial(1, &p, verdict, false),
            rec.trial(2, &p, verdict, false),
        ];
        b.svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
        finish(&b.svc, &job, &local(), passed(2, Some(2)));
        job.run_id
    };
    let bare = b.sweep(1..3, &[]);
    let clean = sweep(0, false);
    let bad = sweep(1, true);
    let h = b.svc.target_history("lock-lease").unwrap();
    let ids: Vec<_> = h.runs.iter().map(|r| r.run_id.as_str()).collect();
    assert_eq!(ids, [bad.as_str(), &clean, &bare], "newest first");
    let known: Vec<_> = h.runs.iter().map(|r| r.properties_recorded).collect();
    assert_eq!(known, [true, true, false]);
    let names: Vec<_> = h.properties.iter().map(|p| p.guest.id.as_str()).collect();
    assert_eq!(names, ["a.id", "b.id", "z.id"], "a violation comes first");
    let status = |c: &Option<HistoryCell>| c.as_ref().map(|c| c.status);
    let of = |i: usize| h.properties[i].cells.iter().map(status).collect::<Vec<_>>();
    assert_eq!(of(0), [Some("violation"), Some("pass"), None]);
    assert_eq!(of(1), [Some("pass"), None, None]);
    assert_eq!(h.total, 3);
    assert!(b.svc.target_history("none").unwrap().runs.is_empty());
    assert!(b.svc.target_history("").is_err());
}

#[test]
fn a_run_apart_from_the_ordinary_ones_is_not_compared_with_unless_it_is_chosen() {
    let b = bench();
    let plain = b.sweep(1..3, &[(1, "boom")]);
    let ended = |more: serde_json::Value| {
        let mut config = serde_json::json!({"target": "lock-lease", "seed": 1, "budget": null});
        config.as_object_mut().unwrap().extend(
            more.as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        let new = hairspring_store::NewRun {
            target: "lock-lease".into(),
            backend: "sim".into(),
            seed: 1,
            config_json: config.to_string(),
        };
        let id = b.store.create_run(&new, now_ms()).unwrap().id;
        b.end(&id, RunState::Passed, 1);
        id
    };
    let without = ended(serde_json::json!({"without_faults": true}));
    let now = b.sweep(1..3, &[(1, "boom")]);
    let e = b.look(&now);
    assert_eq!((e.compared.unwrap().run_id, e.passed_over), (plain, 1));
    let e = b.look_with(&now, Some(&without));
    let settings = e.alike.iter().find(|a| a.what == "settings").unwrap();
    assert!(settings.fields.contains(&"faults"), "{:?}", settings.fields);
}

/// The reviewer's example: a new crash with exit code 1 was called seen before, with a link to another bug.
#[test]
fn an_exit_code_alone_is_neither_new_nor_seen_before() {
    let b = bench();
    let printing = |text| vec![passing(1), crash(2, Some(text))];
    let silent = || vec![passing(1), crash(2, Some("started\n"))];
    let nothing_kept = || vec![trial(1, None), crash(2, None)];
    for (earlier, now) in [
        (silent(), silent()),
        (nothing_kept(), nothing_kept()),
        (nothing_kept(), silent()),
        (silent(), nothing_kept()),
        (printing("ERROR stock is -1\n"), silent()),
    ] {
        let b = bench();
        b.run(&earlier);
        let e = b.look(&b.run(&now));
        assert_eq!(marks(&e), [(Some("not_known"), Some("not_known"))]);
        assert_eq!(whys(&e), [Some("cannot_tell")]);
        assert!(e.ways[0].first_seen.is_none());
        assert_eq!(e.not_seen.len(), 1, "the old one is not dropped");
    }
    // All was read and the line is in none of it.
    b.run(&silent());
    let e = b.look(&b.run(&printing("ERROR stock is -1\n")));
    assert_eq!(marks(&e), [(Some("new"), Some("no"))]);
}

/// Each run names a crash by the error line that most of its trials share, so the same crash can have another name.
#[test]
fn a_crash_named_by_another_of_its_lines_is_not_called_new() {
    let b = bench();
    let (x, y) = ("ERROR stock is gone\n", "ERROR no such order\n");
    let both = format!("{x}{y}");
    b.run(&[
        passing(1),
        crash(2, Some(&both)),
        crash(3, Some(y)),
        crash(4, Some(y)),
    ]);
    let now = b.run(&[passing(1), crash(2, Some(x))]);
    let e = b.look(&now);
    assert_eq!(marks(&e), [(Some("not_known"), Some("not_known"))]);
    assert_eq!(whys(&e), [Some("cannot_tell")]);
}

#[test]
fn a_run_with_something_missing_does_not_make_a_way_new() {
    let after = |earlier: &dyn Fn(&Bench)| {
        let b = bench();
        earlier(&b);
        let e = b.look(&b.sweep(1..3, &[(1, "boom")]));
        (e.ways[0].seen.unwrap(), e.ways[0].why)
    };
    let ended = |state, rows: &[Row]| {
        let rows = rows.to_vec();
        move |b: &Bench| {
            let id = b.going(&rows);
            b.end(&id, state, rows.len() as u64);
        }
    };
    let in_part = ("not_known", Some("in_part"));
    let passed = [trial(1, None)];
    assert_eq!(after(&ended(RunState::Cancelled, &passed)), in_part);
    assert_eq!(after(&ended(RunState::Cancelled, &[])), in_part);
    assert_eq!(after(&ended(RunState::Error, &[])), in_part);
    // Beside one that is complete it is not seen before, and not called new.
    assert_eq!(
        after(&|b| {
            b.sweep(1..3, &[]);
            ended(RunState::Cancelled, &passed)(b);
        }),
        ("not_before", None)
    );
    let unclear = [(1, Inconclusive, "timed out".to_string(), None)];
    assert_eq!(
        after(&ended(RunState::Inconclusive, &unclear)),
        ("not_known", Some("no_answer"))
    );
    assert_eq!(after(&ended(RunState::Passed, &passed)), ("new", None));
    // A failure is stored and no failing trial: an earlier attempt's trials were replaced.
    assert_eq!(
        after(&|b| {
            let id = b.sweep(1..3, &[]);
            add_failure(b, &id);
        }),
        in_part
    );
}

fn add_failure(b: &Bench, run_id: &str) {
    let bundle = hairspring_core::bundle::Bundle::new(1, "0", Vec::new());
    let failure = NewFailure {
        run_id: run_id.into(),
        target: "lock-lease".into(),
        message: "boom".into(),
        original_len: 0,
        shrunk_len: 0,
        bundle_hash: b.store.put_blob(bundle.encode().as_bytes()).unwrap(),
        steps_json: "[]".into(),
    };
    b.store.add_failure(&failure, 1).unwrap();
}

#[test]
fn a_property_is_not_called_new_where_reports_were_lost() {
    let sweep = |b: &Bench, bad: bool, lost: bool| {
        let job = b.start(2);
        let mut rec = Recorder::new();
        let p = |x: u64| props_multi(&[("a.id", Always, "m", 4, x)]);
        let mut rows = [
            rec.trial(
                1,
                &p(u64::from(bad)),
                if bad { Violation } else { Pass },
                false,
            ),
            rec.trial(2, &p(0), Pass, false),
        ];
        let mut digest = TrialDigest::decode(&rows[1].digest).unwrap();
        digest.flags.report_missing = lost;
        rows[1].digest = digest.encode();
        b.svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
        let state = if bad {
            RunState::Failed
        } else {
            RunState::Passed
        };
        b.end(&job.run_id, state, 2);
        job.run_id
    };
    let b = bench();
    sweep(&b, false, true);
    let now = sweep(&b, true, false);
    let e = b.look(&now);
    assert_eq!(marks(&e), [(Some("not_known"), Some("not_known"))]);
    assert_eq!(whys(&e), [Some("reports_missing")]);
    assert_eq!(
        e.compared.as_ref().unwrap().no_answer,
        1,
        "it says it passed, and nobody knows"
    );
    // Another run that lost none can tell, and the answer says that it goes by that one.
    let b = bench();
    sweep(&b, false, true);
    sweep(&b, false, false);
    let now = sweep(&b, true, false);
    let e = b.look(&now);
    assert_eq!(marks(&e), [(Some("not_before"), Some("no"))]);
    assert_eq!((e.ways[0].complete, e.earlier.complete), (1, 2));
}

#[test]
fn what_failed_together_need_not_have_failed_together_before() {
    let b = bench();
    let sweep = |x: u64, y: u64| {
        let job = b.start(1);
        let mut rec = Recorder::new();
        let p = props_multi(&[("a.id", Always, "m", 4, x), ("b.id", Always, "m", 4, y)]);
        let rows = [rec.trial(1, &p, Violation, false)];
        b.svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
        b.end(&job.run_id, RunState::Failed, 1);
        job.run_id
    };
    let first = sweep(1, 0);
    sweep(0, 1);
    let e = b.look(&sweep(1, 1));
    assert_eq!(e.ways[0].seen, Some("before"));
    let seen = e.ways[0].first_seen.clone().unwrap();
    assert_eq!((seen.run_id, seen.whole_way), (first, false));
    let b = bench();
    let sweep = |reasons: &str| b.sweep(1..2, &[(1, reasons)]);
    let first = sweep("boom");
    let seen = b.look(&sweep("boom")).ways[0].first_seen.clone().unwrap();
    assert_eq!((seen.run_id, seen.whole_way), (first, true));
}

#[test]
fn a_seed_that_failed_otherwise_here_is_told_from_one_that_passed() {
    let b = bench();
    b.sweep(1..4, &[(1, "boom"), (2, "boom"), (3, "boom")]);
    let now = b.sweep(1..4, &[(1, "crack"), (2, "crack")]);
    let gone = &b.look(&now).not_seen[0];
    assert_eq!(
        (gone.seeds_ran_here, gone.seeds_failed_here),
        (Some(3), Some(2))
    );
}

/// A look that had no time is not kept for good.
#[test]
fn a_run_that_time_ran_out_for_is_looked_at_again() {
    let b = bench();
    b.sweep(1..3, &[(1, "crack")]);
    b.sweep(1..3, &[(1, "boom")]);
    let now = b.sweep(1..3, &[(1, "boom")]);
    let mut limits = EarlierLimits::default();
    limits.each.time = Duration::ZERO;
    let e = b.svc.earlier_ways(&now, None, limits).unwrap().unwrap();
    assert_eq!((e.earlier.not_looked_at, e.earlier.in_part), (0, 1));
    assert!(!e.earlier.goes_on, "the page need not ask for it");
    let e = b.look(&now);
    assert_eq!((e.earlier.not_looked_at, e.earlier.in_part), (0, 0));
}

/// The looks made for other runs leave the last try, with more time, to somebody who opens the run or compares with it.
#[test]
fn a_run_that_runs_out_of_time_is_left_by_the_others_and_read_once_more_when_it_is_chosen() {
    let b = bench();
    let older = b.sweep(1..3, &[(1, "crack")]);
    b.sweep(1..3, &[(1, "boom")]);
    b.sweep(1..3, &[(1, "boom")]);
    let now = b.sweep(1..3, &[(1, "crack"), (2, "bang")]);
    let mut limits = EarlierLimits::default();
    limits.each.time = Duration::ZERO;
    for _ in 0..4 {
        b.svc.earlier_ways(&now, None, limits).unwrap().unwrap();
    }
    let e = b.look(&now);
    let basis = &e.earlier;
    assert_eq!((basis.not_looked_at, basis.in_part), (0, 2));
    assert_eq!((basis.complete, basis.goes_on), (1, false));
    let seen: Vec<_> = marks(&e).iter().map(|m| m.0).collect();
    assert_eq!(seen, [Some("before"), Some("not_before")], "never new");
    let basis = b.look_with(&now, Some(&older)).earlier;
    assert_eq!((basis.in_part, basis.complete), (1, 2));
}

/// After the last try nobody reads it again, and it counts as incomplete.
#[test]
fn a_run_that_always_runs_out_of_time_is_given_up_and_stays_incomplete() {
    let b = bench();
    let older = b.sweep(1..3, &[(1, "crack")]);
    b.sweep(1..3, &[(1, "boom")]);
    let now = b.sweep(1..3, &[(1, "bang")]);
    let mut limits = EarlierLimits::default();
    limits.each.time = Duration::ZERO;
    b.svc.earlier_ways(&now, None, limits).unwrap().unwrap();
    let tries = || b.store.get_run_ways(&older, RULES).unwrap().unwrap();
    while tries().tries < MAX_TRIES {
        let again = NewRunWays {
            run_id: older.clone(),
            rules: RULES,
            whole: false,
            answered: true,
            reports_lost: false,
            out_of_time: true,
            summary_json: tries().summary_json,
            signs: BTreeSet::new(),
            ..Default::default()
        };
        assert!(b.store.put_run_ways(&again).unwrap());
    }
    let e = b.look_with(&now, Some(&older));
    assert_eq!((e.earlier.in_part, e.earlier.complete), (1, 1));
    assert!(!e.compared.as_ref().unwrap().whole);
    assert_eq!(marks(&e)[0].0, Some("not_before"));
    assert_eq!(tries().tries, MAX_TRIES);
}

/// A look at a run again that cannot be kept counts that run once.
#[test]
fn a_run_looked_at_again_whose_answer_is_not_kept_is_counted_once() {
    let (b, sqlite) = bench_on_sqlite();
    b.sweep(1..3, &[(1, "crack")]);
    b.sweep(1..3, &[(1, "boom")]);
    let now = b.sweep(1..3, &[(1, "boom")]);
    let mut limits = EarlierLimits::default();
    limits.each.time = Duration::ZERO;
    b.svc.earlier_ways(&now, None, limits).unwrap().unwrap();
    keep_nothing(&sqlite);
    let e = b.svc.earlier_ways(&now, None, limits).unwrap().unwrap();
    assert_eq!((e.earlier.runs, e.earlier.in_part), (2, 1));
    let e = b.look(&now);
    assert_eq!((e.earlier.not_looked_at, e.earlier.in_part), (0, 0));
    assert_eq!(e.earlier.complete, 2);
}

fn bench_on_sqlite() -> (Bench, Arc<hairspring_store::SqliteStore>) {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = hairspring_engine::config::Config::from_registry(&registry);
    let sqlite = Arc::new(hairspring_store::SqliteStore::open_in_memory().unwrap());
    let store: Arc<dyn Store> = sqlite.clone();
    let b = Bench {
        svc: Service::new(store.clone()),
        store,
        engine: Engine::new(registry, config),
    };
    (b, sqlite)
}

/// From now on every write of what is kept fails.
fn keep_nothing(sqlite: &hairspring_store::SqliteStore) {
    let sql =
        "CREATE TRIGGER no_keep BEFORE INSERT ON run_ways BEGIN SELECT RAISE(ABORT, 'no'); END";
    sqlite.with_connection(|c| c.execute_batch(sql).unwrap());
}

/// The answer goes by what was looked at for it when every write fails, and the page need not ask again.
#[test]
fn when_it_cannot_be_kept_the_answer_goes_by_what_it_looked_at() {
    let (b, sqlite) = bench_on_sqlite();
    keep_nothing(&sqlite);
    let first = b.sweep(1..3, &[(1, "boom")]);
    b.sweep(1..3, &[(2, "crack")]);
    b.sweep(1..3, &[(2, "boom")]);
    let now = b.sweep(1..3, &[(1, "boom"), (2, "bang")]);
    let e = b.look(&now);
    assert_eq!(
        marks(&e),
        [(Some("before"), Some("yes")), (Some("new"), Some("no"))]
    );
    assert_eq!(e.ways[0].first_seen.as_ref().unwrap().run_id, first);
    assert_eq!((e.earlier.runs, e.earlier.not_looked_at), (3, 0));
    let no_time = EarlierLimits {
        fill: Duration::ZERO,
        ..EarlierLimits::default()
    };
    let e = b.svc.earlier_ways(&now, None, no_time).unwrap().unwrap();
    assert_eq!((e.earlier.not_looked_at, e.earlier.goes_on), (2, false));
    assert_eq!(e.ways[1].seen, Some("not_before"));
    assert_eq!((e.earlier.complete, e.earlier.in_part), (1, 0));
}

/// A run that is not complete can still show that a way was there.
#[test]
fn an_incomplete_run_that_has_the_way_makes_it_seen_before() {
    let b = bench();
    b.sweep(1..3, &[]);
    let cancelled = b.going(&[trial(1, Some("boom"))]);
    b.end(&cancelled, RunState::Cancelled, 1);
    let now = b.sweep(1..3, &[(1, "boom"), (2, "crack")]);
    let e = b.look(&now);
    assert_eq!(marks(&e)[0].0, Some("before"));
    assert_eq!(e.ways[0].first_seen.as_ref().unwrap().run_id, cancelled);
    assert_eq!(marks(&e)[1].0, Some("not_before"));
    let basis = &e.earlier;
    assert_eq!((basis.runs, basis.complete, basis.in_part), (2, 1, 1));
}
