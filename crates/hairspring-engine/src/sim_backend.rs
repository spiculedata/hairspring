//! Tree-exploration backend for registry `Sim` targets.
use crate::backend::{Backend, Progress, RunRequest};
use crate::backend_info::Capabilities;
use crate::config::{Budget, TargetKind, TargetSpec};
use crate::erased::{Erased, ErasedAction, Registry};
use crate::report::{
    DoctorDivergence, DoctorReport, FailureReport, ReplayOutcome, RunOutcome, Step,
};
use crate::EngineError;
use hairspring_core::bundle::Bundle;
use hairspring_core::doctor::doctor;
use hairspring_core::explore::{branching, Config as ExploreConfig, Failure};
use hairspring_core::point::{BackendKind, CommonInputs, IdentityDraft, Recorded};
use hairspring_core::replay::find_action;
use hairspring_core::shrink::shrink;
use hairspring_core::{ActionId, Sim};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const ROUND_STEPS: u64 = 100_000;
/// Error text of an outcome produced because the caller asked the run to stop.
pub const CANCELLED: &str = "cancelled";
const BUILD: &str = env!("CARGO_PKG_VERSION");

pub struct SimBackend {
    registry: Arc<Registry>,
}

impl SimBackend {
    pub fn new(registry: Arc<Registry>) -> Self {
        start_hashing_the_image();
        SimBackend { registry }
    }

    fn root(&self, spec: &TargetSpec) -> Result<Erased, EngineError> {
        let TargetKind::Sim { sim } = &spec.kind else {
            return Err(EngineError::BackendUnavailable(
                spec.kind.name().to_string(),
            ));
        };
        self.registry
            .instantiate(sim)
            .ok_or_else(|| EngineError::UnknownTarget(sim.clone()))
    }
}

/// Replays `path` from `root`, recording a labelled step with the state after each action.
pub fn trace(root: &Erased, path: &[ActionId]) -> Result<Vec<Step>, EngineError> {
    let mut state = root.clone();
    let mut steps = Vec::with_capacity(path.len());
    for (index, &id) in path.iter().enumerate() {
        if state.violated() {
            break;
        }
        let label = state.label_of(id).ok_or_else(|| {
            EngineError::Replay(format!("action {id:016x} is not enabled at step {index}"))
        })?;
        state = state.apply(ErasedAction(id));
        steps.push(Step {
            index,
            action_id: format!("{id:016x}"),
            label,
            state: state.state_debug(),
        });
    }
    Ok(steps)
}

/// The report of a failing walk found at `seed`: shrunk, traced step by step and bundled for replay.
pub(crate) fn failure_report(
    root: &Erased,
    req: &RunRequest,
    seed: u64,
    found: &Failure,
) -> Result<FailureReport, EngineError> {
    let shrunk = shrink(root, &found.path);
    let steps = trace(root, &shrunk)?;
    let bundle = Bundle::new(seed, BUILD, shrunk.clone())
        .with_target(req.target.clone())
        .with_backend(BackendKind::Sim.as_str());
    Ok(FailureReport {
        target: req.target.clone(),
        backend: BackendKind::Sim.as_str().to_string(),
        message: format!(
            "invariant violated; shrunk from {} to {} steps",
            found.path.len(),
            shrunk.len()
        ),
        original_len: found.path.len(),
        shrunk_len: shrunk.len(),
        steps,
        bundle: bundle.encode(),
    })
}

/// The image this process is running, as the file to read it from. On Linux that is `/proc/self/exe`, which opens the
/// image the kernel started even if the file at its path was replaced since (a rebuild or an upgrade under a running
/// server), so the digest is of the code that runs. Elsewhere it is the path `current_exe` gives.
fn running_image() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "linux") {
        let proc_exe = std::path::PathBuf::from("/proc/self/exe");
        if std::fs::File::open(&proc_exe).is_ok() {
            return Some(proc_exe);
        }
    }
    std::env::current_exe().ok()
}

static EXECUTABLE_SHA: OnceLock<Option<String>> = OnceLock::new();

fn hash_running_image() -> Option<String> {
    hairspring_core::environment::sha256_file(&running_image()?).ok()
}

