//! Several seeds at once (`HAIRSPRING_DHYVE_SEEDS_AT_ONCE`, off by default), through the backend against the fake VM programs:
//! the results are those of one seed at a time, each VM has a host core of its own, the save is checked before and after, and
//! whatever goes wrong leaves nothing behind or is said.
mod common;
use common::{quick, tiny_bounds, trial_secs, user_spec, Rig, HANG_CAP};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::hostlock::{HostLock, LockError};
use hairspring_dhyve::logs::Bounds;
use hairspring_dhyve::signal::Terminator;
use hairspring_dhyve::vmname::Stamp;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, FindingSink, RunRequest};
use hairspring_engine::config::Budget;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict::{self, Inconclusive, Infra, Pass, Violation};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SEED: u64 = 100;
/// Long enough for the three VMs of a group to be there together on a loaded machine.
const WORK: &str = "user guest_ms=700";
/// How the event of a second run ends.
const AGAIN: &str = ", again alone";

fn rig(name: &str, at_once: u32) -> Rig {
    let mut rig = Rig::new(name);
    rig.host.seeds_at_once = at_once;
    rig.modes(&["user", WORK]);
    memory(&rig, 64 * 1024);
    rig
}

fn sysctl(rig: &Rig, name: &str, value: &str) {
    std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
}

/// What the stand-in host says is free: half of it free, a quarter inactive and a quarter in the file system's own cache.
fn memory(rig: &Rig, mib: u64) {
    let quarter = mib * 256 / 4;
    sysctl(rig, "hw.pagesize", "4096");
    sysctl(rig, "vm.stats.vm.v_free_count", &(quarter * 2).to_string());
    sysctl(rig, "vm.stats.vm.v_inactive_count", &quarter.to_string());
    sysctl(
        rig,
        "kstat.zfs.misc.arcstats.size",
        &(quarter * 4096).to_string(),
    );
}

/// More words for the restore of `seed`, on every core or on one (`"101.core2"`).
fn words(rig: &Rig, seed: &str, text: &str) {
    std::fs::write(rig.fake.join(format!("words.{seed}")), text).unwrap();
}

/// Everything a caller sees of a run, without the times.
#[derive(Debug, PartialEq)]
struct Seen {
    status: RunStatus,
    trials: u64,
    inconclusive: u64,
    error: Option<String>,
    rows: Vec<(u64, u64, ReportedVerdict, String)>,
    /// The bundle and the message of each failure, the first one first.
    failures: Vec<(String, String)>,
    /// What was handed over while the run went on, in that order.
    handed_over: Vec<String>,
    events: Vec<(u64, u64, String)>,
}

struct Run {
    seen: Seen,
    notices: Vec<String>,
    /// The milliseconds of each row.
    times: Vec<u64>,
}

impl Run {
    fn says(&self, text: &str) -> bool {
        self.notices.iter().any(|l| l.contains(text))
    }

    /// What is seen, without the events that say that a seed is run again alone: one at a time has none.
    fn but_for_second_runs(mut self) -> Seen {
        self.seen
            .events
            .retain(|(_, _, message)| !message.ends_with(AGAIN));
        self.seen
    }

    fn verdicts(&self) -> Vec<(u64, ReportedVerdict)> {
        self.seen.rows.iter().map(|r| (r.1, r.2)).collect()
    }
}

struct Ask<'a> {
    rig: &'a Rig,
    trials: u64,
    mode: RunMode,
    bounds: Bounds,
    timings: Timings,
    /// The run is told to stop at this progress event, counted from 1.
    stop_at: Option<usize>,
    wall_secs: u64,
}

impl Ask<'_> {
    fn go(self) -> Run {
        let backend = DhyveBackend::with_settings(self.rig.host.clone(), self.timings, self.bounds);
        let handed: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = {
            let handed = handed.clone();
            FindingSink::new(move |f| {
                handed.lock().unwrap().push(f.bundle.clone());
                Ok(())
            })
        };
        let mut events = Vec::new();
        let request = RunRequest::new("demo", SEED)
            .with_mode(self.mode)
            .with_finding_sink(sink);
        let budget = Budget {
            max_trials: self.trials,
            wall_secs: self.wall_secs,
            ..Budget::default()
        };
        let out: RunOutcome = backend
            .run(
                &user_spec(self.rig, trial_secs(self.rig)),
                &request,
                budget,
                &mut |p| {
                    events.push((p.trials, p.steps, p.message));
                    self.stop_at != Some(events.len())
                },
            )
            .unwrap();
        let failures = out.failure.iter().chain(&out.more_failures);
        let failures = failures
            .map(|f| (f.message.clone(), f.bundle.clone()))
            .collect();
        let handed_over = handed.lock().unwrap().clone();
        let mut times = Vec::new();
        Run {
            seen: Seen {
                status: out.status,
                trials: out.trials,
                inconclusive: out.inconclusive,
                error: out.error,
                rows: out
                    .trial_log
                    .into_iter()
                    .map(|r| {
                        times.push(r.elapsed_ms);
                        (r.seq, r.seed, r.verdict, r.reason)
                    })
                    .collect(),
                failures,
                handed_over,
                events,
            },
            notices: backend.notices(),
            times,
        }
    }
}

