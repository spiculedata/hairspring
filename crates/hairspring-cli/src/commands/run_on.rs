//! `test --sweep --for TIME`: sweeps that follow each other over new seeds until the time is spent, showing each new way of
//! failing as it is found. Experimental.
//!
//! A run holds at most 10,000 trials, so a long time is several runs, one after another, each stored and readable like any
//! other. The grouping goes on over all of them.
use super::bugs::{counted, trials, write_groups, write_outputs};
use super::test::{faults_asked, write_failure_bundles};
use crate::cli::TestArgs;
use crate::ctx::{CmdResult, Ctx};
use hairspring_engine::config::{
    Budget, TargetKind, TargetSpec, LOCAL_WALL_SECS_CAP, MAX_STEPS_CAP, MAX_TRIALS_CAP,
};
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_hermit::interrupt;
use hairspring_service::{Again, BugLimits, BugWatch, Service, StartRun};
use hairspring_store::{random_seed, RunState};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the store is asked for new trials.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How often a line says how far the search is.
const SAY_EVERY: Duration = Duration::from_secs(60);
/// Most new ways of failing that one look prints. The summary counts them all.
const MAX_SHOWN: usize = 20;
/// How much stored output the grouping of a whole search may read, for passing and for failing trials.
const OUTPUT_BYTES: u64 = 256 * 1024 * 1024;
/// How often the running sweep is asked whether it is over.
const TICK: Duration = Duration::from_millis(50);

/// Why the search ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    TimeSpent,
    EnoughFound,
    Interrupted,
    /// Somebody cancelled the run, from the web page for example: that is meant for the search.
    Cancelled,
    SeedsUsedUp,
    /// The last run ended as an error, so going on would only repeat it.
    Broken,
}

struct Search<'a> {
    svc: &'a Service,
    engine: Engine,
    spec: &'a TargetSpec,
    args: &'a TestArgs,
    started: Instant,
    time: Duration,
    watch: BugWatch,
    ways: u64,
    /// When something failed in a new way for the last time.
    last_new: Option<Instant>,
    said: Instant,
    /// Runs that failed although none of their trials did: an attempt found a failure and crashed, and the next one passed.
    failed_unseen: Vec<String>,
}

pub fn run(
    ctx: &Ctx,
    engine: &Engine,
    args: &TestArgs,
    names: &[String],
    time: Duration,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    let [name] = names else {
        return Err("--for runs one target; name it".into());
    };
    let targets = &engine.config().targets;
    let spec = targets
        .get(name)
        .ok_or_else(|| format!("unknown target `{name}`"))?;
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(err, "warning: cannot catch Ctrl-C ({e})")?;
    }
    let svc = ctx.service()?;
    let mut search = Search {
        svc: &svc,
        engine: engine.clone().with_wall_cap_secs(LOCAL_WALL_SECS_CAP),
        spec,
        args,
        started: Instant::now(),
        time,
        watch: BugWatch::new(BugLimits {
            passing_bytes: OUTPUT_BYTES,
            failing_bytes: OUTPUT_BYTES,
            ..BugLimits::default()
        }),
        ways: 0,
        last_new: None,
        said: Instant::now(),
        failed_unseen: Vec::new(),
    };
    let first = args.seed.unwrap_or_else(random_seed);
    writeln!(
        out,
        "hairspring: sweeping {name} from seed {first} for {}",
        length(time)
    )?;
    let end = search.go_on(first, out)?;
    search.finish(end, out)
}

/// A length of time for people: its two largest units.
fn length(d: Duration) -> String {
    let s = d.as_secs();
    let units = [
        (s / 86_400, "d"),
        (s / 3600 % 24, "h"),
        (s / 60 % 60, "m"),
        (s % 60, "s"),
    ];
    let shown: Vec<String> = units
        .iter()
        .skip_while(|(n, _)| *n == 0)
        .take(2)
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n}{unit}"))
        .collect();
    match shown.is_empty() {
        true => "0s".to_string(),
        false => shown.join(" "),
    }
}

