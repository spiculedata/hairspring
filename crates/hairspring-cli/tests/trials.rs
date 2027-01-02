//! `hairspring trials`, `hairspring output` and `hairspring failures`: a run's trials with the filters of the HTTP API, one
//! trial's output by service, and failures across runs.
use hairspring_engine::config::{Budget, Config};
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::report::RunOutcome;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_service::{Service, StartRun};
use hairspring_store::{SqliteStore, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use ReportedVerdict::{Pass, Violation};

/// What no output may hold as it is: it would move a terminal's cursor or turn text round.
const HOSTILE: &str = "red \u{1b}[31m and \u{202e}back";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-trials-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A finished run in the folder's database, one trial per entry with what it kept, seeds from 10 up.
fn stored(dir: &Path, trials: &[(ReportedVerdict, Option<Value>)]) -> String {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&dir.join("db")).unwrap());
    let svc = Service::new(store);
    let n = trials.len() as u64;
    let start = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: n,
            wall_secs: 30,
        }),
    };
    let run = svc.start_run(&engine, &start).unwrap();
    let worker = Service::local_worker_id();
    let job = svc.lease(&worker).unwrap().unwrap();
    let reports: Vec<TrialReport> = (0u64..)
        .zip(trials)
        .map(|(i, (verdict, output))| {
            let mut r = TrialReport::without_events(i, 10 + i, *verdict, "", 1);
            if *verdict == Violation {
                r.reason = "exit 1".into();
            }
            r.output = output.as_ref().map(Value::to_string);
            r
        })
        .collect();
    for batch in reports.chunks(200) {
        svc.ingest_trials(&job.job_id, &worker, batch).unwrap();
    }
    let outcome = RunOutcome {
        trials_reported: Some(n),
        ..RunOutcome::passed(n, n, 1)
    };
    svc.complete(&job.job_id, &worker, &outcome).unwrap();
    run.id
}

fn hairspring(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["--db", &dir.join("db").to_string_lossy()])
        .args(args)
        .current_dir(dir)
        .env_remove("HAIRSPRING_DATABASE_URL")
        .output()
        .expect("binary runs");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code().unwrap(), text(&o.stdout), text(&o.stderr))
}

fn lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}")))
        .collect()
}

fn one_of_each(dir: &Path) -> String {
    stored(
        dir,
        &[
            (Pass, None),
            (Violation, Some(json!({"stdout": "a\n", "stderr": ""}))),
            (Pass, None),
            (Violation, None),
        ],
    )
}

