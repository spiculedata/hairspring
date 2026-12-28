//! The chain driver: one prepare, one restore of it that runs to the guest's second stop and is checkpointed there (c2),
//! then control restores of c2 and branch restores of c2 given another seed file, in a fixed order (all controls, then the
//! branches). It runs the backend's own prepare, `chain_slice` and restore functions and adds only the run order, the start
//! rule, the gates and the END codes of the chain design, and its private records (the steps log and a record for
//! each run, with a `chain` record of its own). It compares nothing but equality of serial output among the controls.
//!
//! The job value is the plan's and the same for the prepare, the slice and every restore, so the six input files differ
//! between arms only in the seed value (a crash-point session also gives each run its own trigger value).
use crate::chain::{Chained, FileSizes};
use crate::chain_end::{ChainChecks, ChainEnd};
use crate::driver::{
    end_code, prepare_record, probe_row, rdrand_in_prepare, records_dir, restore_one,
    start_allowed, steps_log, write_record, Ended, Group, PrepareSummary, Slot, OTHER_SEED_STEP,
    TRIAL_CAP,
};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::prepare::Prepared;
use crate::session::Session;
use crate::spawn::SpawnLog;
use crate::steps::{error_text, Steps};
use crate::trial::FIRST_RESTORE_RUN;
use hairspring_engine::probe::ProbeReport;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the start rule allows for a prepare, for the slice (its outer cap, the kill grace and the destroys around it) and
/// for a restore.
const PREPARE_WORST: Duration = Duration::from_secs(445);
/// The start rule's figure for the slice: its worst wall from the VM start (275 s: the 200 s cap, a destroy bound of 60 s and the kill
/// ladder of 15 s) plus the 300 s of host steps before the VM start (the lock, the free-space check, a destroy and two module
/// questions, 60 s each at most). The wall-clock cap is 2,015 s (the `END:WCAP` rule), under which
/// the twelve restores of the plan fit with no spare (the twelfth starts at 2,220 s, the last start the rule allows).
///
/// The figure is the design's and counts one destroy after the VM. A destroy that fails is tried once more (see
/// `Session::end_vm`), which can add up to 60 s to a slice and to each restore (`RUN_WORST`, `PREPARE_WORST`) in the worst
/// case. The figures are not changed here, because the twelve-restore fit above is a rule of the design; a session whose
/// destroys fail can therefore run past its start rule by that much.
const SLICE_WORST: Duration = Duration::from_secs(575);
const RUN_WORST: Duration = Duration::from_secs(95);

/// What to run.
#[derive(Debug, Clone, Copy)]
pub struct ChainPlan {
    pub seed: u64,
    /// The job value the guest is given in every run (2 prints, 3 stops by the hypercall).
    pub job: u64,
    pub control_restores: u32,
    pub other_seed_restores: u32,
    /// A run starts only if it can end by this time.
    pub deadline: Option<Instant>,
    pub rdrand_accepted: bool,
    /// Lets a library caller (the tests) run fewer restores than the ten and two of the chain design. The driver binary never sets it.
    pub allow_reduced: bool,
    pub probe: Option<fn() -> ProbeReport>,
    pub prepare_worst: Duration,
    pub slice_worst: Duration,
    pub run_worst: Duration,
    /// Whether c1 is read again before each restore of c2 (on by default).
    pub checks: ChainChecks,
}

impl ChainPlan {
    pub fn new(seed: u64, job: u64, control_restores: u32, other_seed_restores: u32) -> ChainPlan {
        ChainPlan {
            seed,
            job,
            control_restores,
            other_seed_restores,
            deadline: None,
            rdrand_accepted: false,
            allow_reduced: false,
            probe: None,
            prepare_worst: PREPARE_WORST,
            slice_worst: SLICE_WORST,
            run_worst: RUN_WORST,
            checks: ChainChecks::default(),
        }
    }
}

/// The restores of c2 the chain contract asks for: ten controls and two of another seed, so with the prepare and the slice,
/// 14 starts.
pub const CONTROL_RESTORES: u32 = 10;
pub const OTHER_SEED_RESTORES: u32 = 2;
/// The most restores a reduced plan may ask for.
pub const MOST_RESTORES: u32 = 12;
/// The job values a chain may use: 2 prints the second stop's line, 3 stops by the hypercall.
pub const JOBS: [u64; 2] = [2, 3];