fn ask(rig: &Rig, trials: u64) -> Ask<'_> {
    Ask {
        rig,
        trials,
        mode: RunMode::Sweep,
        bounds: tiny_bounds(),
        timings: quick(),
        stop_at: None,
        wall_secs: 600,
    }
}

fn sweep(rig: &Rig, trials: u64) -> Run {
    ask(rig, trials).go()
}

fn search(rig: &Rig, trials: u64) -> Run {
    Ask {
        mode: RunMode::Search,
        ..ask(rig, trials)
    }
    .go()
}

/// The run made one at a time and then `at_once` at a time, in the same rig.
fn both(rig: &mut Rig, at_once: u32, run: impl Fn(&Rig) -> Run) -> (Run, Run) {
    rig.host.seeds_at_once = 1;
    let alone = run(rig);
    assert_eq!(most_at_once(rig), 1);
    rig.reset();
    let _ = std::fs::remove_file(rig.fake.join("beside.log"));
    rig.host.seeds_at_once = at_once;
    (alone, run(rig))
}

/// The most VMs that were there at one moment, as the guests saw it.
fn most_at_once(rig: &Rig) -> usize {
    std::fs::read_to_string(rig.fake.join("beside.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once("vms=")?.1.parse().ok())
        .max()
        .unwrap_or(0)
}

/// The seed and the host core of each restore. Several VMs that start together are logged in any order, so it is sorted.
fn cores(rig: &Rig) -> Vec<(u64, String)> {
    let seeds: std::collections::BTreeMap<String, u64> = rig
        .starts()
        .iter()
        .map(|l| {
            let mut parts = l.split(' ');
            let name = parts.next().unwrap().to_string();
            let seed = parts.next().unwrap().strip_prefix("seed=").unwrap();
            (name, seed.parse().unwrap())
        })
        .collect();
    let mut all: Vec<(u64, String)> = rig
        .start_words()
        .iter()
        .filter(|w| w.iter().any(|a| a == "-r"))
        .map(|w| {
            let at = w.iter().position(|a| a == "-p").unwrap();
            (seeds[w.last().unwrap()], w[at + 1].clone())
        })
        .collect();
    all.sort();
    all
}

fn at(seed: u64, core: &str) -> (u64, String) {
    (seed, format!("0:{core}"))
}

fn processes_mentioning(text: &str) -> usize {
    let out = Command::new("/bin/ps")
        .args(["-axww", "-o", "command"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(text))
        .count()
}

fn memory_files(rig: &Rig) -> Vec<PathBuf> {
    let left = rig.left("bin").into_iter();
    left.filter(|p| p.ends_with("state_mem.bin")).collect()
}

/// No VM, no process, no socket, no checkpoint and no copy of a guest's memory.
fn nothing_left(rig: &Rig) {
    assert!(rig.vm_nodes().is_empty(), "{:?}", rig.vm_nodes());
    assert!(rig.sockets().is_empty(), "{:?}", rig.sockets());
    assert!(rig.left("sock").is_empty(), "{:?}", rig.left("sock"));
    assert!(rig.left("kern").is_empty(), "{:?}", rig.left("kern"));
    assert!(memory_files(rig).is_empty(), "{:?}", memory_files(rig));
    assert_eq!(processes_mentioning(&rig.root.display().to_string()), 0);
}

fn run_folders(rig: &Rig) -> usize {
    let runs = std::fs::read_dir(rig.host.state_dir.join("runs"));
    runs.map_or(0, |d| {
        d.flatten()
            .filter_map(|s| std::fs::read_dir(s.path()).ok())
            .map(|r| r.count())
            .sum()
    })
}

#[test]
fn it_is_off_unless_asked_for() {
    let mut rig = rig("so-off", 1);
    rig.host.seeds_at_once = Rig::new("so-default").host.seeds_at_once;
    let run = sweep(&rig, 3);
    assert_eq!(run.seen.status, RunStatus::Passed, "{:?}", run.seen.error);
    assert_eq!(most_at_once(&rig), 1);
    assert_eq!(cores(&rig), [at(100, "1"), at(101, "1"), at(102, "1")]);
    assert!(!run.says("at once"), "{:?}", run.notices);
}

#[test]
fn a_sweep_gives_the_same_rows_bundles_and_events_as_one_at_a_time() {
    for at_once in [2, 3] {
        let mut rig = rig("so-same", 1);
        words(&rig, "101", "exit=3");
        words(&rig, "102", "signal=11");
        words(&rig, "104", "no_exit");
        words(&rig, "105", "hang");
        words(&rig, "106", "exit=1");
        let (alone, together) = both(&mut rig, at_once, |r| sweep(r, 8));
        assert_eq!(most_at_once(&rig), at_once as usize);
        assert_eq!(
            alone.verdicts(),
            [
                (100, Pass),
                (101, Violation),
                (102, Violation),
                (103, Pass),
                (104, Infra),
                (105, Inconclusive),
                (106, Violation),
                (107, Pass)
            ]
        );
        assert_eq!(together.seen.failures.len(), 3);
        assert_eq!(together.seen.handed_over.len(), 3);
        assert_eq!(alone.seen, together.but_for_second_runs());
        nothing_left(&rig);
    }
}

#[test]
fn a_search_reports_the_lowest_failing_seed_and_nothing_after_it() {
    let mut rig = rig("so-search", 1);
    words(&rig, "104", "exit=1");
    words(&rig, "105", "exit=2");
    let (alone, together) = both(&mut rig, 3, |r| search(r, 9));
    assert_eq!(alone.seen, together.seen);
    assert_eq!(together.seen.status, RunStatus::Failed);
    assert_eq!(together.seen.trials, 5);
    assert_eq!(together.seen.handed_over.len(), 1);
    assert_eq!(
        run_folders(&rig),
        1,
        "only the finding's logs are kept, not those of seed 105"
    );
    nothing_left(&rig);
}

#[test]
fn each_vm_of_a_group_has_a_core_of_its_own_and_core_0_is_never_used() {
    let mut rig = rig("so-cores", 3);
    let run = sweep(&rig, 4);
    assert_eq!(run.seen.status, RunStatus::Passed, "{:?}", run.seen.error);
    assert_eq!(
        cores(&rig),
        [at(100, "1"), at(101, "2"), at(102, "3"), at(103, "1")]
    );
    // The guest's processor and the program are on the same core.
    for start in rig.calls().iter().filter(|c| c.starts_with("cpuset")) {
        assert!(!start.ends_with(" 0"), "{start}");
    }
    assert!(run.says("up to 3 seeds at once"), "{:?}", run.notices);
    rig.reset();
    rig.host.core = 3;
    rig.host.seeds_at_once = 2;
    sweep(&rig, 3);
    assert_eq!(cores(&rig), [at(100, "3"), at(101, "1"), at(102, "3")]);
}

#[test]
fn a_seed_that_runs_out_of_time_beside_others_is_run_again_alone_and_only_that_counts() {
    let rig = rig("so-again", 3);
    words(&rig, "101.core2", "hang");
    let run = sweep(&rig, 4);
    assert_eq!(run.seen.status, RunStatus::Passed, "{:?}", run.seen.error);
    assert_eq!(
        run.verdicts(),
        [(100, Pass), (101, Pass), (102, Pass), (103, Pass)]
    );
    assert_eq!(
        cores(&rig),
        [
            at(100, "1"),
            at(101, "1"),
            at(101, "2"),
            at(102, "3"),
            at(103, "1")
        ]
    );
    assert!(
        run.says("seed 101 ran out of time beside other seeds"),
        "{:?}",
        run.notices
    );
    let mut names: Vec<_> = rig
        .starts()
        .iter()
        .map(|l| l.split(' ').next().unwrap().to_string())
        .collect();
    let all = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all, "no VM name is used twice");
    nothing_left(&rig);
}

#[test]
fn a_seed_that_runs_out_of_time_alone_as_well_is_inconclusive_once() {
    // The first seed of a group and a later one.
    for seed in ["100", "101"] {
        let mut rig = rig("so-hang", 1);
        words(&rig, seed, "hang");
        let (alone, together) = both(&mut rig, 3, |r| sweep(r, 3));
        assert_eq!(together.seen.inconclusive, 1);
        let mut events = together.seen.events.clone();
        events.dedup();
        assert_eq!(events, together.seen.events, "no event is said twice");
        assert_eq!(alone.seen, together.but_for_second_runs());
        nothing_left(&rig);
    }
}

#[test]
fn no_seed_is_run_again_alone_once_the_time_budget_is_used() {
    let rig = rig("so-budget", 3);
    words(&rig, "100", "hang");
    words(&rig, "102", "hang");
    words(&rig, "101", "exit=1");
    let run = Ask {
        wall_secs: 1,
        ..ask(&rig, 9)
    }
    .go();
    assert_eq!(rig.starts().len(), 4, "the prepare and one group");
    // Each of them ran for as long as a trial may, so each has a row that says that it gave no answer.
    assert_eq!(
        run.verdicts(),
        [(100, Inconclusive), (101, Violation), (102, Inconclusive)]
    );
    assert_eq!((run.seen.trials, run.seen.inconclusive), (3, 2));
    for (seed, at) in [(100, 0), (102, 2)] {
        assert!(
            run.says(&format!("seed {seed} has no answer")),
            "{:?}",
            run.notices
        );
        let reason = &run.seen.rows[at].3;
        assert!(reason.contains("the run's time was used up"), "{reason}");
    }
    assert_eq!(run.seen.failures.len(), 1);
    let said: Vec<&str> = run.seen.events[2..].iter().map(|e| &*e.2).collect();
    assert_eq!(said, ["trial 1", "trial 2", "trial 3"]);
    nothing_left(&rig);
}

#[test]
fn a_search_whose_seeds_all_ran_out_of_time_beside_others_is_no_pass() {
    let rig = rig("so-budget2", 3);
    for seed in ["100", "101", "102"] {
        words(&rig, seed, "hang");
    }
    let run = Ask {
        wall_secs: 1,
        mode: RunMode::Search,
        ..ask(&rig, 9)
    }
    .go();
    assert_eq!(rig.starts().len(), 4);
    assert_eq!(run.seen.status, RunStatus::Error);
}

#[test]
fn a_search_in_which_one_seed_ran_out_of_time_and_the_others_passed_is_no_pass() {
    one_seed_out_of_time_is_no_pass(RunMode::Search);
}

#[test]
fn a_sweep_in_which_one_seed_ran_out_of_time_and_the_others_passed_is_no_pass() {
    one_seed_out_of_time_is_no_pass(RunMode::Sweep);
}

fn one_seed_out_of_time_is_no_pass(mode: RunMode) {
    // One seed of the group hangs and is not run again, because the time of the run is used up. That may be the bug that is looked
    // for, so the run is no pass, as it is none with one seed at a time.
    for hung in [100, 101, 102] {
        let mut rig = rig("so-green", 3);
        words(&rig, &hung.to_string(), "hang");
        let run = Ask {
            wall_secs: 1,
            mode,
            ..ask(&rig, 3)
        }
        .go();
        assert_eq!(rig.starts().len(), 4, "the prepare and one group");
        assert_eq!(run.seen.status, RunStatus::Inconclusive, "{mode:?} {hung}");
        assert_eq!((run.seen.trials, run.seen.inconclusive), (3, 1));
        let expected = [100, 101, 102].map(|s| (s, if s == hung { Inconclusive } else { Pass }));
        assert_eq!(run.verdicts(), expected);
        nothing_left(&rig);
        // The same run one at a time, with time for all three.
        rig.reset();
        rig.host.seeds_at_once = 1;
        let alone = Ask {
            mode,
            ..ask(&rig, 3)
        }
        .go();
        assert_eq!(alone.seen.status, run.seen.status);
        assert_eq!(alone.verdicts(), run.verdicts());
    }
}

#[test]
fn what_a_seed_printed_before_it_ran_out_of_time_beside_others_is_still_said() {
    let rig = rig("so-marker", 3);
    rig.events(&["O HAIRSPRING_VIOLATION: planted"]);
    words(&rig, "101", "events_hang");
    let run = Ask {
        wall_secs: 1,
        ..ask(&rig, 3)
    }
    .go();
    assert_eq!(
        run.verdicts(),
        [(100, Violation), (101, Inconclusive), (102, Violation)]
    );
    let reason = &run.seen.rows[1].3;
    assert!(
        reason.contains("beside other seeds")
            && reason.contains("UNPROVEN")
            && reason.contains("planted"),
        "{reason}"
    );
}

#[test]
fn a_last_seed_on_its_own_needs_the_memory_too() {
    let rig = rig("so-lone-mem", 3);
    // One guest of 256 MiB with 128 MiB beside it, and 4 GiB for the host.
    let need = 256 + 128 + 4096;
    memory(&rig, need - 4);
    let run = sweep(&rig, 1);
    let error = run.seen.error.unwrap();
    assert!(error.contains(InfraKind::LowMemory.text()), "{error}");
    assert!(error.contains(&format!("{need} MiB")), "{error}");
    assert_eq!(rig.starts().len(), 1, "the prepare's");
    nothing_left(&rig);
    rig.reset();
    memory(&rig, need);
    assert_eq!(sweep(&rig, 1).seen.status, RunStatus::Passed);
}

#[test]
fn a_lone_last_seed_is_not_started_beside_a_vm_that_would_not_go() {
    let rig = rig("so-lone", 3);
    std::fs::write(rig.fake.join("destroy-fails"), "r03").unwrap();
    let run = sweep(&rig, 4);
    assert_eq!(rig.starts().len(), 4, "the prepare and one group");
    assert_eq!(run.verdicts()[3], (103, Infra));
    let error = run.seen.error.unwrap();
    assert!(error.contains(InfraKind::OtherVms.text()), "{error}");
}

#[test]
fn the_row_of_a_host_error_has_the_time_the_seed_took() {
    let rig = rig("so-time", 3);
    words(&rig, "101", "tamper_ckpt");
    let run = sweep(&rig, 3);
    assert_eq!(run.verdicts(), [(100, Infra), (101, Infra), (102, Infra)]);
    assert!(run.times.iter().all(|ms| *ms >= 700), "{:?}", run.times);
}

#[test]
fn a_save_that_changed_while_a_group_ran_voids_every_result_of_the_group() {
    for mode in [RunMode::Sweep, RunMode::Search] {
        let rig = rig("so-tamper", 3);
        words(&rig, "103", "exit=1");
        words(&rig, "104", "exit=1 tamper_ckpt");
        let run = Ask {
            mode,
            ..ask(&rig, 9)
        }
        .go();
        assert_eq!(run.seen.status, RunStatus::Error);
        let error = run.seen.error.clone().unwrap();
        assert!(
            error.contains(InfraKind::CheckpointChanged.text()),
            "{error}"
        );
        assert!(run.seen.failures.is_empty(), "{:?}", run.seen.failures);
        assert!(
            run.seen.handed_over.is_empty(),
            "no finding was handed over"
        );
        assert_eq!(rig.starts().len(), 7, "nothing starts after it");
        if mode == RunMode::Sweep {
            assert_eq!(
                run.verdicts(),
                [
                    (100, Pass),
                    (101, Pass),
                    (102, Pass),
                    (103, Infra),
                    (104, Infra),
                    (105, Infra)
                ]
            );
        }
        nothing_left(&rig);
    }
}

#[test]
fn a_save_that_changed_voids_the_others_also_when_one_seed_gave_no_result() {
    let rig = rig("so-any", 3);
    let timings = Timings {
        trial_cap: HANG_CAP,
        ..quick()
    };
    let session = rig
        .session_with(timings)
        .with_terminator(Terminator::AlwaysRefused);
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    rig.modes(&["user"]);
    words(&rig, "1", "tamper_ckpt");
    words(&rig, "2", "hang ignore_destroy");
    rig.ctl(&["destroy=fail"]);
    let three = [1, 2, 3].map(|s| Inputs::new(s, 0));
    let kinds: Vec<InfraKind> = session
        .restore_group(&prepared, 0, &three)
        .into_iter()
        .map(|r| r.unwrap_err().kind)
        .collect();
    assert_eq!(
        kinds,
        [
            InfraKind::CheckpointChanged,
            InfraKind::VmDidNotExit,
            InfraKind::CheckpointChanged
        ]
    );
}

#[test]
fn a_program_that_was_replaced_after_the_prepare_starts_no_group() {
    let mut rig = rig("so-pin", 3);
    let prepared = rig.session().prepare(Inputs::new(1, 0)).unwrap();
    rig.host.pins.bhyve = Some("0".repeat(64));
    let two = [1, 2].map(|s| Inputs::new(s, 0));
    let runs = rig.session().restore_group(&prepared, 0, &two);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].as_ref().unwrap_err().kind, InfraKind::PinMismatch);
    assert_eq!(rig.starts().len(), 1, "the prepare's");
}

