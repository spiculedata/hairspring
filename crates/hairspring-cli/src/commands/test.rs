use super::confirm::{confirm_stored_run, write_interrupted, write_stored};
use super::sweep_note;
use crate::cli::{Format, TestArgs};
use crate::ctx::{CmdResult, Ctx};
use crate::host::{self, HostFacts};
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::FindingSink;
use hairspring_engine::config::{Budget, TargetKind, LOCAL_WALL_SECS_CAP, MAX_WALL_SECS_CAP};
use hairspring_engine::confirm::ConfirmRequest;
use hairspring_engine::fault_config::FaultChoice;
use hairspring_engine::format::to_text;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_hermit::interrupt;
use hairspring_service::{ReportFormat, Service, StartRun};
use hairspring_store::RunState;
use hairspring_store::{random_seed, sha256_hex};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The backend whose prepare takes minutes, so that a problem with the bundle directory is found before it starts.
const SLOW_PREPARE_BACKEND: &str = "dhyve";

fn safe_file_stem(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) fn write_bundle(dir: &Path, target: &str, text: &str) -> CmdResult<std::path::PathBuf> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join(format!(
        "{}-{}.hairspring",
        safe_file_stem(target),
        &sha256_hex(text.as_bytes())[..8]
    ));
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

/// Writes a bundle file for each failure of the outcome (a sweep has one for each property's first failing seed), the
/// lowest seed first, and returns their paths.
pub(super) fn write_failure_bundles(
    dir: &Path,
    target: &str,
    outcome: &RunOutcome,
) -> CmdResult<Vec<std::path::PathBuf>> {
    outcome
        .failure
        .iter()
        .chain(&outcome.more_failures)
        .map(|f| write_bundle(dir, target, &f.bundle))
        .collect()
}

/// The bundles written as findings were judged: path and text, in the order they came.
pub(super) type Kept = Arc<Mutex<Vec<(PathBuf, String)>>>;

/// A sink that writes each finding's bundle to `dir` the moment a backend judges it, and notes it in `kept`. A finding that
/// cannot be written is said at once on stderr and returned as the reason, which ends the run.
pub(super) fn bundle_sink(dir: &Path, kept: &Kept) -> FindingSink {
    let (dir, kept) = (dir.to_path_buf(), Arc::clone(kept));
    FindingSink::new(move |f| {
        let written = write_bundle(&dir, &f.target, &f.bundle).map_err(|e| {
            let text = e.to_string();
            eprintln!("hairspring: error: {text}");
            text
        })?;
        kept.lock()
            .map_err(|_| "the list of written bundles is unusable".to_string())?
            .push((written, f.bundle.clone()));
        Ok(())
    })
}

/// Says where the bundles written during the run are, for those the outcome did not already name (all of them when the run
/// ended early and its outcome holds none).
pub(super) fn note_kept_bundles(
    replayable: bool,
    kept: &Kept,
    named: &[PathBuf],
    faults: &str,
    out: &mut dyn Write,
) -> CmdResult<()> {
    let kept = kept
        .lock()
        .map_err(|_| "the list of written bundles is unusable")?;
    let mut said: Vec<&PathBuf> = Vec::new();
    for (path, bundle) in kept.iter().filter(|(p, _)| !named.contains(p)) {
        // A run that is tried again after a crash writes the same bundles again.
        if said.contains(&path) {
            continue;
        }
        said.push(path);
        let target = Bundle::decode(bundle).map(|b| b.target).unwrap_or_default();
        writeln!(
            out,
            "  {}",
            follow_up(replayable, &target, path, bundle, faults)
        )?;
    }
    Ok(())
}

