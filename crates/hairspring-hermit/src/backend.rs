use crate::environment_probe::EnvironmentProbe;
use crate::events;
use crate::exec::{run_trial, scheduler_flags, Dirs, ProcessSpec, SpawnError, Trial};
use crate::host_identity::HostSources;
use crate::property_verdict::{self, FailureKey};
use crate::replay_environment::{self, MISS_ON_CHANGED_HOST, MISS_WITH_CHANGED_TARGET};
use crate::summary_dir::PrivateDir;
use crate::tally::{Tally, TrialObserver};
use crate::trace::{behaviour_hash, classify, steps, Verdict, HASH_SCHEME};
use crate::HermitSettings;
use hairspring_core::bundle::Bundle;
use hairspring_core::environment::EnvironmentIdentity;
use hairspring_core::point::BackendKind;
use hairspring_engine::backend::{Backend, Progress, ReplayOptions, RunRequest};
use hairspring_engine::backend_info::{BackendLimits, BackendVersion, Capabilities};
use hairspring_engine::config::{Budget, TargetKind, TargetSpec, MAX_PARALLELISM};
use hairspring_engine::confirm::{CheckResult, ConfirmRequest};
use hairspring_engine::probe::ProbeReport;
use hairspring_engine::report::{
    DoctorDivergence, DoctorReport, FailureReport, ReplayOutcome, RunOutcome,
};
use hairspring_engine::EngineError;
use hairspring_props::AssertKind;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod confirm;
pub(crate) mod cut_by_stop;
mod sweep;

use confirm::{inconclusive_text, Confirmation};

const BUILD: &str = env!("CARGO_PKG_VERSION");
const CANCELLED: &str = "cancelled";

/// Everything needed to describe one confirmed violation.
#[derive(Clone, Copy)]
struct Found<'a> {
    spec: &'a TargetSpec,
    p: &'a ProcessSpec<'a>,
    req: &'a RunRequest,
    seed: u64,
    trial: &'a Trial,
    kind: FailureKind,
    reason: &'a str,
    confirmed: &'a Confirmation,
    /// The environment the run started in, taken before any trial or confirmation rerun could change it.
    environment: &'a EnvironmentIdentity,
}

/// What kind of finding a failing trial is, as the report and the bundle name it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    Violation,
    Deadlock,
}

impl FailureKind {
    /// The kind of finding a verdict is, `None` for verdicts that are not findings.
    fn of(verdict: &Verdict) -> Option<FailureKind> {
        match verdict {
            Verdict::Violation(_) => Some(FailureKind::Violation),
            Verdict::Deadlock(_) => Some(FailureKind::Deadlock),
            _ => None,
        }
    }

    fn bundle_name(self) -> &'static str {
        match self {
            FailureKind::Violation => "violation",
            FailureKind::Deadlock => "deadlock",
        }
    }
}

/// One finished trial and everything needed to judge it.
struct Judged<'a> {
    spec: &'a TargetSpec,
    p: &'a ProcessSpec<'a>,
    req: &'a RunRequest,
    index: u64,
    seed: u64,
    trial: &'a Trial,
    timeout: Duration,
    clipped: bool,
    started: Instant,
    environment: &'a EnvironmentIdentity,
}

pub struct HermitBackend {
    pub(crate) settings: HermitSettings,
    /// Where Hermit writes each trial's summary; `None` turns schedule fingerprints off (no directory configured, or
    /// one that could not be made private).
    summaries: Option<PrivateDir>,
    /// Where the events file's per-trial directories go when `events_dir` is set; otherwise `summaries` is used.
    events_scratch: Option<PrivateDir>,
    /// Where each trial's own directory for Hermit's temporary files goes, or why it could not be made.
    trials: Result<PrivateDir, String>,
    /// Told about every trial of every run; `None` does nothing.
    observer: Option<Arc<dyn TrialObserver>>,
    /// Reads the host's identity: the running machine unless a test says otherwise.
    probe: EnvironmentProbe,
}

