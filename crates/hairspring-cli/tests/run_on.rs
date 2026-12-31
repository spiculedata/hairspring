//! `test --sweep --for`: sweeps that go on over new seeds until the time is spent or enough was found.
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-for-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hairspring"));
    c.args(args).current_dir(dir);
    c
}

fn hairspring(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().expect("binary runs")
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

/// The step budget ends each run after two whole trials. How long those take depends on how busy the computer is.
fn pass_for(name: &str, time: &str) -> (Output, Vec<u64>) {
    let args = [
        "test",
        "pubsub-atomic",
        "--sweep",
        "--for",
        time,
        "--seed",
        "5",
    ];
    let o = hairspring(
        &scratch(name),
        &[&args[..], &["--budget-steps", "250000"]].concat(),
    );
    let firsts = text(&o)
        .lines()
        .filter_map(|l| l.split_once(", seeds from ")?.1.parse().ok())
        .collect();
    (o, firsts)
}

#[test]
fn it_goes_on_with_new_seeds_in_further_runs_until_the_time_is_spent() {
    // A longer time when a busy computer fits only one run into a short one.
    let (o, firsts) = ["3s", "20s", "90s"]
        .iter()
        .map(|time| pass_for("time", time))
        .find(|(_, firsts)| firsts.len() > 1)
        .expect("a second run within 90 seconds");
    let s = text(&o);
    assert_eq!(o.status.code(), Some(0), "{s}");
    assert!(
        s.contains("the time is spent") && s.contains("no trial failed"),
        "{s}"
    );
    assert_eq!(firsts[0], 5, "{s}");
    assert!(
        firsts.windows(2).all(|w| w[0] < w[1]),
        "no seed runs twice: {firsts:?}"
    );
}

#[test]
fn it_stops_when_enough_was_found_and_the_finding_is_kept() {
    let d = scratch("enough");
    let started = Instant::now();
    let o = hairspring(
        &d,
        &[
            "test",
            "lock-lease",
            "--sweep",
            "--for",
            "10m",
            "--stop-after",
            "1",
            "--seed",
            "7",
        ],
    );
    let s = text(&o);
    assert_eq!(o.status.code(), Some(1), "{s}");
    assert!(started.elapsed() < Duration::from_secs(300), "{s}");
    assert!(
        s.contains("new after ") && s.contains("seed 7: invariant violated"),
        "{s}"
    );
    assert!(s.contains("enough different ways of failing"), "{s}");
    assert!(
        s.contains("hairspring test lock-lease --sweep --seeds 7..8"),
        "{s}"
    );
    let bundles = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .count();
    assert!(bundles >= 1, "{s}");
}

#[test]
fn a_command_that_is_killed_leaves_what_it_had_judged() {
    let d = scratch("killed");
    let mut child = command(
        &d,
        &[
            "test",
            "lock-lease",
            "--sweep",
            "--for",
            "10m",
            "--seed",
            "7",
        ],
    )
    .stdout(Stdio::null())
    .spawn()
    .unwrap();
    let until = Instant::now() + Duration::from_secs(120);
    let run = loop {
        std::thread::sleep(Duration::from_millis(200));
        let listed = text(&hairspring(&d, &["results"]));
        let run = listed
            .split_whitespace()
            .find(|w| w.starts_with("run_"))
            .map(str::to_string);
        if let Some(run) = run {
            if text(&hairspring(&d, &["bugs", &run])).contains("1 way of failing") {
                break run;
            }
        }
        assert!(Instant::now() < until, "nothing was stored: {listed}");
    };
    child.kill().unwrap();
    child.wait().unwrap();
    let s = text(&hairspring(&d, &["bugs", &run]));
    assert!(
        s.contains("1 way of failing") && s.contains("not finished"),
        "{s}"
    );
}

#[test]
fn it_needs_a_sweep_one_target_and_a_time_with_a_unit() {
    let d = scratch("refused");
    for (args, why) in [
        (vec!["test", "lock-lease", "--for", "3s"], "--sweep"),
        (vec!["test", "--sweep", "--for", "3s"], "one target"),
        (
            vec!["test", "lock-lease", "--sweep", "--for", "3"],
            "90s, 30m, 8h or 2d",
        ),
        (
            vec![
                "test",
                "lock-lease",
                "--sweep",
                "--for",
                "3s",
                "--trials",
                "5",
            ],
            "--trials",
        ),
        (
            vec!["test", "lock-lease", "--sweep", "--stop-after", "1"],
            "--for",
        ),
    ] {
        let o = hairspring(&d, &args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(text(&o).contains(why), "{args:?}: {}", text(&o));
    }
}
