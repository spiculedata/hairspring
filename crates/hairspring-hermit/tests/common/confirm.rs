//! A fake `hermit` whose behaviour the test steers through small files next to it, and an engine built on it with a
//! failing target (`svc`) and a second target for the fixed build (`fixed`).
//!
//! Files in the fake's directory: `calls.log` (every invocation's arguments), `mode` (`plain` or `fpvary`, which gives
//! every call its own schedule summary), `skid_left` (how many base-margin calls report a skid overshoot),
//! `skid_double_fails` (the doubled margin overshoots too), `skid_base` (the margin that counts as the base one),
//! `skid_for` (only guests whose command contains this text overshoot), `verify` (`good`, `diverged`, `missing`,
//! `malformed`, `rejected`, `skid`, `host_input`, `run_failed`, `missing_fail`, `heal` (the guest exits 0 and does not fail
//! in the verify) or `hang`; a verify behaves as Hermit does, so a guest whose exit status does not
//! meet `--verify-allow` is rejected whatever `verify` says),
//! `sleep` (seconds each call takes), `sleep_from` (the number of the first call that sleeps, counting every call the
//! fake has seen; `count` holds that number and a test may reset it). A guest run by a verify sees `FAKE_VERIFY=1`.
use super::scratch;
use hairspring_core::bundle::Bundle;
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::{Engine, RunRequest};
use hairspring_engine::erased::Registry;
use hairspring_engine::scheduler::SchedulerSpec;
use hairspring_hermit::{HermitBackend, HermitSettings};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const FAKE: &str = r#"#!/bin/sh
dir=$(dirname "$0")
[ "$1" = "--version" ] && { echo "fake-hermit 0.0"; exit 0; }
echo "$@" >> "$dir/calls.log"
n=$(cat "$dir/count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$dir/count"
mode=$(cat "$dir/mode" 2>/dev/null || echo plain)
shift
seed=0
summary=""
vjson=""
skid=""
allow=success
while [ "$1" != "--" ]; do
  case "$1" in
    --sched-seed=*) seed=${1#--sched-seed=};;
    --summary-json=*) summary=${1#--summary-json=};;
    --verify-json=*) vjson=${1#--verify-json=};;
    --skid-margin=*) skid=${1#--skid-margin=};;
    --verify-allow=*) allow=${1#--verify-allow=};;
  esac
  shift
done
shift
nap=$(cat "$dir/sleep" 2>/dev/null || echo 0)
from=$(cat "$dir/sleep_from" 2>/dev/null || echo 0)
[ "$nap" -gt 0 ] && [ "$n" -ge "$from" ] && sleep "$nap"
case "$*" in
  *INFRA_MARKER*) echo "HERMIT_INTERNAL_FAILURE class=fake" >&2; echo "Error: fake failure" >&2; exit 1;;
esac
only=$(cat "$dir/skid_for" 2>/dev/null)
if [ -n "$only" ]; then
  case "$*" in *"$only"*) ;; *) skid="";; esac
fi
if [ -n "$skid" ]; then
  left=$(cat "$dir/skid_left" 2>/dev/null || echo 0)
  base=$(cat "$dir/skid_base" 2>/dev/null || echo "$skid")
  if [ "$skid" = "$base" ] && [ "$left" -gt 0 ]; then
    echo $((left - 1)) > "$dir/skid_left"
    echo "SKID_OVERSHOOT" >&2
    exit 101
  fi
  if [ "$skid" != "$base" ] && [ -f "$dir/skid_double_fails" ]; then
    echo "SKID_OVERSHOOT" >&2
    exit 101
  fi
fi
if [ -n "$summary" ]; then
  turns=10
  [ "$mode" = fpvary ] && turns=$((10 + n))
  printf '{"sched_turns": %s, "syscalls": 100, "virttime_elapsed": 5, "timeslice_stats": {"count": 1}, "per_thread_timeslice": []}' "$turns" > "$summary"