/// Most characters of the guest's own reason kept in a failure message, so that the counts and the "not reproducible"
/// note that follow it, in the longest message there can be, still fit the 500 characters a result may carry.
const MAX_GUEST_REASON_CHARS: usize = 150;

/// One line of at most `max` characters, with `...` at the end of a text that was cut.
fn cut_for_message(text: &str, max: usize) -> String {
    let line = hairspring_engine::trial_log::one_line_marked(text);
    if line.chars().count() <= max {
        return line;
    }
    let kept: String = line
        .chars()
        .take(max - hairspring_engine::trial_log::CUT_MARK.len())
        .collect();
    format!("{kept}{}", hairspring_engine::trial_log::CUT_MARK)
}

impl HermitBackend {
    pub fn new(settings: HermitSettings) -> HermitBackend {
        let summaries = settings
            .summary_dir
            .as_deref()
            .and_then(|base| PrivateDir::create(base).ok());
        let events_scratch = settings
            .events_dir
            .as_deref()
            .and_then(|base| PrivateDir::create(base).ok());
        let trials =
            PrivateDir::create_unique(&settings.trial_dir, "hairspring-trials").map_err(|e| {
                format!(
                    "cannot create a private directory for trials in {}: {e}",
                    settings.trial_dir.display()
                )
            });
        HermitBackend {
            settings,
            summaries,
            events_scratch,
            trials,
            observer: None,
            probe: EnvironmentProbe::new(HostSources::system()),
        }
    }

    /// Reads the host's identity from `host_sources` instead of the running machine.
    #[must_use]
    pub fn with_host_sources(self, host_sources: HostSources) -> HermitBackend {
        HermitBackend {
            probe: self.probe.with_sources(host_sources),
            ..self
        }
    }

    /// The environment this run would record, or that a replay compares against.
    pub(crate) fn environment(&self, p: &ProcessSpec) -> EnvironmentIdentity {
        let extra: Vec<String> = self
            .settings
            .extra_env
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        self.probe.identity(&self.settings.bin, &extra, p)
    }

    /// Reports every trial of every run to `observer` (see [`TrialObserver`]).
    #[must_use]
    pub fn with_observer(self, observer: Arc<dyn TrialObserver>) -> HermitBackend {
        HermitBackend {
            observer: Some(observer),
            ..self
        }
    }

