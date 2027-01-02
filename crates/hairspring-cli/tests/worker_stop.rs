//! Stopping `hairspring worker`: the first Ctrl-C or SIGTERM lets the trial in progress finish and gives the run back to
//! the queue at once, a second one ends the worker, and an idle worker stops at once. With the real binary as server and
//! as worker, a process target under a fake Hermit, and both stores (PostgreSQL with HAIRSPRING_TEST_PG_URL).
#![cfg(unix)]
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "run-token-0123456789abcdef";
/// Well below the two minutes after which a lost worker's run is given to another one.
const PATIENCE: Duration = Duration::from_secs(40);
const FAKE_HERMIT: &str = "#!/bin/sh\n[ \"$1\" = \"--version\" ] && { echo 'fake-hermit 0.0'; exit 0; }\nseed=0\nwhile [ \"$1\" != \"--\" ]; do case \"$1\" in --sched-seed=*) seed=${1#--sched-seed=};; esac; shift; done\nshift\nFAKE_SCHED_SEED=$seed exec \"$@\"\n";
/// What the worker prints once when it is asked to stop.
const SAYS: &str = "a trial in progress finishes first";

/// Kills what is left of a program when the test ends, however it ends.
struct Running {
    child: Child,
    said: Arc<Mutex<String>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Running {
    /// In a process group of its own, as a program started from a terminal is, with all it prints kept.
    fn start(command: &mut Command) -> Running {
        let mut child = command
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary runs");
        let said = Arc::new(Mutex::new(String::new()));
        keep(child.stdout.take().unwrap(), said.clone());
        keep(child.stderr.take().unwrap(), said.clone());
        Running { child, said }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    fn until_it_says(&self, what: &str) -> String {
        until(what, || self.said().contains(what));
        self.said()
    }

    fn ended(&mut self) -> ExitStatus {
        let mut status = None;
        until("the program ended", || {
            status = self.child.try_wait().unwrap();
            status.is_some()
        });
        status.unwrap()
    }
}

fn keep(from: impl Read + Send + 'static, said: Arc<Mutex<String>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            said.lock().unwrap().push_str(&format!("{line}\n"));
        }
    });
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A server without workers of its own, and a target whose trials wait for the file `go`.
struct Rig {
    dir: PathBuf,
    base: String,
    _server: Running,
}

