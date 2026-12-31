//! `hairspring search-output`: the lines, the split by seeds, and an exit status that never takes unread for absent.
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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-search-output-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// How a stored run ended.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// By itself, having run as many trials as it stored and this many more.
    Ran(u64),
    Failed,
    Cancelled,
    /// Not yet.
    Running,
}

/// A finished run in a new database, one trial per entry, seeds from 10 up.
fn stored(dir: &Path, trials: &[(ReportedVerdict, Option<&str>)]) -> String {
    stored_until(dir, trials, End::Ran(0))
}

fn stored_until(dir: &Path, trials: &[(ReportedVerdict, Option<&str>)], end: End) -> String {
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
            max_trials: n + 10,
            wall_secs: 30,
        }),
    };
    let run = svc.start_run(&engine, &start).unwrap();
    let worker = Service::local_worker_id();
    let job = svc.lease(&worker).unwrap().unwrap();
    let reports: Vec<TrialReport> = trials
        .iter()
        .enumerate()
        .map(|(i, (verdict, stdout))| {
            let i = i as u64;
            let mut r = TrialReport::without_events(i, 10 + i, *verdict, "", 1);
            r.output = stdout.map(|t| json!({ "stdout": t, "stderr": "" }).to_string());
            r
        })
        .collect();
    for chunk in reports.chunks(200) {
        svc.ingest_trials(&job.job_id, &worker, chunk).unwrap();
    }
    match end {
        End::Ran(more) => {
            let outcome = RunOutcome {
                trials_reported: Some(n + more),
                ..RunOutcome::passed(n + more, n + more, 1)
            };
            svc.complete(&job.job_id, &worker, &outcome).unwrap();
        }
        End::Failed => {
            let mut job = Some(job);
            while let Some(j) = job {
                svc.fail(&j.job_id, &worker, "the host went away").unwrap();
                job = svc.lease(&worker).unwrap();
            }
        }
        End::Cancelled => {
            svc.cancel_run(&run.id).unwrap();
        }
        End::Running => {}
    }
    run.id
}

fn search(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["--db", &dir.join("db").to_string_lossy(), "search-output"])
        .args(args)
        .current_dir(dir)
        .env_remove("HAIRSPRING_DATABASE_URL")
        .output()
        .expect("binary runs");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code().unwrap(), text(&o.stdout), text(&o.stderr))
}