impl Search<'_> {
    fn left(&self) -> Duration {
        self.time.saturating_sub(self.started.elapsed())
    }

    /// The step budget of each run. A simulation target's is for the run as a whole, and its usual one is over after a few
    /// trials, so it gets the most a run may have. For any other target it belongs to the target and stays.
    fn steps(&self) -> u64 {
        let usual = match self.spec.kind {
            TargetKind::Sim { .. } => MAX_STEPS_CAP,
            _ => self.spec.budget.max_steps,
        };
        self.args.budget_steps.unwrap_or(usual)
    }

    /// Runs sweeps from seed `first` on until something ends the search.
    fn go_on(&mut self, first: u64, out: &mut dyn Write) -> CmdResult<End> {
        let mut next = first;
        loop {
            let left = self.left();
            // A run is given whole seconds, so none is begun for less than one.
            if left < Duration::from_secs(1) && next != first {
                return Ok(End::TimeSpent);
            }
            let budget = Budget {
                max_steps: self.steps(),
                max_trials: MAX_TRIALS_CAP.min(u64::MAX - next),
                wall_secs: (left.as_millis().div_ceil(1000) as u64).clamp(1, LOCAL_WALL_SECS_CAP),
            };
            if budget.max_trials == 0 {
                return Ok(End::SeedsUsedUp);
            }
            let ran_before = self.watch.trials() - self.watch.cut();
            let (state, stopped) = self.one_run(next, budget, out)?;
            if interrupt::requested() {
                return Ok(End::Interrupted);
            }
            if stopped {
                return Ok(End::EnoughFound);
            }
            if state == RunState::Cancelled {
                return Ok(End::Cancelled);
            }
            let ran = self.watch.trials() - self.watch.cut() - ran_before;
            // A run that ran nothing because its time was spent is the end; any other one would go on failing.
            if state == RunState::Error || ran == 0 {
                return Ok(match self.left() < Duration::from_secs(1) {
                    true => End::TimeSpent,
                    false => End::Broken,
                });
            }
            // Trials run side by side, so a seed that was cut short can lie below one that ran. It is left out: no seed runs twice.
            next = match self.watch.last_seed().map(|s| s.checked_add(1)) {
                Some(Some(seed)) => seed,
                Some(None) => return Ok(End::SeedsUsedUp),
                None => next + ran,
            };
        }
    }

    /// One sweep, watched while it goes on. Gives its state and whether enough was found.
    fn one_run(
        &mut self,
        seed: u64,
        budget: Budget,
        out: &mut dyn Write,
    ) -> CmdResult<(RunState, bool)> {
        let failed_before = self.watch.failing().trials;
        let start = StartRun {
            target: self.spec.name.clone(),
            seed: Some(seed),
            budget: Some(budget),
        };
        let run = self
            .svc
            .start_run_in(&self.engine, &start, RunMode::Sweep, false)?
            .id;
        writeln!(out, "  run {run}, seeds from {seed}")?;
        let (svc, engine) = (self.svc, self.engine.clone());
        let stop = AtomicBool::new(false);
        let (detail, watched) = std::thread::scope(|scope| {
            let sweep = scope.spawn(|| svc.finish_run_until(&engine, &run, &stop));
            let watched = self.watch_run(&run, &|| sweep.is_finished(), &stop, out);
            // Whatever ended the watching, the sweep must not go on without it.
            if watched.is_err() {
                stop.store(true, Ordering::SeqCst);
            }
            (sweep.join(), watched)
        });
        watched?;
        let detail = detail.map_err(|_| "the sweep crashed")??;
        self.look(&run, out)?;
        // One look reads for a limited time. The run has ended, so this comes to an end.
        while !self.watch.at_end() {
            self.look(&run, out)?;
        }
        if let Some(outcome) = self.svc.outcome(&run)? {
            write_failure_bundles(&self.args.bundle_dir, &self.spec.name, &outcome)?;
            if let (RunState::Error, Some(e)) = (detail.run.state, &outcome.error) {
                writeln!(out, "  run {run} ended with an error: {e}")?;
            }
        }
        if detail.run.state == RunState::Failed && self.watch.failing().trials == failed_before {
            self.failed_unseen.push(run);
        }
        Ok((detail.run.state, self.enough()))
    }

    fn watch_run(
        &mut self,
        run: &str,
        over: &dyn Fn() -> bool,
        stop: &AtomicBool,
        out: &mut dyn Write,
    ) -> CmdResult<()> {
        let mut looked = Instant::now();
        while !over() {
            std::thread::sleep(TICK);
            if interrupt::requested() || self.enough() {
                stop.store(true, Ordering::SeqCst);
            }
            if looked.elapsed() >= LOOK_EVERY {
                self.look(run, out)?;
                looked = Instant::now();
            }
            if self.said.elapsed() >= SAY_EVERY {
                writeln!(out, "  {}", self.standing())?;
                out.flush()?;
                self.said = Instant::now();
            }
        }
        Ok(())
    }

    fn enough(&self) -> bool {
        self.args.stop_after.is_some_and(|n| self.ways >= n)
    }

    /// Reads what was judged since the last look and says what failed in a new way.
    fn look(&mut self, run: &str, out: &mut dyn Write) -> CmdResult<()> {
        self.watch.follow(self.svc, run)?;
        let new = self.watch.new_ways();
        if new.is_empty() {
            return Ok(());
        }
        self.ways = self.watch.ways();
        self.last_new = Some(Instant::now());
        let after = length(self.started.elapsed());
        for (seed, failed) in new.iter().take(MAX_SHOWN) {
            writeln!(out, "  new after {after}: seed {seed}: {failed}")?;
        }
        if new.len() > MAX_SHOWN {
            writeln!(out, "  and {} more new ones", new.len() - MAX_SHOWN)?;
        }
        out.flush()?;
        Ok(())
    }

    fn standing(&self) -> String {
        let quiet = match self.last_new {
            Some(at) => format!("the last new one {} ago", length(at.elapsed())),
            None => "nothing failed yet".to_string(),
        };
        format!(
            "{} of {}: {}, {}, {quiet}",
            length(self.started.elapsed()),
            length(self.time),
            trials(self.watch.trials() - self.watch.cut()),
            counted(self.ways, "way of failing", "ways of failing"),
        )
    }

    fn finish(self, end: End, out: &mut dyn Write) -> CmdResult<i32> {
        let why = match end {
            End::TimeSpent => "the time is spent",
            End::EnoughFound => "enough different ways of failing were found",
            End::Interrupted => "interrupted; what was judged is kept",
            End::Cancelled => "its run was cancelled; what was judged is kept",
            End::SeedsUsedUp => "there are no more seeds",
            End::Broken => "the last run gave no result, so it was not gone on with",
        };
        let ran = self.watch.trials() - self.watch.cut();
        writeln!(
            out,
            "hairspring: {why}: {} in {}",
            trials(ran),
            length(self.started.elapsed())
        )?;
        let again = Again::With(faults_asked(self.args).1);
        let (ways, groups) = self.watch.groups(&self.spec.name, &again);
        if groups.is_empty() {
            writeln!(out, "  no trial failed")?;
        } else {
            writeln!(
                out,
                "  {} in {}",
                counted(ways, "way of failing", "ways of failing"),
                counted(
                    self.watch.failing().trials,
                    "failing trial",
                    "failing trials"
                )
            )?;
            write_outputs(
                self.watch.passing(),
                self.watch.failing(),
                self.watch.can_compare(),
                out,
            )?;
        }
        for run in &self.failed_unseen {
            writeln!(
                out,
                "  run {run} failed, and none of its trials did: see hairspring show {run}"
            )?;
        }
        let undecided = self.watch.no_answer() - self.watch.cut();
        if undecided > 0 {
            writeln!(
                out,
                "  not shown here: {} that gave no answer",
                trials(undecided)
            )?;
        }
        write_groups(ways, &groups, out)?;
        if !groups.is_empty() {
            writeln!(out, "Bundles are in {}.", self.args.bundle_dir.display())?;
        }
        let rated = self.watch.passing().trials + self.watch.failing().trials;
        Ok(match end {
            End::Interrupted | End::Cancelled => crate::EXIT_INTERRUPTED,
            _ if !groups.is_empty() || !self.failed_unseen.is_empty() => crate::EXIT_VIOLATION,
            End::Broken => crate::EXIT_ERROR,
            _ if rated == 0 => crate::EXIT_ERROR,
            _ if undecided > 0 => crate::EXIT_INCONCLUSIVE,
            _ => crate::EXIT_OK,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_shows_its_two_largest_units() {
        let shown = [0, 59, 60, 3725, 28_800, 90_061].map(|s| length(Duration::from_secs(s)));
        assert_eq!(shown, ["0s", "59s", "1m", "1h 2m", "8h", "1d 1h"]);
    }
}

#[cfg(test)]
mod earlier_attempt {
    use super::*;
    use hairspring_core::bundle::Bundle;
    use hairspring_engine::backend::{Backend, Progress, RunRequest};
    use hairspring_engine::config::Config;
    use hairspring_engine::report::{FailureReport, ReplayOutcome, RunOutcome};
    use hairspring_engine::sweep::{assemble, SweepEnd};
    use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
    use hairspring_engine::EngineError;
    use std::sync::Arc;

    /// Its first attempt finds a failure and crashes; every later one passes.
    struct Once(AtomicBool);

    impl Backend for Once {
        fn id(&self) -> &'static str {
            "wasm"
        }
        fn supports(&self, kind: &TargetKind) -> bool {
            matches!(kind, TargetKind::Wasm { .. })
        }
        fn run(
            &self,
            _: &TargetSpec,
            req: &RunRequest,
            _: Budget,
            _: &mut dyn FnMut(Progress) -> bool,
        ) -> Result<RunOutcome, EngineError> {
            if !self.0.swap(true, Ordering::SeqCst) {
                req.judged_finding(&FailureReport {
                    target: "t".into(),
                    backend: "wasm".into(),
                    message: "bad".into(),
                    original_len: 0,
                    shrunk_len: 0,
                    steps: Vec::new(),
                    bundle: Bundle::new(req.seed, "test", Vec::new())
                        .with_target("t")
                        .with_backend("wasm")
                        .encode(),
                });
                panic!("a crash asked for by a test");
            }
            let rows = (0..3)
                .map(|n| TrialReport::without_events(n, req.seed + n, ReportedVerdict::Pass, "", 1))
                .collect();
            std::thread::sleep(Duration::from_millis(1200));
            Ok(assemble(SweepEnd {
                steps_executed: 3,
                rows,
                failure: None,
                elapsed_ms: 1,
            }))
        }
        fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
            Err(EngineError::Replay("unsupported".into()))
        }
    }

    #[derive(clap::Parser)]
    struct Line {
        #[command(flatten)]
        test: TestArgs,
    }

    #[test]
    fn a_run_that_failed_in_an_earlier_attempt_counts() {
        let dir = std::env::temp_dir().join(format!("hs-for-earlier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let registry = Arc::new(hairspring_engine::demos::default_registry());
        let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
            .unwrap()
            .with_registry_defaults(&registry);
        let engine =
            Engine::new(registry, config).with_backend(Arc::new(Once(AtomicBool::new(false))));
        let ctx = Ctx {
            engine: engine.clone(),
            db: dir.join("db"),
        };
        let bundles = dir.join("bundles").display().to_string();
        let line = <Line as clap::Parser>::parse_from([
            "x",
            "t",
            "--sweep",
            "--for",
            "1s",
            "--seed",
            "5",
            "--bundle-dir",
            &bundles,
        ]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &ctx,
            &engine,
            &line.test,
            &["t".to_string()],
            Duration::from_secs(1),
            &mut out,
            &mut err,
        )
        .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            code,
            crate::EXIT_VIOLATION,
            "{}",
            String::from_utf8_lossy(&out)
        );
    }
}