fi
echo "hermit: virtual-time epoch=fake" >&2
if [ -n "$vjson" ]; then
  vmode=$(cat "$dir/verify" 2>/dev/null || echo good)
  if [ "$vmode" = hang ]; then
    : > "$PWD/.hermit-verify-summary-AbC123"
    sleep 30
  fi
  [ "$vmode" = leaky ] && : > "$PWD/.hermit-verify-summary-Fresh1"
  if [ "$vmode" = heal ]; then
    echo fine
    rc=0
  else
    FAKE_VERIFY=1 FAKE_SCHED_SEED=$seed "$@"
    rc=$?
  fi
  tail='"infrastructure_error":null,"comparison":null'
  reject=""
  case "$allow:$rc" in failure:0|success:[1-9]*) reject=1;; esac
  if [ -n "$reject" ] || [ "$vmode" = rejected ]; then
    printf '{"verified":false,"bitwise_parity":false,"verdict":"no_result","no_result_reason":{"kind":"first_run_rejected","exit_code":%s,"signal":null,"stdout_bytes":128,"stderr_bytes":3003},%s}' "$rc" "$tail" > "$vjson"
    echo "HERMIT_INTERNAL_FAILURE class=cli-error" >&2
    echo "Error: First run during --verify exited with code $rc" >&2
    exit 125
  fi
  head='"verified":false,"bitwise_parity":false'
  case "$vmode" in
    good|hang|heal|leaky) printf '{"verified": true, "bitwise_parity": true, "verdict": "matched"}' > "$vjson";;
    diverged) printf '{"verified": true, "bitwise_parity": false, "verdict": "diverged"}' > "$vjson";;
    malformed) printf 'not json at all' > "$vjson";;
    skid)
      printf '{%s,"verdict":"infrastructure_error","no_result_reason":null,"infrastructure_error":{"kind":"skid_overshoot","count":2},"comparison":null}' "$head" > "$vjson"
      echo "Error: precise timer skid overshoot" >&2
      exit 125;;
    host_input)
      printf '{%s,"verdict":"infrastructure_error","no_result_reason":null,"infrastructure_error":{"kind":"host_input_changed","run":"run2","path":"/etc/hosts","before":{"dev":1,"ino":2},"after":{"dev":1,"ino":3}},"comparison":null}' "$head" > "$vjson"
      exit 1;;
    run_failed)
      printf '{%s,"verdict":"no_result","no_result_reason":{"kind":"run_failed","run":"run1","failure":"backend_failure","detail":"the backend failed to start"},%s}' "$head" "$tail" > "$vjson"
      echo "Error: the backend failed to start" >&2
      exit 125;;
    missing_fail)
      echo "HERMIT_INTERNAL_FAILURE class=cli-error" >&2
      echo "Error: Hermit fell over" >&2
      exit 125;;
    missing) ;;
  esac
  exit $rc
fi
FAKE_SCHED_SEED=$seed exec "$@"
"#;

/// Violates when the seed is 3 modulo 5, so a run starting at 1 fails at seed 3.
pub const SEEDED_BUG: &str = "[ $((FAKE_SCHED_SEED % 5)) -eq 3 ] && { echo 'HAIRSPRING_VIOLATION: balance went negative'; exit 1; }; echo fine";

#[derive(Clone)]
pub struct RigOptions {
    pub scheduler: SchedulerSpec,
    pub hermit_args: Vec<String>,
    pub control_hermit_args: Vec<String>,
    pub control_script: String,
    pub with_summaries: bool,
    pub extra_env: Vec<(String, String)>,
    /// The guest environment both targets carry (the target's own `env`).
    pub guest_env: Vec<(String, String)>,
    /// The failing target hangs on the first run after a test creates `hang_once` in the rig's directory, and times
    /// out after two seconds.
    pub hangs_once: bool,
    /// Both targets treat a timeout as the bug.
    pub hang_is_violation: bool,
    /// The failing target's guest script, in place of [`SEEDED_BUG`].
    pub svc_script: Option<String>,
    /// What the backend gives one run; a strict verify gets twice this.
    pub trial_timeout: Duration,
    /// Runs the failing target in a `work` directory inside the rig's directory instead of the test's own.
    pub svc_in_work_dir: bool,
}