#[test]
fn it_prints_each_line_with_its_context_and_then_the_split() {
    let dir = scratch("lines");
    let run = stored(
        &dir,
        &[
            (Violation, Some("start\nlost \u{1b}[31mupdate\nend\n")),
            (Pass, Some("fine\n")),
            (Pass, None),
        ],
    );
    let (code, out, err) = search(&dir, &[&run, "LOST", "-i"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let expected = format!(
        "failed  seed 10  trial 0  stdout line 2
         1  start
  >      2  lost \\u{{1B}}[31mupdate
         3  end

run {run}: trials searched 3, of which read whole 2
            has it       does not  cannot tell
  failed         1              0            0
  passed         0              0            0
  other          0              1            1
  trials not read: 1 (no output was kept)
"
    );
    assert_eq!(out, expected);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn nothing_is_only_a_plain_no_when_everything_was_read() {
    let dir = scratch("nothing");
    let run = stored(&dir, &[(Pass, Some("a\n")), (Pass, None)]);
    let (code, out, _) = search(&dir, &[&run, "zzz"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("what was not read may have it"), "{out}");
    for (filters, said) in [
        (vec!["--seed", "10"], "no trial with seed 10 has the text; "),
        (
            vec!["--seed", "10", "--verdict", "pass", "--stream", "stderr"],
            "no trial with seed 10 and verdict pass has the text in stderr; ",
        ),
    ] {
        let (code, out, _) = search(&dir, &[&[run.as_str(), "zzz"], &filters[..]].concat());
        assert_eq!(code, 0, "{out}");
        assert!(out.contains(said), "{out}");
        assert!(out.contains("nothing else was searched"), "{out}");
        assert!(!out.contains("no trial's output"), "{out}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_run_without_stored_trials_is_not_said_to_lack_the_text() {
    let dir = scratch("sim");
    let db = dir.join("db");
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["--db", &db.to_string_lossy()])
        .args([
            "test",
            "lock-lease",
            "--seed",
            "1",
            "--budget-steps",
            "2000",
        ])
        .current_dir(&dir)
        .env_remove("HAIRSPRING_DATABASE_URL")
        .output()
        .unwrap();
    assert!(o.status.code().is_some());
    let store = SqliteStore::open(&db).unwrap();
    let run = store.list_runs(1).unwrap().remove(0);
    let (code, out, err) = search(&dir, &[&run.id, "a"]);
    assert_eq!(code, 3, "{out}{err}");
    assert!(
        out.contains("not read: ") || out.contains("nothing was searched"),
        "{out}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn seeds_are_listed_with_what_is_known_about_each() {
    let dir = scratch("seeds");
    let run = stored(
        &dir,
        &[
            (Violation, Some("x\nx\n")),
            (Pass, Some("a\n")),
            (Pass, None),
        ],
    );
    let (code, out, _) = search(&dir, &[&run, "x", "--seeds"]);
    assert_eq!(code, 0);
    for line in [
        "failed  seed 10  trial 0  has it: 2 lines, first at stdout line 1",
        "other   seed 11  trial 1  does not have it",
        "other   seed 12  trial 2  cannot tell: no output was kept",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn json_is_a_summary_the_rows_and_a_control_line_that_says_when_the_limit_cut_it() {
    let dir = scratch("json");
    let run = stored(&dir, &[(Violation, Some("x\nx\nx\n"))]);
    let read = |args: &[&str]| -> Vec<Value> {
        let (code, out, _) = search(&dir, args);
        assert_eq!(code, 0);
        out.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let lines = read(&[&run, "x", "--json", "--limit", "2"]);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["_kind"], "search");
    assert_eq!(lines[0]["trials"]["failed"]["present"], 1);
    assert_eq!(lines[0]["read_everything"], true);
    assert_eq!(
        (&lines[1]["_kind"], &lines[1]["line"]),
        (&json!("line"), &json!(1))
    );
    assert!(lines[3]["_next"].is_string());
    let all = read(&[&run, "x", "--json"]);
    assert_eq!(all.last().unwrap(), &json!({ "_next": null }));
    let trials = read(&[&run, "x", "--json", "--seeds"]);
    assert_eq!(
        (&trials[1]["_kind"], &trials[1]["text"]),
        (&json!("trial"), &json!("present"))
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_unknown_run_and_text_that_cannot_be_searched_are_errors() {
    let dir = scratch("errors");
    let run = stored(&dir, &[(Pass, Some("a\n"))]);
    let (code, _, err) = search(&dir, &["run_0000000000000000", "a"]);
    assert_eq!(code, 2);
    assert!(err.contains("no stored run"), "{err}");
    let (code, _, err) = search(&dir, &[&run, ""]);
    assert_eq!(code, 2);
    assert!(err.contains("`q` is not valid"), "{err}");
    assert_eq!(search(&dir, &[&run, "a", "--context", "6"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_run_that_may_have_run_more_than_is_stored_is_never_a_plain_no() {
    for (name, end, reason, said) in [
        ("whole", End::Ran(0), None, "no trial's output has the text"),
        (
            "more",
            End::Ran(3),
            Some("not_stored"),
            "trials not read: 3 (ran, but not stored)",
        ),
        (
            "failed",
            End::Failed,
            Some("ended_in_error"),
            "the run ended in an error",
        ),
        (
            "cancelled",
            End::Cancelled,
            Some("cancelled"),
            "the run was cancelled",
        ),
        (
            "running",
            End::Running,
            Some("not_finished"),
            "the run has not finished",
        ),
    ] {
        let dir = scratch(name);
        let run = stored_until(&dir, &[(Pass, Some("a\n")), (Pass, Some("b\n"))], end);
        let (code, out, err) = search(&dir, &[&run, "zzz"]);
        assert_eq!(
            code,
            if reason.is_none() { 0 } else { 3 },
            "{name}: {out}{err}"
        );
        assert!(out.contains(said), "{name}: {out}");
        let (_, out, _) = search(&dir, &[&run, "zzz", "--json"]);
        let summary: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(summary["read_everything"], reason.is_none(), "{name}");
        assert_eq!(summary["unread"], json!(reason), "{name}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn every_page_of_a_long_run_is_read_before_the_answer() {
    let dir = scratch("pages");
    let mut trials = vec![(Pass, None); hairspring_service::MAX_OUTPUT_TRIALS as usize];
    trials.push((Violation, Some("needle\n")));
    let run = stored(&dir, &trials);
    let (code, out, err) = search(&dir, &[&run, "needle", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["read"]["trials"], trials.len());
    assert_eq!(lines[0]["trials"]["failed"]["present"], 1);
    assert_eq!(lines[1]["seq"], trials.len() - 1);
    std::fs::remove_dir_all(&dir).ok();
}