impl ChainPlan {
    /// Whether the plan is one a chain session may run: exactly ten controls and two of another seed, and one of the allowed
    /// job values. A reduced plan (tests only) may be smaller but not empty, and never more than twelve.
    pub fn check(&self) -> Result<(), String> {
        let restores = self
            .control_restores
            .saturating_add(self.other_seed_restores);
        if self.allow_reduced {
            if restores == 0 || restores > MOST_RESTORES {
                return Err(format!(
                    "a reduced chain runs one to {MOST_RESTORES} restores of c2"
                ));
            }
        } else if self.control_restores != CONTROL_RESTORES
            || self.other_seed_restores != OTHER_SEED_RESTORES
        {
            return Err(format!(
                "a chain runs {CONTROL_RESTORES} control restores and {OTHER_SEED_RESTORES} of another seed"
            ));
        }
        if !JOBS.contains(&self.job) {
            return Err("the job is 2 or 3".to_string());
        }
        Ok(())
    }
}

/// The literal order of the restores of c2: every control first, then every branch restore. Ten and two give
/// `CCCCCCCCCCSS`.
pub fn chain_order(control: u32, other: u32) -> String {
    "C".repeat(control as usize) + &"S".repeat(other as usize)
}

/// What a chain session saw.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainSummary {
    pub prepare: Result<PrepareSummary, String>,
    /// The slice: the name of its run, or the row of the END-code table that ended it.
    pub chain: Result<String, String>,
    pub control: Group,
    pub other_seed: Group,
    /// How the session ended: `DONE`, or an `END:` code.
    pub end: String,
    pub names: Vec<String>,
}