/// SHA-256 of the running image, worked out once per process and kept: the code under test is compiled into it, so this
/// one digest covers the engine and the target. `None` when the image cannot be read, which leaves the input missing
/// (never a guess). Where the path of the running image can change under a process (not Linux), hashing starts when the
/// first backend is built, in the background, so it describes the image at the start; the first run waits for it only
/// if it is not done yet.
fn executable_sha() -> Option<String> {
    EXECUTABLE_SHA.get_or_init(hash_running_image).clone()
}

#[cfg(not(target_os = "linux"))]
fn start_hashing_the_image() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _ = executable_sha();
        });
    });
}

#[cfg(target_os = "linux")]
fn start_hashing_the_image() {}

impl Backend for SimBackend {
    fn id(&self) -> &'static str {
        BackendKind::Sim.as_str()
    }

    fn display_name(&self) -> &'static str {
        "Simulation"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            replay: true,
            shrink: true,
            ..Capabilities::default()
        }
    }

    fn run_inputs(&self, spec: &TargetSpec) -> Option<IdentityDraft> {
        self.root(spec).ok()?;
        Some(IdentityDraft::Sim(CommonInputs {
            hairspring_sha: executable_sha().map_or(Recorded::Missing, Recorded::Value),
            target: Recorded::Value(spec.name.clone()),
        }))
    }

    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Sim { .. })
    }

    fn run(
        &self,
        spec: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let root = self.root(spec)?;
        if req.mode.is_sweep() {
            return crate::sim_sweep::run(&root, req, budget, progress);
        }
        let started = Instant::now();
        let wall = Duration::from_secs(budget.wall_secs);
        let mut steps_total = 0u64;
        let mut round = 0u64;
        loop {
            let seed = req.seed.wrapping_add(round);
            let max_steps = ROUND_STEPS
                .min(budget.max_steps.saturating_sub(steps_total))
                .max(1);
            let cfg = ExploreConfig {
                seed,
                max_steps,
                ..ExploreConfig::default()
            };
            round += 1;
            if let Some(found) = branching(&root, &cfg) {
                steps_total += found.steps_executed;
                let failure = failure_report(&root, req, seed, &found)?;
                let _ = progress(Progress {
                    steps: steps_total,
                    trials: round,
                    message: "violation found".to_string(),
                    input_id: None,
                });
                return Ok(RunOutcome::failed(
                    steps_total,
                    round,
                    started.elapsed().as_millis() as u64,
                    failure,
                ));
            }
            steps_total += max_steps;
            if !progress(Progress {
                steps: steps_total,
                trials: round,
                message: format!("explored {steps_total} steps"),
                input_id: None,
            }) {
                return Ok(RunOutcome::error(CANCELLED));
            }
            if steps_total >= budget.max_steps
                || started.elapsed() >= wall
                || round >= budget.max_trials.max(1)
            {
                return Ok(RunOutcome::passed(
                    steps_total,
                    round,
                    started.elapsed().as_millis() as u64,
                ));
            }
        }
    }

    fn replay(&self, spec: &TargetSpec, bundle: &Bundle) -> Result<ReplayOutcome, EngineError> {
        let root = self.root(spec)?;
        let steps = trace(&root, &bundle.path)?;
        let mut state = root;
        for id in &bundle.path {
            if state.violated() {
                break;
            }
            let action = find_action(&state, *id)
                .ok_or_else(|| EngineError::Replay("action not enabled".to_string()))?;
            state = state.apply(action);
        }
        Ok(ReplayOutcome::new(state.violated(), steps))
    }

    fn doctor(
        &self,
        spec: &TargetSpec,
        seeds: u32,
        steps: usize,
    ) -> Result<DoctorReport, EngineError> {
        let root = self.root(spec)?;
        for i in 0..seeds.max(1) {
            let seed = u64::from(i) + 1;
            if let Err(d) = doctor(&root, seed, steps) {
                return Ok(DoctorReport {
                    ok: false,
                    seeds_checked: i + 1,
                    steps_per_seed: steps,
                    divergence: Some(DoctorDivergence { seed, step: d.step }),
                });
            }
        }
        Ok(DoctorReport {
            ok: true,
            seeds_checked: seeds.max(1),
            steps_per_seed: steps,
            divergence: None,
        })
    }
}