#[test]
fn a_save_that_changed_before_a_group_starts_no_vm() {
    let rig = rig("so-before", 3);
    let session = rig.session();
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    std::fs::write(prepared.record.dir.join("boot"), b"other").unwrap();
    let runs = session.restore_group(&prepared, 0, &[Inputs::new(1, 0), Inputs::new(2, 0)]);
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].as_ref().unwrap_err().kind,
        InfraKind::CheckpointChanged
    );
    assert_eq!(rig.starts().len(), 1, "the prepare's");
}

#[test]
fn a_host_error_in_one_of_three_is_that_seeds_and_the_others_count() {
    let mut rig = rig("so-host", 1);
    words(&rig, "101", "rip_mismatch");
    words(&rig, "102", "exit=1");
    let (alone, together) = both(&mut rig, 3, |r| sweep(r, 4));
    assert_eq!(alone.seen, together.seen);
    assert_eq!(
        together.verdicts(),
        [(100, Pass), (101, Infra), (102, Violation), (103, Pass)]
    );
    nothing_left(&rig);
}

#[test]
fn an_error_that_stops_the_starts_ends_the_run_where_one_at_a_time_does() {
    for mode in [RunMode::Sweep, RunMode::Search] {
        let mut rig = rig("so-module", 1);
        // Another module is loaded before the second trial of the second group.
        let run = |r: &Rig| Ask { mode, ..ask(r, 9) }.go();
        let asked_before = {
            let probe = run(&rig);
            assert_eq!(probe.seen.trials, 9, "{:?}", probe.seen.error);
            let asked = std::fs::read_to_string(rig.fake.join("kld.count")).unwrap();
            asked.trim().parse::<usize>().unwrap() - 9
        };
        rig.reset();
        rig.ctl(&[&format!("kld_line_after={}", asked_before + 4)]);
        let (alone, together) = both(&mut rig, 3, run);
        assert_eq!(alone.seen, together.seen);
        assert!(together
            .seen
            .error
            .as_ref()
            .unwrap()
            .contains(InfraKind::VmmChanged.text()));
        assert_eq!(run_folders(&rig), 0);
        nothing_left(&rig);
    }
}