impl ChainSummary {
    pub fn to_json(&self) -> String {
        let prepare = match &self.prepare {
            Ok(p) => json!({"ok": true, "stamp": p.stamp, "checkpoint_sha256": p.checkpoint_sha256,
                "restored_pointer": p.restored_pointer, "seconds": p.seconds}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        let chain = match &self.chain {
            Ok(name) => json!({"ok": true, "name": name}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        json!({
            "prepare": prepare,
            "chain": chain,
            "control": self.control.json(true),
            "other_seed": self.other_seed.json(false),
            "end": self.end,
            "names": self.names,
        })
        .to_string()
    }

    /// Whether the prepare and the slice worked, no restore met an infrastructure error, and the session ran to its end.
    pub fn clean(&self) -> bool {
        self.prepare.is_ok()
            && self.chain.is_ok()
            && self.end == "DONE"
            && self.control.errors.is_empty()
            && self.other_seed.errors.is_empty()
    }
}

fn summary(steps: &Steps, ended: Ended, chain: Result<String, String>, end: &str) -> ChainSummary {
    steps.driver("END", "row", "-", "-", end);
    ChainSummary {
        prepare: ended.prepare,
        chain,
        control: ended.control,
        other_seed: ended.other_seed,
        end: end.to_string(),
        names: ended.names,
    }
}

fn sizes_object(s: &FileSizes) -> Value {
    json!({"boot": s.boot, "kern": s.kern, "meta": s.meta})
}

/// The record of the slice: both checkpoints, c2's keys and pointer, the file sizes (recorded, only `boot` and `memsize`
/// are gates), the cap line and the job.
fn chain_record(session: &Session, plan: &ChainPlan, chained: &Chained) -> Value {
    let k = &chained.c2.keys;
    json!({
        "name": chained.name.as_str(),
        "job": plan.job,
        "c1_sha256": chained.c1_hashes,
        "c2_sha256": chained.c2.hashes,
        "c2_keys": {"stop_seq": k.stop_seq, "branch_count": k.branch_count, "vtime_ns": k.vtime_ns,
            "probe_id": k.probe_id, "probe_arg0": k.probe_arg0, "vcpu_id": k.vcpu_id},
        "c2_restored_pointer": format!("{:#x}", chained.c2.rip),
        "c1_sizes": sizes_object(&chained.c1_sizes),
        "c2_sizes": sizes_object(&chained.c2_sizes),
        "cap_line": format!(
            "slice_cap_s={} second_stop_s={}",
            session.chain.cap.as_secs(),
            session.chain.second_stop.as_secs()
        ),
        "seconds": chained.elapsed.as_secs_f64(),
    })
}

/// The code a fault of a restore of c2 ends the session with: a changed c2 is its own code.
fn restore_end_code(e: &InfraError) -> Option<&'static str> {
    match e.kind {
        InfraKind::CheckpointChanged => Some(ChainEnd::C2Changed.code()),
        _ => end_code(e),
    }
}

/// Runs the plan. The session should be one that allows a single prepare and keeps everything; the driver binary makes it
/// so. A chained session is made here, so one budget of two saves belongs to this run and no other.
pub fn run_chain_session(session: &Session, plan: &ChainPlan) -> ChainSummary {
    if plan.check().is_err() {
        // A plan the chain design does not allow starts nothing and writes nothing.
        return ChainSummary {
            prepare: Err("not started: the plan is not allowed".to_string()),
            chain: Err("not run".to_string()),
            control: Group::default(),
            other_seed: Group::default(),
            end: "END:PLAN".to_string(),
            names: Vec::new(),
        };
    }
    if let Err(e) = session.check_access() {
        // Before the records directory or the steps log is made: a refused session leaves nothing.
        return ChainSummary {
            prepare: Err(e.to_string()),
            chain: Err("not run".to_string()),
            control: Group::default(),
            other_seed: Group::default(),
            end: crate::driver::refusal_end(&e).to_string(),
            names: Vec::new(),
        };
    }
    let dir = records_dir(session);
    let _ = std::fs::create_dir_all(&dir);
    let steps = Arc::new(Steps::new(&steps_log(&dir), session.layout.root()));
    let log: Arc<dyn SpawnLog> = steps.clone();
    let session = session
        .with_chain_saves()
        .with_trial_cap(TRIAL_CAP.min(session.timings().trial_cap))
        .with_spawn_log(log);
    if let Some(probe) = plan.probe {
        if !start_allowed(plan.deadline, Duration::from_secs(35)) {
            return not_started(
                &steps,
                "END:WCAP",
                "not started: the session's time is used",
            );
        }
        let (pass, detail) = probe_row(&probe());
        steps.driver("PROBE", "row", "-", "-", &detail);
        if !pass {
            return not_started(&steps, "END:PROBE", "not started: the machine check failed");
        }
    }
    if !start_allowed(plan.deadline, plan.prepare_worst) {
        return not_started(
            &steps,
            ChainEnd::StartRule.code(),
            "not started: the session's time is used",
        );
    }
    let inputs = Inputs::new(plan.seed, plan.job);
    steps.driver("PREPARE", "start", "-", "-", "-");
    let prepared = match session.prepare(inputs) {
        Ok(p) => p,
        Err(e) => {
            steps.driver(
                "PREPARE",
                "done",
                "-",
                "-",
                &format!("error={}", error_text(&e.to_string())),
            );
            let end = match e.kind {
                InfraKind::SecondPrepare => ChainEnd::ThirdSave.code(),
                InfraKind::VmmNotLoaded => "END:VMM-CHANGED",
                _ => end_code(&e).unwrap_or("END:PREPARE"),
            };
            return summary(
                &steps,
                Ended::early(&e.to_string()),
                Err("not run".into()),
                end,
            );
        }
    };
    steps.driver(
        "PREPARE",
        "done",
        "-",
        "-",
        &format!(
            "name={} stamp={}",
            prepared.name.as_str(),
            prepared.stamp.as_str()
        ),
    );
    write_record(&dir, "prepare", &prepare_record(&prepared));
    let mut ended = Ended {
        prepare: Ok(PrepareSummary {
            stamp: prepared.stamp.as_str().to_string(),
            checkpoint_sha256: prepared.record.hashes.to_vec(),
            restored_pointer: format!("{:#x}", prepared.record.rip),
            seconds: prepared.elapsed.as_secs_f64(),
        }),
        control: Group::default(),
        other_seed: Group::default(),
        names: Vec::new(),
    };
    let (word, stop) = match rdrand_in_prepare(&prepared) {
        Some(false) => ("none", false),
        Some(true) => ("warning", !plan.rdrand_accepted),
        None => ("unreadable", !plan.rdrand_accepted),
    };
    let flag = if plan.rdrand_accepted { "yes" } else { "no" };
    steps.driver(
        "GR",
        "row",
        "-",
        "-",
        &format!("rdrand_p={word} flag={flag}"),
    );
    if stop {
        return summary(&steps, ended, Err("not run".into()), "END:RDRAND");
    }
    if !start_allowed(plan.deadline, plan.slice_worst) {
        return summary(
            &steps,
            ended,
            Err("not run".into()),
            ChainEnd::StartRule.code(),
        );
    }
    steps.driver("SLICE", "start", "-", "-", "-");
    let chained = match session.chain_slice(&prepared, inputs) {
        Ok(c) => c,
        Err(e) => {
            let reason = e.end.label().unwrap_or("none");
            steps.driver(
                "SLICE",
                "done",
                "-",
                "-",
                &format!("error={}", error_text(reason)),
            );
            write_record(
                &dir,
                "chain",
                &json!({"ok": false, "end": e.end.code(), "label": e.end.label(), "job": plan.job}),
            );
            return summary(&steps, ended, Err(reason.to_string()), e.end.code());
        }
    };
    steps.driver(
        "SLICE",
        "done",
        "-",
        "-",
        &format!("name={}", chained.name.as_str()),
    );
    write_record(&dir, "chain", &chain_record(&session, plan, &chained));
    let end = run_c2_restores(
        &session, plan, &prepared, &chained, &steps, &dir, &mut ended,
    );
    summary(&steps, ended, Ok(chained.name.as_str().to_string()), end)
}

fn not_started(steps: &Steps, end: &'static str, why: &str) -> ChainSummary {
    summary(steps, Ended::early(why), Err("not run".into()), end)
}

fn run_c2_restores(
    session: &Session,
    plan: &ChainPlan,
    prepared: &Prepared,
    chained: &Chained,
    steps: &Steps,
    dir: &std::path::Path,
    ended: &mut Ended,
) -> &'static str {
    let base = chained.as_base(prepared);
    for (index, group) in chain_order(plan.control_restores, plan.other_seed_restores)
        .chars()
        .enumerate()
    {
        if !start_allowed(plan.deadline, plan.run_worst) {
            return ChainEnd::StartRule.code();
        }
        let reference = format!("{group}{}", index + 1);
        // c2 (and, when asked, c1) are read again before each restore of c2.
        if let Err(end) = plan.checks.before_c2_restore(&prepared.record, &chained.c2) {
            let reason = end.label().unwrap_or("c1 changed");
            steps.driver(
                "TRIAL",
                "done",
                &reference,
                "-",
                &format!("error={}", error_text(reason)),
            );
            return end.code();
        }
        let slot = Slot {
            group,
            reference,
            // The slice is the first run after the prepare, so the restores of c2 follow it.
            position: index + 2,
            ordinal: u32::try_from(index + 1).unwrap_or(u32::MAX),
            arm_seed: seed_for_chain(plan, group),
            end_of: restore_end_code,
            first_run: FIRST_RESTORE_RUN,
            inputs: base.inputs.with_seed(seed_for_chain(plan, group)),
        };
        let (is_counted, stop) = restore_one(session, &base, &slot, steps, dir, ended);
        if let Some(code) = stop {
            return code;
        }
        if index == 0 && !is_counted {
            return "END:FIRST-NOT-OK";
        }
    }
    "DONE"
}

fn seed_for_chain(plan: &ChainPlan, group: char) -> u64 {
    if group == 'C' {
        plan.seed
    } else {
        plan.seed.wrapping_add(OTHER_SEED_STEP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::start_allowed_at;

    const T0_PREFIX_S: u64 = 120 + 35;
    /// The start bound: T0 + the cap + 300 (the cap is 2,015 s).
    const START_BOUND_S: u64 = 2_015 + 300;

    /// Whether a run of `worst` may start `at` seconds after T0, with that start bound.
    fn may_start(t0: Instant, at: u64, worst: Duration) -> bool {
        start_allowed_at(
            t0 + Duration::from_secs(at),
            Some(t0 + Duration::from_secs(START_BOUND_S)),
            worst,
        )
    }

    #[test]
    fn the_slice_is_sized_at_575_seconds_as_the_design_states() {
        assert_eq!(SLICE_WORST, Duration::from_secs(575));
        assert_eq!(
            SLICE_WORST,
            Duration::from_secs(275 + 300),
            "the slice's worst and the prelude before its start"
        );
    }

    #[test]
    fn the_twelfth_restore_may_start_at_2220_seconds_and_not_a_second_later() {
        // The prefix: the machine check and the probe (155 s) and the prepare, then the slice, then eleven restores.
        let prefix = T0_PREFIX_S + PREPARE_WORST.as_secs();
        assert_eq!(prefix, 600);
        let twelfth = prefix + SLICE_WORST.as_secs() + 11 * RUN_WORST.as_secs();
        assert_eq!(twelfth, 2_220, "no spare at a 2,015 s cap");
        let t0 = Instant::now();
        assert!(may_start(t0, twelfth, RUN_WORST));
        assert!(!may_start(t0, twelfth + 1, RUN_WORST));
        // The eleventh has a restore to spare, and a thirteenth would not start.
        assert!(may_start(t0, twelfth - RUN_WORST.as_secs(), RUN_WORST));
        assert!(!may_start(t0, twelfth + RUN_WORST.as_secs(), RUN_WORST));
    }

    #[test]
    fn the_slice_may_start_while_575_seconds_fit_before_the_bound() {
        let t0 = Instant::now();
        let last = START_BOUND_S - SLICE_WORST.as_secs();
        assert_eq!(last, 1_740);
        assert!(may_start(t0, last, SLICE_WORST));
        assert!(!may_start(t0, last + 1, SLICE_WORST));
    }

    #[test]
    fn a_restore_that_finds_c2_changed_ends_with_the_changed_c2_code_and_others_keep_theirs() {
        // Reached only when c2 changes between the driver's own check and the restore's; the mapping is the table's row.
        let changed = InfraError::bare(InfraKind::CheckpointChanged);
        assert_eq!(restore_end_code(&changed), Some("END:C2-CHANGED"));
        assert_eq!(
            restore_end_code(&InfraError::bare(InfraKind::InputFiles)),
            Some("END:FWCFG-MISMATCH")
        );
        assert_eq!(
            restore_end_code(&InfraError::bare(InfraKind::NoConnect)),
            None
        );
    }
}