/// What follows "bundle written": how to see the failure again. A backend that cannot replay a bundle says how to run the
/// failing seed again instead of naming a command that would refuse.
/// A finding of a branch has no such seed: it means something only from the point. Its bundle can be replayed when it holds the way there,
/// which one of an older version does not.
fn follow_up(replayable: bool, target: &str, path: &Path, bundle: &str, faults: &str) -> String {
    let decoded = hairspring_core::bundle::Bundle::decode(bundle);
    let has = |name: &str| matches!(&decoded, Ok(b) if b.params.contains_key(name));
    if has("branch_of") && !(replayable && has("branch_way")) {
        return format!("bundle written: {}", path.display());
    }
    if replayable {
        return format!(
            "bundle written: {}  (replay with `hairspring replay {}`)",
            path.display(),
            path.display()
        );
    }
    match decoded {
        Ok(b) if faults.ends_with(WITHOUT_FAULTS) => format!(
            "bundle written: {}  (run again with: hairspring test {target} --seed {}{faults})",
            path.display(),
            b.seed
        ),
        Ok(b) => match b.seed.checked_add(1) {
            Some(end) => format!(
                "bundle written: {}  (run again with: hairspring test {target} --sweep --seeds {}..{end}{faults})",
                path.display(),
                b.seed
            ),
            None => format!("bundle written: {}", path.display()),
        },
        Err(_) => format!("bundle written: {}", path.display()),
    }
}

/// Confirms each failure row the sweep stored, with the defaults of `hairspring confirm`, and prints the results.
/// `Ok(None)` means Ctrl-C ended it; `Ok(Some(false))`, that the sweep stored no failure.
fn confirm_sweep_failures(
    ctx: &Ctx,
    svc: &Service,
    run_id: &str,
    out: &mut dyn Write,
) -> CmdResult<Option<bool>> {
    let detail = svc
        .get_run(run_id)?
        .ok_or_else(|| format!("no stored run `{run_id}`"))?;
    if detail.failures.is_empty() {
        return Ok(Some(false));
    }
    let checked = confirm_stored_run(ctx, svc, &detail, &ConfirmRequest::default()).map_err(|e| {
        format!("the sweep finished and is stored as {run_id}, but confirming its failures failed: {e}")
    })?;
    let Some(checked) = checked else {
        return Ok(None);
    };
    for checks in &checked {
        write_stored(out, checks)?;
    }
    Ok(Some(true))
}

/// `--confirm` is refused before any run starts on a process target whose backend cannot confirm, and on one whose confirmation takes
/// minutes for each finding (it states limits of its own): there each finding is confirmed by a command of its own.
fn refuse_confirm_without_backend_support(
    ctx: &Ctx,
    args: &TestArgs,
    names: &[String],
) -> CmdResult<()> {
    if !args.confirm {
        return Ok(());
    }
    for name in names {
        let Some(spec) = ctx.engine.config().targets.get(name) else {
            continue;
        };
        if !matches!(
            spec.kind,
            TargetKind::Process { .. } | TargetKind::Compose { .. }
        ) {
            continue;
        }
        if let Some(info) = ctx.engine.backend_info(spec) {
            if info.capabilities.confirm && info.limits.max_confirm_seconds.is_some() {
                return Err(format!(
                    "--confirm is not available for target `{name}` on the {} backend: a confirmation takes minutes there for each failing seed; run the sweep, then `hairspring confirm` with the run id or with one bundle",
                    info.id
                )
                .into());
            }
            if !info.capabilities.confirm {
                return Err(format!(
                    "--confirm is not available for target `{name}` on the {} backend; run the failing seed again with `--sweep --seeds N..N+1` (that starts from a fresh prepare, unless the backend was told to keep its saves)",
                    info.id
                )
                .into());
            }
        }
    }
    Ok(())
}

/// A target on a backend whose prepare takes minutes is not started when its findings could not be written.
fn refuse_unwritable_bundle_dir(ctx: &Ctx, args: &TestArgs, names: &[String]) -> CmdResult<()> {
    let slow = names.iter().any(|name| {
        ctx.engine
            .config()
            .targets
            .get(name)
            .and_then(|spec| ctx.engine.backend_info(spec))
            .is_some_and(|info| info.id == SLOW_PREPARE_BACKEND)
    });
    if !slow {
        return Ok(());
    }
    check_bundle_dir(&args.bundle_dir)
}

/// Creates the bundle directory and a file in it, and removes the file.
pub(super) fn check_bundle_dir(dir: &Path) -> CmdResult<()> {
    let check = dir.join(format!(".write-check-{}", std::process::id()));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&check, b""))
        .and_then(|()| std::fs::remove_file(&check))
        .map_err(|e| {
            format!(
                "cannot write to the bundle directory {} ({e}); nothing was started, because a finding could not be kept",
                dir.display()
            )
        })?;
    Ok(())
}

const WITHOUT_FAULTS: &str = " --without-faults";