#[test]
fn three_host_errors_in_a_row_end_the_sweep_once_the_group_has_been_counted() {
    let rig = rig("so-streak", 3);
    for seed in ["102", "103", "104"] {
        words(&rig, seed, "no_exit");
    }
    words(&rig, "105", "exit=1");
    let run = sweep(&rig, 9);
    assert!(run
        .seen
        .error
        .as_ref()
        .unwrap()
        .contains("3 trials in a row failed in the host"));
    assert_eq!(run.seen.trials, 6, "the seeds that were started");
    assert_eq!(
        run.seen.failures.len(),
        1,
        "a finding that was made is kept"
    );
    assert_eq!(rig.starts().len(), 7);
    nothing_left(&rig);
}

#[test]
fn a_sweep_that_has_two_reasons_to_end_gives_the_first() {
    let rig = rig("so-reasons", 3);
    for seed in ["101", "102", "103"] {
        words(&rig, seed, "no_exit");
    }
    words(&rig, "104", "rip_mismatch");
    let run = sweep(&rig, 6);
    assert_eq!(run.seen.trials, 6);
    let error = run.seen.error.unwrap();
    let last = run.seen.rows[3].3.clone();
    assert_ne!(last, run.seen.rows[4].3);
    assert!(error.contains(&format!("the last: {last}")), "{error}");
}