#[test]
fn trials_are_listed_in_order_and_narrowed_by_the_filters() {
    let dir = scratch("list");
    let run = one_of_each(&dir);
    let (code, out, err) = hairspring(&dir, &["trials", &run]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let seeds: Vec<&str> = out.lines().filter(|l| l.contains("  trial ")).collect();
    assert_eq!(seeds.len(), 4, "{out}");
    assert!(
        seeds[1].contains("seed 11") && seeds[1].contains("violation"),
        "{out}"
    );
    assert!(
        seeds[1].contains("exit 1") && seeds[1].contains("output kept"),
        "{out}"
    );

    for (args, want) in [
        (vec!["--verdict", "violation"], 2),
        (vec!["--verdict", "pass"], 2),
        (vec!["--seed", "13"], 1),
        (vec!["--seed", "99"], 0),
        (vec!["--degraded", "true"], 0),
        (vec!["--degraded", "false", "--verdict", "pass"], 2),
        (vec!["--perturbing", "true"], 0),
        (vec!["--fails", "0"], 0),
        (vec!["--hits", "0"], 0),
        (vec!["--misses", "0"], 0),
        (vec!["--fp", "0123456789abcdef"], 0),
    ] {
        let mut all = vec!["trials", run.as_str(), "--json"];
        all.extend(&args);
        let (code, out, err) = hairspring(&dir, &all);
        assert_eq!(code, 0, "{args:?}: {err}");
        assert_eq!(lines(&out).len(), want + 1, "{args:?}: {out}");
    }
    let (_, out, _) = hairspring(&dir, &["trials", &run, "--seed", "99"]);
    assert!(out.contains("no stored trial fits"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_limit_is_said_and_json_names_where_the_list_goes_on() {
    let dir = scratch("limit");
    let run = one_of_each(&dir);
    let (code, out, _) = hairspring(&dir, &["trials", &run, "--limit", "3"]);
    assert_eq!(code, 0);
    assert!(out.contains("these are the first 3 (--limit)"), "{out}");
    let (_, out, _) = hairspring(&dir, &["trials", &run, "--limit", "3", "--json"]);
    let all = lines(&out);
    assert_eq!(all.len(), 4);
    assert_eq!(all[1]["seed"], "11");
    assert_eq!(all[1]["guest"]["reason"], "exit 1", "the object of the API");
    assert_eq!(all[3]["_next"], "2");
    let (_, out, _) = hairspring(&dir, &["trials", &run, "--limit", "4", "--json"]);
    assert_eq!(lines(&out)[4]["_next"], Value::Null);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_run_of_more_than_one_page_is_listed_whole() {
    let dir = scratch("pages");
    let trials: Vec<_> = (0..450).map(|_| (Pass, None)).collect();
    let run = stored(&dir, &trials);
    let (_, out, _) = hairspring(&dir, &["trials", &run, "--limit", "1000", "--json"]);
    let seqs: Vec<u64> = lines(&out)
        .iter()
        .filter_map(|l| l["seq"].as_u64())
        .collect();
    assert_eq!(seqs, (0..450).collect::<Vec<u64>>());
    std::fs::remove_dir_all(&dir).ok();
}

fn with_services(dir: &Path) -> String {
    let kept = json!({
        "stdout": "test starts\n",
        "stderr": "",
        "services": [
            {"name": "web", "stdout": format!("{HOSTILE}\nready\n"), "stderr": "warn\n"},
            {"name": "db", "stdout": "up\n[... 90 bytes omitted ...]\ndown\n", "stderr": "", "stdout_omitted_bytes": 90},
        ],
    });
    stored(dir, &[(Pass, None), (Violation, Some(kept))])
}

#[test]
fn one_trials_output_is_printed_by_service_with_nothing_that_moves_a_terminal() {
    let dir = scratch("output");
    let run = with_services(&dir);
    let (code, out, err) = hairspring(&dir, &["output", &run, "--trial", "1"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for said in [
        "test starts",
        "service web  stdout",
        "service web  stderr",
        "service db  stdout",
    ] {
        assert!(out.contains(said), "{said}: {out}");
    }
    assert!(
        !out.contains('\u{1b}') && !out.contains('\u{202e}'),
        "{out:?}"
    );
    assert!(
        out.contains("\\u{1B}[31m") && out.contains("\\u{202E}back"),
        "{out}"
    );
    assert!(out.contains("90 bytes"), "what was cut is said: {out}");

    let (_, by_seed, _) = hairspring(&dir, &["output", &run, "--seed", "11"]);
    assert_eq!(by_seed, out);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn output_can_be_narrowed_to_a_service_and_a_stream() {
    let dir = scratch("service");
    let run = with_services(&dir);
    let of = |more: &[&str]| {
        let mut args = vec!["output", run.as_str(), "--trial", "1"];
        args.extend(more);
        hairspring(&dir, &args)
    };
    let (code, out, _) = of(&["--service", "web"]);
    assert_eq!(code, 0);
    assert!(out.contains("ready") && out.contains("warn"), "{out}");
    assert!(
        !out.contains("test starts") && !out.contains("down"),
        "{out}"
    );
    let (_, out, _) = of(&["--service", "web", "--stream", "stderr"]);
    assert!(out.contains("warn") && !out.contains("ready"), "{out}");
    let (_, out, _) = of(&["--service", "0"]);
    assert!(
        out.contains("test starts") && !out.contains("warn"),
        "{out}"
    );

    let (_, out, _) = of(&["--service", "web", "--json"]);
    let all = lines(&out);
    assert_eq!(all.len(), 3, "{out}");
    assert_eq!(all[0]["stream"], "stdout");
    assert_eq!(all[0]["seq"], 1);
    assert_eq!(all[0]["seed"], "11");
    assert_eq!(all[0]["service"], 1);
    assert_eq!(all[0]["guest"]["service"], "web");
    assert_eq!(all[0]["guest"]["text"], format!("{HOSTILE}\nready\n"));
    assert_eq!(all[2], json!({"_next": null}));

    let (code, out, err) = of(&["--service", "cache\u{1b}[2J"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.contains("web, db") && !err.contains('\u{1b}'),
        "{err:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn output_that_is_not_there_is_an_error_that_says_so() {
    let dir = scratch("none");
    let run = with_services(&dir);
    let error = |args: &[&str]| {
        let (code, out, err) = hairspring(&dir, args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}: {err}");
        err
    };
    assert!(error(&["output", &run, "--trial", "0"]).contains("no output was kept"));
    assert!(error(&["output", &run, "--trial", "7"]).contains("has no stored trial 7"));
    assert!(error(&["output", &run, "--seed", "7"]).contains("no stored trial with seed 7"));
    assert!(error(&["output", "run_0000000000000000", "--trial", "0"]).contains("no stored run"));
    assert!(error(&["trials", "run_0000000000000000"]).contains("no stored run"));
    error(&["output", &run]);
    error(&["output", &run, "--trial", "1", "--seed", "11"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn failures_of_all_runs_are_listed_and_narrowed() {
    let dir = scratch("failures");
    for seed in ["7", "8"] {
        hairspring(&dir, &["test", "lock-lease", "--seed", seed]);
    }
    let (code, out, err) = hairspring(&dir, &["failures"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(out.matches("fail_").count(), 2, "{out}");
    assert!(out.contains("lock-lease") && out.contains("run_"), "{out}");

    let (_, out, _) = hairspring(&dir, &["failures", "--json"]);
    let all = lines(&out);
    assert_eq!(all.len(), 3);
    let run = all[1]["run_id"].as_str().unwrap();
    let count = |args: &[&str]| {
        let mut all = vec!["failures", "--json"];
        all.extend(args);
        let (code, out, err) = hairspring(&dir, &all);
        assert_eq!(code, 0, "{args:?}: {err}");
        lines(&out).len() - 1
    };
    assert_eq!(count(&["--run", run]), 1);
    assert_eq!(count(&["--status", "candidate"]), 2);
    assert_eq!(count(&["--status", "verified"]), 0);
    assert_eq!(count(&["--property", "no.such"]), 0);
    assert_eq!(count(&["--limit", "1"]), 1);
    let (_, out, _) = hairspring(&dir, &["failures", "--limit", "1"]);
    assert!(out.contains("these are the first 1 (--limit)"), "{out}");
    let (_, out, _) = hairspring(&dir, &["failures", "--status", "verified"]);
    assert!(out.contains("no stored failure fits"), "{out}");

    let (code, _, err) = hairspring(&dir, &["failures", "--run", "x\u{1b}[2J"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("`run` is not valid") && !err.contains('\u{1b}'),
        "{err:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}