impl Drop for Rig {
    fn drop(&mut self) {
        for guest in self.guests() {
            signal("KILL", &format!("-{guest}"));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(name: &str, postgres: Option<&str>) -> Rig {
        let store = if postgres.is_some() { "pg" } else { "sqlite" };
        let id = format!("{name}-{store}-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("hairspring-stop-{id}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hermit = dir.join("fake-hermit");
        std::fs::write(&hermit, FAKE_HERMIT).unwrap();
        std::fs::set_permissions(&hermit, std::fs::Permissions::from_mode(0o755)).unwrap();
        let guest = format!(
            "echo $$ >> {d}/guests; while [ ! -e {d}/go ]; do sleep 0.05; done; echo ok",
            d = dir.display()
        );
        let fails_first = format!(
            "[ \"$FAKE_SCHED_SEED\" = 1 ] && {{ echo 'HAIRSPRING_VIOLATION: lost'; exit 1; }}; {guest}"
        );
        let target = |name: &str, guest: &str| {
            format!("[target.{name}]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"-c\", {guest:?}]\n[target.{name}.budget]\nmax_trials = 3\n")
        };
        let project = target("svc", &guest) + &target("fails-first", &fails_first);
        std::fs::write(dir.join("hairspring.toml"), project).unwrap();
        let mut serve = command(&dir, &["serve", "--addr", "127.0.0.1:0", "--workers", "0"]);
        serve.env("HAIRSPRING_TOKENS", format!("{TOKEN}:run"));
        if let Some(url) = postgres {
            let now = hairspring_store::now_ms();
            let schema = format!("stop_{id}_{now}").replace('-', "_").to_lowercase();
            serve.env("HAIRSPRING_DATABASE_URL", url);
            serve.env("HAIRSPRING_DATABASE_SCHEMA", schema);
        }
        let server = Running::start(&mut serve);
        let said = server.until_it_says("http://");
        let base = said
            .split_whitespace()
            .find(|w| w.starts_with("http://"))
            .unwrap()
            .to_string();
        Rig {
            dir,
            base,
            _server: server,
        }
    }

    fn worker(&self, name: &str) -> Running {
        let args = ["worker", "--server", &self.base, "--name", name];
        let worker = Running::start(command(&self.dir, &args).env("HAIRSPRING_TOKEN", TOKEN));
        worker.until_it_says("serving");
        worker
    }

    fn ask(&self, path: &str, body: Option<Value>) -> Value {
        let (url, bearer) = (format!("{}{path}", self.base), format!("Bearer {TOKEN}"));
        let mut answer = match body {
            Some(body) => ureq::post(url)
                .header("Authorization", bearer)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            None => ureq::get(url).header("Authorization", bearer).call(),
        }
        .expect("the server answers");
        serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap()
    }

    fn start_run(&self) -> String {
        self.start(json!({"target": "svc", "seed": 1}))
    }

    fn start(&self, body: Value) -> String {
        let made = self.ask("/api/runs", Some(body));
        made["run"]["id"].as_str().expect("a run").to_string()
    }

    fn run_state(&self, run: &str) -> String {
        let got = self.ask(&format!("/api/runs/{run}"), None);
        got["run"]["state"].as_str().expect("a state").to_string()
    }

    /// The process ids of the trials that were started; each leads the group of its trial.
    fn guests(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join("guests")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    fn until_a_trial_runs(&self) -> String {
        until("a trial runs", || !self.guests().is_empty());
        self.guests().remove(0)
    }

    /// Lets every trial finish.
    fn go(&self) {
        std::fs::write(self.dir.join("go"), "").unwrap();
    }

    /// No worker holds the run any more. (Its own state stays `running` between two attempts.)
    fn is_back_in_the_queue(&self) {
        let queue = &self.ask("/api/workers", None)["queue"];
        assert_eq!(*queue, json!({"queued": 1, "running": 0}));
    }

    /// Another worker takes `run` straight away, and it passes with no failure stored.
    fn another_worker_passes(&self, run: &str) {
        let _other = self.worker("other");
        until("the other worker finished the run", || {
            self.run_state(run) == "passed"
        });
        let failures = self.ask("/api/failures", None).to_string();
        assert!(!failures.contains("fail_"), "{failures}");
    }
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hairspring"));
    command
        .args(args)
        .current_dir(dir)
        .env_remove("HAIRSPRING_DATABASE_URL")
        .env("HAIRSPRING_HERMIT", dir.join("fake-hermit"));
    command
}

/// `to` is a process id, or `-` and the id of a process group.
fn signal(name: &str, to: &str) {
    let sent = Command::new("kill")
        .args([&format!("-{name}"), "--", to])
        .stderr(Stdio::null())
        .status();
    assert!(sent.is_ok());
}

fn alive(pid: &str) -> bool {
    let asked = Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status();
    asked.unwrap().success()
}

/// On SQLite, and on PostgreSQL where there is one.
fn on_both_stores(name: &str, test: impl Fn(&Rig)) {
    test(&Rig::new(name, None));
    match std::env::var("HAIRSPRING_TEST_PG_URL") {
        Ok(url) => test(&Rig::new(name, Some(&url))),
        Err(_) => eprintln!("PostgreSQL skipped: set HAIRSPRING_TEST_PG_URL"),
    }
}

/// The signal goes to the worker's whole process group, as a terminal sends Ctrl-C.
fn one_signal_gives_the_run_back(name: &str, rig: &Rig) {
    let run = rig.start_run();
    let mut worker = rig.worker("first");
    let guest = rig.until_a_trial_runs();
    signal(name, &format!("-{}", worker.child.id()));
    worker.until_it_says(SAYS);
    assert!(alive(&guest), "the trial in progress goes on");
    assert!(
        worker.child.try_wait().unwrap().is_none(),
        "so does the worker"
    );
    rig.go();
    assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
    assert_eq!(worker.said().matches(SAYS).count(), 1, "{}", worker.said());
    assert_eq!(rig.guests().len(), 1, "no further trial was started");
    rig.is_back_in_the_queue();
    rig.another_worker_passes(&run);
}

#[test]
fn ctrl_c_lets_the_trial_finish_and_gives_the_run_back() {
    on_both_stores("int", |rig| one_signal_gives_the_run_back("INT", rig));
}

#[test]
fn a_service_stop_lets_the_trial_finish_and_gives_the_run_back() {
    on_both_stores("term", |rig| one_signal_gives_the_run_back("TERM", rig));
}

#[test]
fn a_second_signal_ends_the_worker_at_once_and_its_run_waits_for_the_lease() {
    // The second one need not be the same as the first.
    for (first, second, number) in [("INT", "INT", 2), ("TERM", "TERM", 15), ("INT", "TERM", 15)] {
        on_both_stores(&format!("twice-{first}-{second}"), |rig| {
            let run = rig.start_run();
            let mut worker = rig.worker("first");
            rig.until_a_trial_runs();
            let pid = worker.child.id().to_string();
            signal(first, &pid);
            worker.until_it_says(SAYS);
            signal(second, &pid);
            assert_eq!(worker.ended().signal(), Some(number));
            assert_eq!(rig.run_state(&run), "running");
            let queue = &rig.ask("/api/workers", None)["queue"];
            assert_eq!(
                *queue,
                json!({"queued": 0, "running": 1}),
                "its lease holds"
            );
        });
    }
}

#[test]
fn an_idle_worker_stops_at_once() {
    for name in ["INT", "TERM"] {
        on_both_stores(&format!("idle-{name}"), |rig| {
            let mut worker = rig.worker("idle");
            let asked = Instant::now();
            signal(name, &worker.child.id().to_string());
            assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
            assert!(asked.elapsed() < Duration::from_secs(5));
        });
    }
}

#[test]
fn a_sweep_that_has_failed_already_is_given_back_and_fails_again_elsewhere() {
    on_both_stores("sweep", |rig| {
        let run = rig.start(json!({"target": "fails-first", "seed": 1, "mode": "sweep"}));
        let mut worker = rig.worker("first");
        rig.until_a_trial_runs();
        signal("TERM", &worker.child.id().to_string());
        worker.until_it_says(SAYS);
        rig.go();
        assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
        rig.is_back_in_the_queue();
        let trials = rig
            .ask(&format!("/api/runs/{run}/trials"), None)
            .to_string();
        assert!(trials.contains("violation"), "{trials}");
        let _other = rig.worker("other");
        until("the sweep ended", || rig.run_state(&run) == "failed");
        let failures = rig.ask("/api/failures", None).to_string();
        assert!(failures.contains("fail_"), "{failures}");
    });
}

#[test]
fn a_run_that_is_given_back_the_third_time_ends_as_an_error() {
    on_both_stores("thrice", |rig| {
        let run = rig.start_run();
        for time in 1..=3 {
            let mut worker = rig.worker("one");
            until("its trial runs", || rig.guests().len() == time);
            signal("TERM", &worker.child.id().to_string());
            worker.until_it_says(SAYS);
            rig.go();
            assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
            std::fs::remove_file(rig.dir.join("go")).unwrap();
            let expected = if time < 3 { "running" } else { "error" };
            assert_eq!(rig.run_state(&run), expected, "after time {time}");
        }
    });
}

/// A service manager may signal every process of the service, so the trial dies of the stop too.
#[test]
fn a_trial_killed_by_the_same_stop_is_not_a_failure() {
    on_both_stores("group", |rig| {
        let run = rig.start_run();
        let mut worker = rig.worker("first");
        let guest = rig.until_a_trial_runs();
        // The trial first: its end can be seen before the worker has its own signal.
        signal("TERM", &format!("-{guest}"));
        signal("TERM", &worker.child.id().to_string());
        assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
        rig.is_back_in_the_queue();
        rig.go();
        rig.another_worker_passes(&run);
    });
}

#[test]
fn a_worker_that_waits_for_its_server_stops_too() {
    let dir = std::env::temp_dir().join(format!("hairspring-stop-away-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let args = [
        "worker",
        "--server",
        "http://127.0.0.1:1",
        "--name",
        "early",
    ];
    let mut worker = Running::start(&mut command(&dir, &args));
    worker.until_it_says("registration failed");
    signal("TERM", &worker.child.id().to_string());
    assert_eq!(worker.ended().code(), Some(0), "{}", worker.said());
    let _ = std::fs::remove_dir_all(&dir);
}