    pub(crate) fn dirs(&self) -> Dirs<'_> {
        Dirs {
            summaries: self.summaries.as_ref(),
            events: self.events_scratch.as_ref().or(self.summaries.as_ref()),
            trials: Some(&self.trials),
        }
    }

    /// The events transport this backend uses, as recorded in bundles.
    fn events_transport(&self) -> &'static str {
        if self.settings.events_file {
            "file"
        } else {
            "stream"
        }
    }

    /// Refuses to start a run or replay whose events file cannot work, before any trial is spent.
    pub(crate) fn check_events_setup(&self, p: &ProcessSpec) -> Result<(), EngineError> {
        match events::config_problem(
            self.settings.events_file,
            p.hermit_args,
            self.dirs().events.is_some(),
        ) {
            Some(problem) => Err(EngineError::Backend(problem)),
            None => Ok(()),
        }
    }

    /// Uses `HAIRSPRING_HERMIT` or `hermit` from the PATH.
    pub fn from_env() -> HermitBackend {
        HermitBackend::new(HermitSettings::default())
    }

    /// The target's process settings, after checking that its program can be started (see [`crate::program`]).
    pub(crate) fn process<'a>(&self, spec: &'a TargetSpec) -> Result<ProcessSpec<'a>, EngineError> {
        let p = Self::process_spec(spec)?;
        crate::program::check(&p)?;
        crate::pass_env_warning::warn_once(&p);
        Ok(p)
    }

    fn process_spec(spec: &TargetSpec) -> Result<ProcessSpec<'_>, EngineError> {
        match &spec.kind {
            TargetKind::Process {
                command,
                env,
                cwd,
                hermit_args,
                trial_timeout_secs,
                scheduler,
                hang_is_violation,
                parallelism,
                pass_env,
                backend: _,
                rootfs: _,
                memory_mib: _,
                branch_limit: _,
                checkpoint_at: _,
                ready_timeout_secs: _,
                branch_points: _,
            } => Ok(ProcessSpec {
                target: &spec.name,
                command,
                env,
                cwd: cwd.as_deref(),
                hermit_args,
                trial_timeout_secs: *trial_timeout_secs,
                scheduler,
                hang_is_violation: *hang_is_violation,
                parallelism: *parallelism,
                pass_env: *pass_env,
            }),
            other => Err(EngineError::BackendUnavailable(other.name().to_string())),
        }
    }

    /// The target's own limit if it set one, otherwise the backend default.
    pub(crate) fn trial_timeout(&self, p: &ProcessSpec) -> Duration {
        p.trial_timeout_secs
            .map(Duration::from_secs)
            .unwrap_or(self.settings.trial_timeout)
    }

    /// Classifies a trial. A timeout is only a violation when the target says a hang is the bug. Hermit's own refusal to
    /// start the program is a configuration error, whatever else the trial printed.
    pub(crate) fn verdict(&self, p: &ProcessSpec, t: &Trial, timeout: Duration) -> Verdict {
        if let Some(line) = crate::program::hermit_refused_program(p, t) {
            return Verdict::Infra(crate::program::refused_program_message(p, &line));
        }
        classify(t, timeout.as_secs()).with_hang_policy(p.hang_is_violation)
    }

    /// [`HermitBackend::verdict`] for a trial of a sweep. A trial that the run's own wall clock cut short did not hang
    /// by its own limit, so the hang policy is not applied to it: it stays a hang, which the caller records as cut, and
    /// nothing it had printed before it was killed is a finding.
    pub(crate) fn sweep_verdict(
        &self,
        p: &ProcessSpec,
        t: &Trial,
        timeout: Duration,
        cut_by_budget: bool,
    ) -> Verdict {
        if !cut_by_budget {
            return self.verdict(p, t, timeout);
        }
        if let Some(line) = crate::program::hermit_refused_program(p, t) {
            return Verdict::Infra(crate::program::refused_program_message(p, &line));
        }
        // Killed by the run's clock, which decides nothing about the program: whatever it had printed before it was
        // killed, the report of a killed process decides nothing (docs/guest-protocol.md), so it is a hang, which the
        // caller records as cut. The hang policy belongs to a trial's own limit only.
        classify(t, timeout.as_secs())
    }

    /// Runs one trial of a process target at `seed` and returns everything captured, without judging it. This is what
    /// the engine's run loop does per seed, exposed for tooling and tests that need the raw outcome (output, exit
    /// status, schedule, guest events).
    pub fn run_one(&self, spec: &TargetSpec, seed: u64) -> Result<Trial, EngineError> {
        let p = self.process(spec)?;
        self.trial(&p, seed, self.trial_timeout(&p))
            .map_err(|e| EngineError::Backend(e.to_string()))
    }

    pub(crate) fn trial(
        &self,
        p: &ProcessSpec,
        seed: u64,
        timeout: Duration,
    ) -> Result<Trial, SpawnError> {
        run_trial(&self.settings, p, seed, timeout, self.dirs())
    }

    /// Runs the trials for the seeds `base + range` at the same time, returning results in range order.
    fn run_batch(
        &self,
        p: &ProcessSpec,
        base: u64,
        range: std::ops::Range<u64>,
        timeout: Duration,
    ) -> Vec<Result<Trial, SpawnError>> {
        if range.end - range.start == 1 {
            return vec![self.trial(p, base.wrapping_add(range.start), timeout)];
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = range
                .map(|i| scope.spawn(move || self.trial(p, base.wrapping_add(i), timeout)))
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join().unwrap_or_else(|_| {
                        Err(SpawnError::Other("a trial thread panicked".to_string()))
                    })
                })
                .collect()
        })
    }

    /// Decides what one finished trial means. Returns the run's outcome when the run should end here.
    fn judge(&self, j: &Judged, tally: &mut Tally) -> Option<RunOutcome> {
        let cut_by_budget = j.trial.timed_out && j.clipped;
        // Out of budget, not out of patience: inconclusive, never a finding. The rest of the batch is still judged
        // first, because a violation among trials that already ran must not be thrown away.
        let verdict = self.verdict(j.p, j.trial, j.timeout);
        let verdict = if cut_by_budget {
            verdict.cut_by_budget()
        } else {
            verdict
        };
        tally.on_trial(j.index, j.seed, j.trial, &verdict);
        match verdict {
            Verdict::Infra(msg) => Some(tally.with_log(infra(msg))),
            Verdict::Inconclusive(_) => {
                tally.unusable();
                None
            }
            Verdict::Hang(_) if cut_by_budget => {
                tally.cut_by_budget();
                None
            }
            Verdict::Hang(_) => {
                tally.hang();
                None
            }
            Verdict::Violation(reason) => {
                Some(self.finding(j, tally, FailureKind::Violation, &reason))
            }
            Verdict::Deadlock(reason) => {
                Some(self.finding(j, tally, FailureKind::Deadlock, &reason))
            }
            Verdict::Pass => {
                tally.pass();
                None
            }
        }
    }

    /// Confirms a failing trial by rerunning its seed and builds the outcome that ends the run.
    fn finding(&self, j: &Judged, tally: &Tally, kind: FailureKind, reason: &str) -> RunOutcome {
        let confirmed = self.confirm_violation(j.p, j.seed, j.trial, kind, j.timeout);
        let failure = self.failure(&Found {
            spec: j.spec,
            p: j.p,
            req: j.req,
            seed: j.seed,
            trial: j.trial,
            kind,
            reason,
            confirmed: &confirmed,
            environment: j.environment,
        });
        let ms = j.started.elapsed().as_millis() as u64;
        let (distinct, work) = tally.schedule_stats();
        tally.with_partial_properties(
            RunOutcome::failed(j.index + 1, j.index + 1, ms, failure)
                .with_inconclusive(tally.inconclusive)
                .with_schedule_stats(distinct, work),
        )
    }

    fn failure(&self, found: &Found) -> FailureReport {
        let Found {
            spec,
            p,
            req,
            seed,
            trial: t,
            kind,
            reason,
            confirmed,
            environment,
        } = *found;
        let hash = behaviour_hash(t);
        let total = self.settings.repro_runs;
        let (reproduced, inconclusive) = (confirmed.reproduced, confirmed.inconclusive);
        let lead = match kind {
            FailureKind::Violation => "property violated",
            FailureKind::Deadlock => "deadlock",
        };
        // The guest's words are cut, never what follows them: the confirmation counts must survive the server's limit.
        let reason = cut_for_message(reason, MAX_GUEST_REASON_CHARS);
        let mut message =
            format!("{lead} at sched-seed {seed} ({reason}); reproduced {reproduced}/{total}");
        if inconclusive > 0 {
            message.push_str(&inconclusive_text(
                inconclusive,
                confirmed.first_error.as_deref(),
            ));
        }
        if reproduced + inconclusive < total {
            message.push_str(" - not reproducible: the program or its environment is non-deterministic under hermit");
        }
        let mut bundle = Bundle::new(seed, BUILD, vec![])
            .with_target(req.target.clone())
            .with_backend(BackendKind::Hermit.as_str())
            .with_param("sched_seed", seed.to_string())
            .with_param("epoch", self.settings.epoch.clone())
            .with_param("heuristic", p.scheduler.effective_heuristic().name())
            .with_param("scheduler", scheduler_flags(p.scheduler).join(" "))
            .with_param("hermit_args", p.hermit_args.join(" "))
            .with_param("failure_kind", kind.bundle_name())
            .with_param("hang_is_violation", p.hang_is_violation.to_string())
            .with_param("events_transport", self.events_transport())
            .with_param("output_hash", hash)
            .with_param("output_hash_scheme", HASH_SCHEME);
        if let Some(schedule) = &t.schedule {
            bundle = bundle.with_param("schedule_fingerprint", schedule.fingerprint.clone());
        }
        bundle = environment.apply_to(bundle);
        if let Some(key) = property_verdict::primary_key(t) {
            // What replay must see fail again; bundles without these (older ones, legacy violations) skip the check.
            bundle = bundle
                .with_param("property", key.id)
                .with_param("property_kind", key.kind.as_str())
                .with_param("property_reason", property_verdict::reason_name(key.reason));
        }
        let steps = steps(
            p.command,
            seed,
            &self.settings.epoch,
            p.scheduler.effective_heuristic().name(),
            t,
            None,
        );
        FailureReport {
            target: spec.name.clone(),
            backend: BackendKind::Hermit.as_str().to_string(),
            message,
            original_len: steps.len(),
            shrunk_len: steps.len(),
            steps,
            bundle: bundle.encode(),
        }
    }
}