#[test]
fn a_seed_is_not_run_again_once_the_sweep_has_a_reason_to_end() {
    let rig = rig("so-over", 3);
    for seed in ["101", "102", "103"] {
        words(&rig, seed, "no_exit");
    }
    words(&rig, "104", "hang");
    let run = sweep(&rig, 9);
    let seeds: Vec<u64> = run.seen.rows.iter().map(|r| r.1).collect();
    assert_eq!(seeds, [100, 101, 102, 103, 104, 105]);
    assert_eq!(run.verdicts()[4], (104, Inconclusive));
    assert!(run.seen.rows[4].3.contains("the run ended"));
    let last = &run.seen.events.last().unwrap().2;
    assert_eq!(last, "trial 6", "each seed has its own number");
    assert!(run.says("seed 104 has no answer"), "{:?}", run.notices);
    assert_eq!(rig.starts().len(), 7);
    nothing_left(&rig);
}

#[test]
fn a_seed_is_not_run_again_beside_a_vm_that_would_not_go() {
    let rig = rig("so-beside", 3);
    // The first seed runs out of time and goes when it is destroyed. The second leaves its VM: every destroy of it fails.
    words(&rig, "100", "hang");
    std::fs::write(rig.fake.join("destroy-fails"), "r03").unwrap();
    let run = sweep(&rig, 3);
    let error = run.seen.error.clone().unwrap();
    assert!(error.contains(InfraKind::OtherVms.text()), "{error}");
    assert_eq!(run.verdicts(), [(100, Infra), (101, Pass), (102, Pass)]);
    assert_eq!(rig.starts().len(), 4);
}