/// What a run without the target's faults says about the seed, beside its result.
fn without_faults_line(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Failed => "without the target's faults this seed fails too. If the failure is the same one, it needs no fault",
        RunStatus::Passed => "without the target's faults this seed passed. That holds for this seed only",
        _ => "this run left the target's faults out, and it has no answer",
    }
}

/// What the options about faults ask for, and the options as they have to be written to get the same faults again.
pub(super) fn faults_asked(args: &TestArgs) -> (FaultChoice, String) {
    let kinds: Vec<&str> = args.fault_kinds.iter().map(|k| k.as_str()).collect();
    let level = args.faults.map(|l| format!(" --faults {}", l.as_str()));
    let kinds = (!kinds.is_empty()).then(|| format!(" --fault-kinds {}", kinds.join(",")));
    let choice = FaultChoice {
        level: args.faults,
        kinds: kinds
            .is_some()
            .then(|| args.fault_kinds.iter().copied().collect()),
    };
    let without = args.without_faults.then(|| WITHOUT_FAULTS.to_string());
    let options = [level, kinds, without].into_iter().flatten().collect();
    (choice, options)
}

pub fn run(ctx: &Ctx, args: &TestArgs, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    let names: Vec<String> = if args.targets.is_empty() {
        ctx.engine.target_names()
    } else {
        args.targets.clone()
    };
    if host::involves_process_target(ctx.engine.config(), &names) {
        host::write_warnings(err, &HostFacts::probe())?;
    }
    if args.confirm && args.format != Format::Text {
        return Err(
            "--confirm prints each confirmation as text and cannot be mixed into other output; use it with --format text"
                .into(),
        );
    }
    refuse_confirm_without_backend_support(ctx, args, &names)?;
    refuse_unwritable_bundle_dir(ctx, args, &names)?;
    let (choice, fault_options) = faults_asked(args);
    let mut chosen = ctx.engine.clone();
    if !choice.is_empty() {
        for name in &names {
            chosen = chosen.with_faults(name, &choice)?;
        }
    }
    if let Some(time) = args.run_for {
        // As below: a run can last as long as the search, so a finding's bundle is written when it is judged.
        let sink = bundle_sink(&args.bundle_dir, &Kept::default());
        let engine = chosen.clone().with_finding_sink(sink);
        return super::run_on::run(ctx, &engine, args, &names, time, out, err);
    }
    let svc = ctx.service()?;
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(
            err,
            "warning: cannot catch Ctrl-C ({e}); it will end hairspring without stopping Hermit"
        )?;
    }
    let (seed, requested_trials) = match args.seeds {
        Some(range) => (range.start, Some(range.trials())),
        None => (args.seed.unwrap_or_else(random_seed), args.trials),
    };
    let mode = if args.sweep {
        RunMode::Sweep
    } else {
        RunMode::Search
    };
    let text_mode = args.format == Format::Text;
    // Each finding's bundle is written as it is judged, so a Ctrl-C or a crash later in a sweep keeps it.
    let kept: Kept = Kept::default();
    let engine = chosen.with_finding_sink(bundle_sink(&args.bundle_dir, &kept));
    let mut results: Vec<(String, RunOutcome)> = Vec::new();
    let mut code = crate::EXIT_OK;

    for name in &names {
        if interrupt::requested() {
            writeln!(
                err,
                "hairspring: interrupted; the remaining targets were not run"
            )?;
            return Ok(crate::EXIT_INTERRUPTED);
        }
        let spec = ctx
            .engine
            .config()
            .targets
            .get(name)
            .ok_or_else(|| format!("unknown target `{name}`"))?;
        let budget = Budget {
            max_steps: args.budget_steps.unwrap_or(spec.budget.max_steps),
            max_trials: requested_trials.unwrap_or(spec.budget.max_trials),
            wall_secs: args.budget_secs.unwrap_or(spec.budget.wall_secs),
        };
        // Trial n runs at seed + n. Past the largest seed that would wrap round to 0, which a range written as
        // FIRST..END cannot say, so such a sweep is refused rather than printed as a range it did not run.
        if mode.is_sweep()
            && seed
                .checked_add(budget.max_trials.saturating_sub(1))
                .is_none()
        {
            return Err(format!(
                "a sweep of {} trials from seed {seed} would pass the largest seed ({}); start lower",
                budget.max_trials,
                u64::MAX
            )
            .into());
        }
        if text_mode {
            match mode {
                RunMode::Search => writeln!(out, "hairspring: exploring {name} (seed {seed})")?,
                RunMode::Sweep => writeln!(
                    out,
                    "hairspring: sweeping {name} (seeds {seed}..{})",
                    u128::from(seed) + u128::from(budget.max_trials)
                )?,
            }
        }
        if let Ok(mut earlier) = kept.lock() {
            earlier.clear();
        }
        // A run on this machine, asked for by whoever is at it, may be given more than the 600 s a server allows.
        let engine = engine.clone().with_wall_cap_secs(
            budget
                .wall_secs
                .clamp(MAX_WALL_SECS_CAP, LOCAL_WALL_SECS_CAP),
        );
        let named = args.seeds.is_some() || args.trials.is_some();
        let detail = if args.without_faults {
            svc.run_sync_without_faults(&engine, name, seed, Some(budget), interrupt::flag())
        } else {
            svc.run_sync_range_until(
                &engine,
                &StartRun {
                    target: name.clone(),
                    seed: Some(seed),
                    budget: Some(budget),
                },
                mode,
                named,
                interrupt::flag(),
            )
        }?;
        let replayable = ctx
            .engine
            .backend_info(spec)
            .is_none_or(|info| info.capabilities.replay);
        if interrupt::requested() && detail.run.state == RunState::Cancelled {
            note_kept_bundles(replayable, &kept, &[], &fault_options, err)?;
            writeln!(
                err,
                "hairspring: interrupted; run {} is cancelled, the trials already judged are kept and its Hermit processes were stopped",
                detail.run.id
            )?;
            return Ok(crate::EXIT_INTERRUPTED);
        }
        let outcome = svc.outcome(&detail.run.id)?.ok_or("run vanished")?;
        // A range the user named (--seeds, or --trials) that did not finish is not a pass of that range: the stored run
        // knows it was named, so `show` reads the same.
        // A bundle that cannot be written does not hide the finding: the result is still shown, with the run it is stored
        // under and the reason. The exit status is the error one, which is the stronger of the two (a violation was found,
        // and the command could not keep what it is for).
        let (bundles, bundle_error) = match write_failure_bundles(&args.bundle_dir, name, &outcome)
        {
            Ok(paths) => (paths, None),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        if text_mode {
            write!(out, "{}", to_text(name, &outcome))?;
            if args.without_faults {
                writeln!(out, "  {}", without_faults_line(outcome.status))?;
            }
        }
        if let Some(e) = &bundle_error {
            writeln!(
                err,
                "error: {name}: the bundle of the failure could not be written: {e}; the result is stored as {} (see it with `hairspring show {}`)",
                detail.run.id, detail.run.id
            )?;
            code = worse_of(code, crate::EXIT_ERROR);
        }
        let failures = outcome.failure.iter().chain(&outcome.more_failures);
        for (path, failure) in bundles.iter().zip(failures) {
            let note = follow_up(replayable, name, path, &failure.bundle, &fault_options);
            if text_mode {
                writeln!(out, "  {note}")?;
            } else {
                writeln!(err, "{name}: {note}")?;
            }
        }
        // Bundles written as findings were judged that the outcome does not hold (the run ended in a crash, say).
        if text_mode {
            note_kept_bundles(replayable, &kept, &bundles, &fault_options, out)?;
        } else {
            note_kept_bundles(replayable, &kept, &bundles, &fault_options, err)?;
        }
        // Said whatever the format: a sweep that did not run every seed it was asked for is not a result for them all.
        if let Some(line) = outcome.coverage.and_then(|c| c.line()) {
            if text_mode {
                writeln!(out, "  {line}")?;
            } else {
                writeln!(err, "{name}: {line}")?;
            }
        }
        if mode.is_sweep() && text_mode && outcome.rows_held.is_none() {
            let completion = svc.completion_for(&detail.run)?;
            if let Some(note) = sweep_note::note(&completion, outcome.trials, budget.max_trials) {
                writeln!(out, "  {note}")?;
            }
        }
        if args.confirm && mode.is_sweep() {
            if !matches!(spec.kind, TargetKind::Process { .. }) {
                writeln!(
                    out,
                    "  --confirm: skipped, a sim target cannot be confirmed"
                )?;
            } else {
                match confirm_sweep_failures(ctx, &svc, &detail.run.id, out) {
                    Ok(None) => {
                        writeln!(err, "hairspring: the remaining targets were not run")?;
                        return write_interrupted(err, true);
                    }
                    Ok(Some(false)) => {
                        writeln!(out, "  --confirm: the sweep stored no failure to confirm")?;
                    }
                    Ok(Some(true)) => {}
                    Err(e) => {
                        // The sweep is stored; later targets still run, and the command ends with the error status.
                        writeln!(err, "error: {name}: {e}")?;
                        code = worse_of(code, crate::EXIT_ERROR);
                    }
                }
            }
        }
        code = worse_of(
            code,
            match outcome.status {
                RunStatus::Passed => crate::EXIT_OK,
                RunStatus::Failed => crate::EXIT_VIOLATION,
                RunStatus::Error => crate::EXIT_ERROR,
                RunStatus::Inconclusive => crate::EXIT_INCONCLUSIVE,
            },
        );
        results.push((name.clone(), outcome));
    }

    match args.format {
        Format::Text => {}
        Format::Json => {
            let items: Vec<_> = results
                .iter()
                .map(|(t, o)| json!({ "target": t, "outcome": o }))
                .collect();
            writeln!(out, "{}", serde_json::to_string_pretty(&items)?)?;
        }
        Format::Junit => write!(out, "{}", ReportFormat::Junit.write(&results))?,
        Format::Sarif => write!(out, "{}", ReportFormat::Sarif.write(&results))?,
    }
    if interrupt::requested() {
        // Ctrl-C landed after the last run finished on its own. That run stands as stored; the command still says it
        // was told to stop.
        writeln!(
            err,
            "hairspring: interrupted after the last run had finished; its result stands"
        )?;
    }
    Ok(crate::status_after_interrupt(code, interrupt::requested()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_core::bundle::Bundle;
    use hairspring_engine::report::FailureReport;

    fn report(seed: u64) -> FailureReport {
        FailureReport {
            target: "svc".into(),
            backend: "hermit".into(),
            message: format!("seed {seed}"),
            original_len: 0,
            shrunk_len: 0,
            steps: vec![],
            bundle: Bundle::new(seed, "t", vec![]).with_target("svc").encode(),
        }
    }

    fn dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "hairspring-cli-bundles-{name}-{}",
            std::process::id()
        ))
    }

    #[test]
    fn a_backend_that_can_replay_gets_the_replay_command() {
        let bundle = Bundle::new(5, "t", vec![]).encode();
        let note = follow_up(true, "svc", Path::new("b.hairspring"), &bundle, "");
        assert_eq!(
            note,
            "bundle written: b.hairspring  (replay with `hairspring replay b.hairspring`)"
        );
    }

    #[test]
    fn a_finding_of_a_branch_gets_the_replay_command_when_it_holds_the_way() {
        let bundle = Bundle::new(5, "t", vec![])
            .with_param("branch_of", "run_a/1")
            .with_param("branch_way", "[]")
            .encode();
        let note = |replayable| follow_up(replayable, "svc", Path::new("b"), &bundle, "");
        assert_eq!(
            note(true),
            "bundle written: b  (replay with `hairspring replay b`)"
        );
        assert_eq!(note(false), "bundle written: b");
    }

    #[test]
    fn an_older_finding_of_a_branch_gets_no_command() {
        let bundle = Bundle::new(5, "t", vec![])
            .with_param("branch_of", "run_a/1")
            .encode();
        for replayable in [true, false] {
            let note = follow_up(replayable, "svc", Path::new("b.hairspring"), &bundle, "");
            assert_eq!(note, "bundle written: b.hairspring");
        }
    }

    #[test]
    fn a_backend_that_cannot_replay_is_told_to_run_the_seed_again_instead() {
        let bundle = Bundle::new(5, "t", vec![]).encode();
        let note = follow_up(false, "svc", Path::new("b.hairspring"), &bundle, "");
        assert_eq!(
            note,
            "bundle written: b.hairspring  (run again with: hairspring test svc --sweep --seeds 5..6)"
        );
        assert!(!note.contains("replay"));
        // The printed command must be one the parser takes.
        let command = note.split("with: ").nth(1).unwrap().trim_end_matches(')');
        let words: Vec<&str> = command.split_whitespace().collect();
        let parsed =
            <crate::cli::Cli as clap::Parser>::try_parse_from(words).expect("the advice parses");
        let crate::cli::Command::Test(args) = parsed.command else {
            panic!("not a test command")
        };
        assert!(args.sweep);
        assert_eq!(args.seeds.map(|r| (r.start, r.trials())), Some((5, 1)));
        let plain = follow_up(false, "svc", Path::new("b.hairspring"), "not a bundle", "");
        assert_eq!(plain, "bundle written: b.hairspring");
    }

    #[test]
    fn the_command_to_run_a_seed_again_asks_for_the_same_faults() {
        let words = "hairspring test shop --faults high --fault-kinds cut,restart";
        let parse = |words: &str| {
            let words = words.split_whitespace();
            let parsed = <crate::cli::Cli as clap::Parser>::try_parse_from(words);
            match parsed.expect("it parses").command {
                crate::cli::Command::Test(args) => args,
                _ => panic!("not a test command"),
            }
        };
        let (choice, options) = faults_asked(&parse(words));
        assert_eq!(options, " --faults high --fault-kinds cut,restart");
        assert!(!choice.is_empty());
        let bundle = Bundle::new(5, "t", vec![]).encode();
        let note = follow_up(false, "shop", Path::new("b"), &bundle, &options);
        let command = note.split("with: ").nth(1).unwrap().trim_end_matches(')');
        assert_eq!(faults_asked(&parse(command)), (choice, options));
        let (_, options) = faults_asked(&parse(
            "hairspring test shop --seed 5 --faults high --without-faults",
        ));
        let note = follow_up(false, "shop", Path::new("b"), &bundle, &options);
        assert!(
            note.ends_with("test shop --seed 5 --faults high --without-faults)"),
            "{note}"
        );
        assert!(faults_asked(&parse("hairspring test shop")).0.is_empty());
        for wrong in [
            "--without-faults",
            "--seed 1 --sweep --without-faults",
            "--seed 1 --sweep --for 1m --without-faults",
        ] {
            let words = format!("hairspring test shop {wrong}");
            let e = <crate::cli::Cli as clap::Parser>::try_parse_from(words.split_whitespace());
            assert!(e.is_err(), "{wrong}");
        }
        for wrong in ["--faults extreme", "--fault-kinds cut,extreme"] {
            let words = format!("hairspring test shop {wrong}");
            let e = <crate::cli::Cli as clap::Parser>::try_parse_from(words.split_whitespace());
            assert!(e.err().unwrap().to_string().contains("is one of"));
        }
    }

    #[test]
    fn a_bundle_is_written_for_every_failure_of_the_outcome_lowest_seed_first() {
        let out = RunOutcome::failed(1, 1, 1, report(3)).with_more_failures(vec![report(7)]);
        let d = dir("many");
        let paths = write_failure_bundles(&d, "svc", &out).unwrap();
        assert_eq!(paths.len(), 2);
        let seeds: Vec<u64> = paths
            .iter()
            .map(|p| {
                Bundle::decode(&std::fs::read_to_string(p).unwrap())
                    .unwrap()
                    .seed
            })
            .collect();
        assert_eq!(seeds, vec![3, 7]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_passing_outcome_writes_no_bundle() {
        let d = dir("none");
        let paths = write_failure_bundles(&d, "svc", &RunOutcome::passed(1, 1, 1)).unwrap();
        assert!(paths.is_empty());
        assert!(!d.exists());
    }
}

/// The more serious of two exit statuses: an error, then a violation, then an inconclusive sweep, then success. (The
/// numbers do not sort that way: inconclusive is 3.)
fn worse_of(a: i32, b: i32) -> i32 {
    let rank = |c: i32| match c {
        crate::EXIT_OK => 0,
        crate::EXIT_INCONCLUSIVE => 1,
        crate::EXIT_VIOLATION => 2,
        _ => 3,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

#[cfg(test)]
mod exit_order_tests {
    use super::worse_of;

    #[test]
    fn an_error_beats_a_violation_beats_an_inconclusive_sweep_beats_success() {
        assert_eq!(worse_of(3, 2), 2);
        assert_eq!(worse_of(3, 1), 1);
        assert_eq!(worse_of(1, 3), 1);
        assert_eq!(worse_of(0, 3), 3);
        assert_eq!(worse_of(3, 0), 3);
        assert_eq!(worse_of(2, 1), 2);
    }
}