/// Whether the rerun's output hashes like the recording; `None` when the bundle has no hash, or when it was hashed by
/// the earlier scheme (no `output_hash_scheme`) and this rerun's output was cut, which that scheme hashed differently.
pub(crate) fn output_matches(bundle: &Bundle, trial: &Trial) -> Option<bool> {
    let recorded = bundle.params.get("output_hash")?;
    let older_scheme = !bundle.params.contains_key("output_hash_scheme");
    if older_scheme && trial.stdout_omitted.is_truncated() {
        return None;
    }
    Some(*recorded == behaviour_hash(trial))
}

/// Whether the rerun failed the way the bundle recorded (a deadlock or an ordinary violation); `None` for bundles
/// without a recorded kind, and for a rerun that did not fail at all.
pub(crate) fn failure_kind_matches(bundle: &Bundle, verdict: &Verdict) -> Option<bool> {
    let recorded = bundle.params.get("failure_kind")?;
    let now = FailureKind::of(verdict)?;
    Some(recorded == now.bundle_name())
}

/// What replay says about how closely the rerun matched the recording: the output, and the schedule when both are known.
fn replay_notes(
    bundle: &Bundle,
    trial: &Trial,
    verdict: &Verdict,
    hang_relaxed: bool,
) -> Option<String> {
    let yes_no = |same: bool| if same { "yes" } else { "no" };
    let mut notes = Vec::new();
    if hang_relaxed {
        notes.push(
            "timed out again; this target no longer treats a hang as a violation".to_string(),
        );
    }
    match output_matches(bundle, trial) {
        Some(true) => notes.push("output matches the recording: yes".to_string()),
        Some(false) => notes.push(
            "output matches the recording: no (the program or environment changed)".to_string(),
        ),
        None if bundle.params.contains_key("output_hash") => {
            notes.push("hash scheme changed; output not compared".to_string())
        }
        None => {}
    }
    if let (Some(recorded), Some(now)) =
        (bundle.params.get("schedule_fingerprint"), &trial.schedule)
    {
        notes.push(format!(
            "schedule matches the recording: {}",
            yes_no(*recorded == now.fingerprint)
        ));
    }
    if let Some(same) = property_matches(bundle, trial) {
        notes.push(format!(
            "the recorded property failed again: {}",
            yes_no(same)
        ));
    }
    if let Some(same) = failure_kind_matches(bundle, verdict) {
        notes.push(format!(
            "failure kind matches the recording: {}",
            yes_no(same)
        ));
    }
    if let Verdict::Inconclusive(why) = verdict {
        notes.push(format!("the rerun was inconclusive: {why}"));
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// Whether the rerun failed the property the bundle recorded; `None` for bundles that recorded none (older ones, and
/// failures that were an exit status or a legacy violation line). A kind or reason this build cannot parse matches
/// nothing: replay would rather say "not reproduced" than confirm a property it cannot identify. Bundles from before
/// `property_reason` existed match on id and kind alone.
pub(crate) fn property_matches(bundle: &Bundle, trial: &Trial) -> Option<bool> {
    let id = bundle.params.get("property")?;
    let kind = match bundle.params.get("property_kind") {
        Some(k) => match AssertKind::from_wire(k) {
            Some(kind) => Some(kind),
            None => return Some(false),
        },
        None => None,
    };
    let reason = bundle.params.get("property_reason");
    let failing = property_verdict::failing_keys(trial);
    Some(failing.iter().any(|k: &FailureKey| {
        k.id == *id
            && kind.is_none_or(|expected| expected == k.kind)
            && reason.is_none_or(|r| r == property_verdict::reason_name(k.reason))
    }))
}

/// Replay is only meaningful under the scheduling strategy the bundle was recorded with. Bundles from before scheduler
/// options existed recorded no flags and always used the default random strategy.
pub(crate) fn check_same_scheduler(p: &ProcessSpec, bundle: &Bundle) -> Result<(), EngineError> {
    let current = scheduler_flags(p.scheduler).join(" ");
    let recorded = bundle
        .params
        .get("scheduler")
        .cloned()
        .unwrap_or_else(|| "--sched-heuristic=random".to_string());
    if recorded != current {
        return Err(EngineError::Backend(format!(
            "bundle was recorded with scheduler flags `{recorded}` but target uses `{current}`; replay needs the same scheduler"
        )));
    }
    // Extra Hermit arguments can change the schedule too (for example `--chaos-target-races`).
    let current_args = p.hermit_args.join(" ");
    let recorded_args = bundle
        .params
        .get("hermit_args")
        .cloned()
        .unwrap_or_default();
    if recorded_args != current_args {
        return Err(EngineError::Backend(format!(
            "bundle was recorded with hermit_args `{recorded_args}` but target uses `{current_args}`; replay needs the same hermit_args"
        )));
    }
    Ok(())
}

impl HermitBackend {
    /// [`Backend::replay_with`] with the run's time cut to `cap` when that is less than the target's own limit. A run the
    /// cap, not the target, cut short says nothing about the bundle, so it is an error ([`REPLAY_CLIPPED`]) and never a
    /// miss.
    pub(crate) fn replay_capped(
        &self,
        spec: &TargetSpec,
        bundle: &Bundle,
        options: ReplayOptions,
        cap: Option<Duration>,
    ) -> Result<ReplayOutcome, EngineError> {
        let p = self.process(spec)?;
        check_same_scheduler(&p, bundle)?;
        self.check_events_setup(&p)?;
        self.check_same_events_transport(bundle)?;
        let environment = replay_environment::check(
            bundle,
            &self.environment(&p),
            options.allow_environment_change,
        )?;
        let seed = bundle
            .params
            .get("sched_seed")
            .and_then(|s| s.parse().ok())
            .unwrap_or(bundle.seed);
        let mut settings = self.settings.clone();
        if let Some(epoch) = bundle.params.get("epoch") {
            settings.epoch = epoch.clone();
        }
        let own = self.trial_timeout(&p);
        let timeout = cap.map_or(own, |c| c.min(own));
        let trial = run_trial(&settings, &p, seed, timeout, self.dirs())
            .map_err(|e| EngineError::Backend(e.to_string()))?;
        let verdict = self.verdict(&p, &trial, timeout);
        if timeout < own && matches!(classify(&trial, timeout.as_secs()), Verdict::Hang(_)) {
            return Err(EngineError::Backend(REPLAY_CLIPPED.to_string()));
        }
        if let Verdict::Infra(m) = &verdict {
            return Err(EngineError::Backend(m.clone()));
        }
        let hang_relaxed = matches!(verdict, Verdict::Hang(_))
            && bundle.params.get("hang_is_violation").map(String::as_str) == Some("true");
        let matches = output_matches(bundle, &trial);
        let reproduced = FailureKind::of(&verdict).is_some()
            && failure_kind_matches(bundle, &verdict) != Some(false)
            && matches != Some(false)
            && property_matches(bundle, &trial) != Some(false);
        let mut notes = replay_notes(bundle, &trial, &verdict, hang_relaxed);
        if !reproduced && environment.differs {
            let miss = if environment.target_differs {
                format!("{MISS_ON_CHANGED_HOST} ({MISS_WITH_CHANGED_TARGET})")
            } else {
                MISS_ON_CHANGED_HOST.to_string()
            };
            notes = Some(match notes {
                Some(existing) => format!("{existing}; {miss}"),
                None => miss,
            });
        }
        let steps = steps(
            p.command,
            seed,
            &settings.epoch,
            p.scheduler.effective_heuristic().name(),
            &trial,
            notes,
        );
        Ok(ReplayOutcome::new(reproduced, steps)
            .with_warnings(environment.warnings)
            .with_environment_changed(environment.differs))
    }

    /// Replaying through the other transport would change what the guest sees (its `/tmp`, its environment), so the
    /// schedule would not reproduce. Bundles from before the setting existed used the stream transport.
    pub(crate) fn check_same_events_transport(&self, bundle: &Bundle) -> Result<(), EngineError> {
        let recorded = bundle
            .params
            .get("events_transport")
            .map_or("stream", String::as_str);
        let current = self.events_transport();
        if recorded == current {
            return Ok(());
        }
        Err(EngineError::Backend(format!(
            "events transport differs: the bundle was recorded with the `{recorded}` transport but this backend uses `{current}`; replay needs the same `events_file` setting"
        )))
    }
}

/// The error of a replay whose time was cut short by a cap that is less than the target's own limit.
pub(crate) const REPLAY_CLIPPED: &str =
    "the replay was cut short by the confirmation's wall budget";

fn infra(msg: impl Into<String>) -> RunOutcome {
    RunOutcome::error(msg)
}

impl Backend for HermitBackend {
    fn id(&self) -> &'static str {
        BackendKind::Hermit.as_str()
    }

    fn display_name(&self) -> &'static str {
        "Hermit"
    }

    fn probe(&self) -> ProbeReport {
        crate::host::probe_machine()
    }

    fn version(&self) -> BackendVersion {
        // The Hermit program's own version and hash are not listed: reading them would start it.
        BackendVersion::new(env!("CARGO_PKG_VERSION"))
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            replay: true,
            confirm: true,
            strict_verify: true,
            multi_process: true,
            ..Capabilities::default()
        }
    }

    fn limits(&self) -> BackendLimits {
        BackendLimits {
            max_parallelism: Some(MAX_PARALLELISM),
            ..BackendLimits::default()
        }
    }

    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Process { .. })
    }

    fn run(
        &self,
        spec: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        if req.mode.is_sweep() {
            return self.run_sweep(spec, req, budget, progress);
        }
        let p = self.process(spec)?;
        self.check_events_setup(&p)?;
        let environment = self.environment(&p);
        let started = Instant::now();
        let wall = Duration::from_secs(budget.wall_secs);
        let trials = budget.max_trials.max(1);
        let width = u64::from(p.parallelism.max(1));
        let mut tally = Tally::new(self.observer.clone());
        let mut next = 0u64;
        while next < trials {
            let remaining = wall.saturating_sub(started.elapsed());
            if next > 0 && remaining.is_zero() {
                return Ok(tally.finish(started));
            }
            let allowed = remaining.max(Duration::from_secs(1));
            // True when the wall budget, not the target's own limit, is what cut the trials short.
            let clipped = allowed < self.trial_timeout(&p);
            let timeout = self.trial_timeout(&p).min(allowed);
            let batch = next..trials.min(next + width);
            let results = self.run_batch(&p, req.seed, batch.clone(), timeout);
            if cut_by_stop::cut_by_stop(&results, next, progress) {
                return Ok(RunOutcome::error(CANCELLED));
            }
            // Judge in seed order so the reported failure is the lowest failing seed, as in a sequential run.
            for (i, result) in batch.clone().zip(results) {
                let seed = req.seed.wrapping_add(i);
                let trial = match result {
                    Ok(t) => t,
                    Err(e) => return Ok(tally.with_log(infra(e.to_string()))),
                };
                let judged = Judged {
                    spec,
                    p: &p,
                    req,
                    index: i,
                    seed,
                    trial: &trial,
                    timeout,
                    clipped,
                    started,
                    environment: &environment,
                };
                let ended = self.judge(&judged, &mut tally);
                tally.hand_over(req);
                if let Some(outcome) = ended {
                    if let Some(failure) = &outcome.failure {
                        req.judged_finding(failure);
                    }
                    return Ok(outcome);
                }
            }
            if tally.budget_cut {
                return Ok(tally.finish(started));
            }
            next = batch.end;
            if !progress(Progress {
                steps: next,
                trials: next,
                message: tally.progress_message(trials),
                input_id: None,
            }) {
                return Ok(RunOutcome::error(CANCELLED));
            }
        }
        Ok(tally.finish(started))
    }

    fn replay(&self, spec: &TargetSpec, bundle: &Bundle) -> Result<ReplayOutcome, EngineError> {
        self.replay_with(spec, bundle, ReplayOptions::default())
    }

    fn replay_with(
        &self,
        spec: &TargetSpec,
        bundle: &Bundle,
        options: ReplayOptions,
    ) -> Result<ReplayOutcome, EngineError> {
        self.replay_capped(spec, bundle, options, None)
    }

    fn confirm(
        &self,
        spec: &TargetSpec,
        control: Option<&TargetSpec>,
        bundle: &Bundle,
        req: &ConfirmRequest,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<Vec<CheckResult>, EngineError> {
        crate::confirm::run(self, spec, control, bundle, req, progress)
    }

    fn doctor(
        &self,
        spec: &TargetSpec,
        seeds: u32,
        _steps: usize,
    ) -> Result<DoctorReport, EngineError> {
        let p = self.process(spec)?;
        let timeout = self.trial_timeout(&p);
        let backend_err = |e: SpawnError| EngineError::Backend(e.to_string());
        for i in 0..seeds.max(1) {
            let seed = u64::from(i) + 1;
            let (a, b) = (
                self.trial(&p, seed, timeout).map_err(backend_err)?,
                self.trial(&p, seed, timeout).map_err(backend_err)?,
            );
            for t in [&a, &b] {
                if let Verdict::Infra(m) = self.verdict(&p, t, timeout) {
                    return Err(EngineError::Backend(m));
                }
                if t.timed_out {
                    // Two kills at wall-clock deadlines capture different output; that is not nondeterminism.
                    return Err(EngineError::Backend(format!(
                        "a doctor trial timed out after {}s; raise trial_timeout_secs so both runs can finish",
                        timeout.as_secs()
                    )));
                }
            }
            if behaviour_hash(&a) != behaviour_hash(&b) {
                return Ok(DoctorReport {
                    ok: false,
                    seeds_checked: i + 1,
                    steps_per_seed: 0,
                    divergence: Some(DoctorDivergence { seed, step: 0 }),
                });
            }
        }
        Ok(DoctorReport {
            ok: true,
            seeds_checked: seeds.max(1),
            steps_per_seed: 0,
            divergence: None,
        })
    }
}

#[cfg(test)]
mod tests;