#[test]
fn a_stop_asked_for_starts_no_new_group_and_keeps_what_was_judged() {
    let rig = rig("so-cancel", 3);
    words(&rig, "102", "exit=1");
    let run = Ask {
        // Two events of the set-up and one before the first group: this is the one for its second seed.
        stop_at: Some(4),
        ..ask(&rig, 9)
    }
    .go();
    assert_eq!(run.seen.events[3].2, "trial 2", "{:?}", run.seen.events);
    assert_eq!(run.seen.error.as_deref(), Some("cancelled"));
    assert_eq!(run.verdicts(), [(100, Pass), (101, Pass), (102, Violation)]);
    assert_eq!(run.seen.handed_over.len(), 1);
    assert_eq!(rig.starts().len(), 4);
    nothing_left(&rig);
}

#[test]
fn a_stop_asked_for_is_not_kept_waiting_by_a_second_go_alone() {
    let rig = rig("so-cancel2", 3);
    words(&rig, "101", "hang");
    let run = Ask {
        stop_at: Some(4),
        ..ask(&rig, 3)
    }
    .go();
    assert_eq!(run.seen.error.as_deref(), Some("cancelled"));
    assert_eq!(
        run.verdicts(),
        [(100, Pass), (101, Inconclusive), (102, Pass)]
    );
    assert!(run.says("seed 101 has no answer"), "{:?}", run.notices);
    assert_eq!(rig.starts().len(), 4);
    nothing_left(&rig);
}

#[test]
fn too_little_memory_for_all_starts_none_and_names_the_figures() {
    let rig = rig("so-memory", 3);
    // Three guests of 256 MiB with 128 MiB each beside them, and 4 GiB for the host.
    let need = 3 * (256 + 128) + 4096;
    memory(&rig, need - 4);
    let run = sweep(&rig, 3);
    let error = run.seen.error.unwrap();
    assert!(error.contains(InfraKind::LowMemory.text()), "{error}");
    assert!(error.contains(&format!("{need} MiB")), "{error}");
    assert!(error.contains("HAIRSPRING_DHYVE_SEEDS_AT_ONCE"), "{error}");
    assert_eq!(rig.starts().len(), 1, "the prepare's");
    nothing_left(&rig);
    rig.reset();
    memory(&rig, need);
    assert_eq!(sweep(&rig, 3).seen.status, RunStatus::Passed);
}

#[test]
fn a_host_that_does_not_say_how_much_memory_is_free_runs_no_group() {
    let rig = rig("so-unknown", 2);
    sysctl(&rig, "vm.stats.vm.v_free_count", "a lot");
    let error = sweep(&rig, 2).seen.error.unwrap();
    assert!(error.contains("could not be read"), "{error}");
    nothing_left(&rig);
}

#[test]
fn too_little_disk_for_all_starts_none() {
    let rig = rig("so-disk", 3);
    let free = 8 * 1024 * 1024;
    let run_with = |kib: u64| {
        // The figure is given, because the free space of the machine that runs the test changes meanwhile.
        std::fs::write(rig.fake.join("free-kib"), kib.to_string()).unwrap();
        Ask {
            bounds: Bounds {
                min_free_kib: free - 384 * 1024,
                ..tiny_bounds()
            },
            ..ask(&rig, 3)
        }
        .go()
    };
    // Room for one with 384 MiB to spare, and three copies of the guest's memory need 768.
    let error = run_with(free).seen.error.unwrap();
    assert!(error.contains(InfraKind::LowSpace.text()), "{error}");
    assert!(error.contains("3 seeds at once"), "{error}");
    assert_eq!(rig.starts().len(), 1);
    nothing_left(&rig);

    // With 1 GiB more, the same run has room.
    let run = run_with(free + 1024 * 1024);
    assert_eq!((run.seen.error, run.seen.trials), (None, 3));
    nothing_left(&rig);
}