impl Default for RigOptions {
    fn default() -> Self {
        RigOptions {
            scheduler: SchedulerSpec::default(),
            hermit_args: vec![],
            control_hermit_args: vec![],
            control_script: "echo fine".to_string(),
            with_summaries: true,
            extra_env: vec![],
            guest_env: vec![],
            hangs_once: false,
            hang_is_violation: false,
            svc_script: None,
            trial_timeout: Duration::from_secs(10),
            svc_in_work_dir: false,
        }
    }
}

pub struct Rig {
    pub dir: PathBuf,
    pub engine: Engine,
}

fn process(
    name: &str,
    script: &str,
    hermit_args: Vec<String>,
    scheduler: SchedulerSpec,
    env: BTreeMap<String, String>,
    trial_timeout_secs: Option<u64>,
    hang_is_violation: bool,
) -> TargetSpec {
    TargetSpec {
        name: name.into(),
        description: String::new(),
        kind: TargetKind::Process {
            command: vec!["/bin/sh".into(), "-c".into(), script.into()],
            env,
            cwd: None,
            hermit_args,
            trial_timeout_secs,
            scheduler,
            hang_is_violation,
            parallelism: 1,
            pass_env: true,
            rootfs: None,
            memory_mib: None,
            branch_limit: None,
            checkpoint_at: None,
            ready_timeout_secs: None,
            branch_points: false,
            backend: None,
        },
        budget: Budget {
            max_steps: 1,
            max_trials: 20,
            wall_secs: 60,
        },
    }
}

pub fn rig(name: &str, o: RigOptions) -> Rig {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch(name);
    let summaries = dir.join("summaries");
    std::fs::create_dir_all(&summaries).unwrap();
    let bin = dir.join("fake-hermit");
    std::fs::write(&bin, FAKE).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let guest_env: BTreeMap<String, String> = o.guest_env.iter().cloned().collect();
    let hang = format!(
        "[ -f {d}/hang_once ] && {{ rm {d}/hang_once; sleep 30; }}; {SEEDED_BUG}",
        d = dir.display()
    );
    let svc_script = o.svc_script.as_deref().unwrap_or(SEEDED_BUG);
    let mut svc = process(
        "svc",
        if o.hangs_once { &hang } else { svc_script },
        o.hermit_args.clone(),
        o.scheduler.clone(),
        guest_env.clone(),
        o.hangs_once.then_some(2),
        o.hang_is_violation,
    );
    if o.svc_in_work_dir {
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        if let TargetKind::Process { cwd, .. } = &mut svc.kind {
            *cwd = Some(work.display().to_string());
        }
    }
    let fixed = process(
        "fixed",
        &o.control_script,
        o.control_hermit_args,
        o.scheduler,
        guest_env,
        None,
        o.hang_is_violation,
    );
    let settings = HermitSettings {
        bin,
        trial_timeout: o.trial_timeout,
        summary_dir: o.with_summaries.then_some(summaries),
        extra_env: o.extra_env,
        ..HermitSettings::default()
    };
    let engine = Engine::new(
        Arc::new(Registry::new()),
        Config {
            targets: BTreeMap::from([("svc".to_string(), svc), ("fixed".to_string(), fixed)]),
        },
    )
    .with_backend(Arc::new(HermitBackend::new(settings)));
    Rig { dir, engine }
}

impl Rig {
    pub fn set(&self, file: &str, value: &str) {
        std::fs::write(self.dir.join(file), value).unwrap();
    }

    pub fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn clear_calls(&self) {
        let _ = std::fs::remove_file(self.dir.join("calls.log"));
    }

    /// The bundle of the failure a search finds from seed 1.
    pub fn bundle(&self) -> Bundle {
        let out = self
            .engine
            .run(&RunRequest::new("svc", 1), &mut |_| true)
            .unwrap();
        let failure = out.failure.expect("the search finds the seeded bug");
        let bundle = Bundle::decode(&failure.bundle).unwrap();
        self.clear_calls();
        bundle
    }
}