#[test]
fn the_host_lock_is_held_until_the_last_vm_of_a_group_has_gone() {
    let rig = rig("so-lock", 3);
    words(&rig, "102", "guest_ms=700 slow_start=600");
    std::thread::scope(|scope| {
        let running = scope.spawn(|| sweep(&rig, 3));
        let until = Instant::now() + Duration::from_secs(30);
        let (mut most, mut looks) = (0, 0);
        while !running.is_finished() {
            assert!(Instant::now() < until);
            let before = rig.vm_nodes().len();
            if before > 0 {
                let got = HostLock::acquire(
                    &rig.host.state_dir,
                    Duration::ZERO,
                    Duration::from_millis(1),
                );
                // A VM that is there before and after the question was there while it was asked.
                let after = rig.vm_nodes();
                let of_the_group = after.iter().all(|n| !n.ends_with("r01"));
                if !after.is_empty() && after.len() <= before && of_the_group {
                    assert!(matches!(got, Err(LockError::Busy)), "{got:?}");
                    looks += 1;
                }
                most = most.max(before);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // On a slow host the first VM can end before the third is there.
        assert!(most > 1, "{most}");
        assert!(looks > 10, "{looks}");
        assert_eq!(running.join().unwrap().seen.trials, 3);
    });
}

#[test]
fn the_host_lock_is_held_while_the_save_is_checked_after_a_group() {
    let rig = rig("so-lock2", 2);
    let session = rig.session();
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    let kern = prepared.record.dir.join("boot.kern");
    let content = std::fs::read(&kern).unwrap();
    let two = [1, 2].map(|s| Inputs::new(s, 0));
    std::thread::scope(|scope| {
        let running = scope.spawn(|| session.restore_group(&prepared, 0, &two));
        let until = Instant::now() + Duration::from_secs(30);
        let wait = || {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1));
        };
        while rig.vm_nodes().len() < 2 {
            wait();
        }
        // The first check is over. The second one now waits for this test, because a file of the save is a pipe with no writer.
        std::fs::remove_file(&kern).unwrap();
        assert!(Command::new("mkfifo")
            .arg(&kern)
            .status()
            .unwrap()
            .success());
        let nonblock = if cfg!(target_os = "linux") { 0x800 } else { 4 };
        let mut pipe = loop {
            assert!(!running.is_finished(), "there was no second check");
            // It opens only when somebody reads.
            match std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(nonblock)
                .open(&kern)
            {
                Ok(pipe) => break pipe,
                Err(_) => wait(),
            }
        };
        assert!(rig.vm_nodes().is_empty(), "the check is after the last VM");
        let got = HostLock::acquire(
            &rig.host.state_dir,
            Duration::ZERO,
            Duration::from_millis(1),
        );
        // Written before anything is asserted, so that the check goes on.
        pipe.write_all(&content).unwrap();
        drop(pipe);
        assert!(matches!(got, Err(LockError::Busy)), "{got:?}");
        drop(got);
        let runs = running.join().unwrap();
        assert!(runs.iter().all(Result::is_ok), "{runs:?}");
    });
}

#[test]
fn a_vm_that_is_already_there_is_named_before_anything_starts() {
    let rig = rig("so-left", 3);
    let name = "vmvx_00000000T0777Z_XB_r05";
    rig.seed_vm(name);
    let run = sweep(&rig, 3);
    let error = run.seen.error.unwrap();
    assert!(error.contains(InfraKind::OtherVms.text()), "{error}");
    assert!(error.contains(name), "{error}");
    assert!(rig.starts().is_empty(), "{:?}", rig.starts());
    assert_eq!(rig.vm_nodes(), [name], "it is not touched");
}

#[test]
fn copies_of_memory_left_by_a_run_that_was_killed_are_said() {
    let rig = rig("so-files", 2);
    let old = rig.host.state_dir.join("runs/00000000T0777Z/r05");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("state_mem.bin"), b"0123456789").unwrap();
    let run = sweep(&rig, 2);
    assert_eq!(run.seen.status, RunStatus::Passed, "{:?}", run.seen.error);
    assert!(
        run.says(&old.join("state_mem.bin").display().to_string()),
        "{:?}",
        run.notices
    );
    assert!(old.join("state_mem.bin").exists(), "said, not removed");
}

#[test]
fn a_panic_while_a_group_runs_leaves_no_vm_and_frees_the_lock() {
    let rig = rig("so-panic", 3);
    let prepared = rig.session().prepare(Inputs::new(1, 0)).unwrap();
    let session = rig.session().with_panic_in_wait();
    let three = [1, 2, 3].map(|s| Inputs::new(s, 0));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        session.restore_group(&prepared, 0, &three).len()
    }));
    assert!(result.is_err());
    assert_eq!(run_folders(&rig), 0, "no copy of a guest's memory");
    assert!(rig.vm_nodes().is_empty(), "{:?}", rig.vm_nodes());
    assert_eq!(processes_mentioning(&rig.root.display().to_string()), 0);
    assert_eq!(rig.session().restore_group(&prepared, 3, &three).len(), 3);
}

#[test]
fn a_group_that_crosses_the_last_name_of_a_stamp_goes_on_under_new_ones() {
    let rig = rig("so-names", 3);
    let session = rig.session();
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    let three = [1, 2, 3].map(|s| Inputs::new(s, 0));
    let runs = session.restore_group(&prepared, 97, &three);
    let names: Vec<String> = runs
        .into_iter()
        .map(|r| r.unwrap().name.to_string())
        .collect();
    assert!(names[0].ends_with("_r99"), "{names:?}");
    assert!(names[1].ends_with("_r01") && names[2].ends_with("_r01"));
    assert_ne!(names[1], names[2]);
}

#[test]
fn a_session_never_starts_more_than_three_or_none() {
    let rig = rig("so-four", 3);
    let session = rig.session();
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    for n in [0, 4] {
        let runs = session.restore_group(&prepared, 0, &vec![Inputs::new(1, 0); n]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].as_ref().unwrap_err().kind, InfraKind::Settings);
    }
    assert_eq!(rig.starts().len(), 1);
}

#[test]
fn a_session_with_its_own_stamp_runs_one_at_a_time_and_says_so() {
    let mut rig = rig("so-stamp", 3);
    rig.host.session_stamp = Some(Stamp::parse(common::DRIVER_STAMP).unwrap());
    let run = sweep(&rig, 3);
    assert_eq!(run.seen.status, RunStatus::Passed, "{:?}", run.seen.error);
    assert_eq!(most_at_once(&rig), 1);
    assert!(run.says("HAIRSPRING_DHYVE_STAMP"), "{:?}", run.notices);
}

#[test]
fn a_kept_save_serves_a_group_as_it_serves_one_seed() {
    let mut rig = rig("so-kept", 3);
    rig.host.keep_saves = 1;
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    rig.ctl(&[&format!("kld_path={}", rig.root.join("vmm.ko").display())]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        sysctl(&rig, name, value);
    }
    let first = sweep(&rig, 3);
    assert_eq!(
        first.seen.status,
        RunStatus::Passed,
        "{:?}",
        first.seen.error
    );
    let second = sweep(&rig, 3);
    assert_eq!(
        second.seen.status,
        RunStatus::Passed,
        "{:?}",
        second.seen.error
    );
    assert!(
        second.says("kept from an earlier run"),
        "{:?}",
        second.notices
    );
    assert_eq!(rig.starts().len(), 7, "one prepare and six restores");
    // The core of the prepare is the one that is compared, whatever cores the seeds ran on.
    rig.host.seeds_at_once = 1;
    assert!(sweep(&rig, 1).says("kept from an earlier run"));
    rig.host.core = 2;
    assert!(sweep(&rig, 1).says("was not used"));
}

#[test]
fn a_vm_that_will_not_end_is_named_the_others_count_and_no_group_starts_beside_it() {
    let rig = rig("so-stuck", 3);
    let timings = Timings {
        trial_cap: HANG_CAP,
        ..quick()
    };
    let session = rig
        .session_with(timings)
        .with_terminator(Terminator::AlwaysRefused);
    let prepared = session.prepare(Inputs::new(1, 0)).unwrap();
    let three = [1, 2, 3].map(|s| Inputs::new(s, 0));
    rig.modes(&["user"]);
    words(&rig, "2", "hang ignore_destroy");
    rig.ctl(&["destroy=fail"]);
    let runs = session.restore_group(&prepared, 0, &three);
    assert_eq!(runs.len(), 3);
    assert!(runs[0].is_ok() && runs[2].is_ok(), "{runs:?}");
    assert_eq!(runs[1].as_ref().unwrap_err().kind, InfraKind::VmDidNotExit);
    for file in memory_files(&rig) {
        let dir = file.parent().unwrap();
        assert!(!dir.ends_with("r03"), "the copy of its memory is removed");
    }
    let stuck = rig.vm_nodes();
    assert!(!stuck.is_empty());
    for name in &stuck {
        assert!(
            session.warnings().iter().any(|w| w.contains(name.as_str())),
            "{name}: {:?}",
            session.warnings()
        );
    }
    let starts = rig.starts().len();
    let next = session.restore_group(&prepared, 3, &three);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].as_ref().unwrap_err().kind, InfraKind::OtherVms);
    assert_eq!(rig.starts().len(), starts, "nothing was started");
}

#[test]
fn a_seed_whose_vm_did_not_stop_where_it_was_told_to_is_run_once_more_after_its_group() {
    let rig = rig("sao-wrong-stop", 3);
    rig.modes(&["user", WORK, "user guest_ms=700 wrong_stop", WORK, WORK]);
    let run = sweep(&rig, 3);
    assert_eq!(
        run.verdicts(),
        [(100, Pass), (101, Pass), (102, Pass)],
        "{:?}",
        run.seen
    );
    assert!(run.says("seed 101: the machine did not stop at the count it was told to"));
    assert_eq!(rig.start_words().len(), 5);
}
