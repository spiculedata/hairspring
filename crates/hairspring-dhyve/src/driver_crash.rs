//! The crash-point driver (experimental): one prepare (P), three slices that each restore c1, run to the guest's second stop
//! and are checkpointed there into a directory of their own (c(p1), c(p2), c(p3)), then six restores of those checkpoints in
//! the plan's fixed literal order (`123123`: the digit is the point whose checkpoint is restored), each given the point as
//! its fw_cfg `trigger`. It is a sibling of the chain driver and shares its backend functions, its start rule and its
//! records; the chain driver and its plan are not changed by it.
//!
//! Run numbers under the stamp: P is 1, slice `k` is `k + 1` (2 to 4), the restores are 5 to 10. A save the allow-list
//! refuses in a slice ends the session `END:REPREPARE`; a command it refuses in a restore ends `END:ARGV-REFUSED`.
use crate::chain::Chained;
use crate::chain_end::{ChainChecks, ChainEnd, EndMode};
use crate::driver::{
    end_code, prepare_record, probe_row, rdrand_in_prepare, records_dir, restore_into,
    start_allowed, steps_log, write_new_record, write_record, Group, PrepareSummary, Slot,
    TRIAL_CAP,
};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::layout::POINTS;
use crate::prepare::Prepared;
use crate::session::Session;
use crate::spawn::SpawnLog;
use crate::steps::{error_text, Steps};
use hairspring_engine::probe::ProbeReport;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The point of each restore, in order: slots 1 to 6.
pub const CRASH_LITERAL: &str = "123123";
/// The slices of the plan, one for each point.
pub const CRASH_SLICES: u32 = 3;
/// The job value the guest is given in every run of a crash-point session.
pub const CRASH_JOB: u64 = 2;
/// The restores' first run number: the prepare is run 1 and the three slices are runs 2 to 4.
pub const FIRST_RECOVERY_RUN: u32 = 4;
/// The wall-clock cap of the session and the start bound that follows from it (the cap and 300 s).
pub const WCAP_S: u64 = 2_595;
pub const START_BOUND_S: u64 = WCAP_S + 300;

/// What the start rule allows for a prepare, for a slice (charged in full before each of the three) and for a restore.
const PREPARE_WORST: Duration = Duration::from_secs(445);
const SLICE_WORST: Duration = Duration::from_secs(575);
const RUN_WORST: Duration = Duration::from_secs(95);

/// What to run.
#[derive(Debug, Clone)]
pub struct CrashPlan {
    pub seed: u64,
    /// The job value, which is 2 and no other.
    pub job: u64,
    /// The slices, which are three and no other number.
    pub slices: u32,
    /// The point of each restore; only `CRASH_LITERAL` is a plan.
    pub literal: String,
    /// A run starts only if it can end by this time.
    pub deadline: Option<Instant>,
    pub rdrand_accepted: bool,
    pub probe: Option<fn() -> ProbeReport>,
    pub prepare_worst: Duration,
    pub slice_worst: Duration,
    pub run_worst: Duration,
    /// Whether c1 is read again before each restore (on by default).
    pub checks: ChainChecks,
}

impl CrashPlan {
    /// The one plan: three slices, the literal `123123`, job 2.
    pub fn new(seed: u64) -> CrashPlan {
        CrashPlan {
            seed,
            job: CRASH_JOB,
            slices: CRASH_SLICES,
            literal: CRASH_LITERAL.to_string(),
            deadline: None,
            rdrand_accepted: false,
            probe: None,
            prepare_worst: PREPARE_WORST,
            slice_worst: SLICE_WORST,
            run_worst: RUN_WORST,
            checks: ChainChecks::default(),
        }
    }

    /// Whether the plan is the one a crash-point session may run. Anything else starts nothing and writes nothing.
    pub fn check(&self) -> Result<(), String> {
        if self.slices != CRASH_SLICES {
            return Err(format!("a crash-point plan has {CRASH_SLICES} slices"));
        }
        if self.literal != CRASH_LITERAL {
            return Err(format!(
                "a crash-point plan restores in the order {CRASH_LITERAL}"
            ));
        }
        if self.job != CRASH_JOB {
            return Err(format!("the job is {CRASH_JOB}"));
        }
        Ok(())
    }
}

/// What a crash-point session saw.
#[derive(Debug, Clone, PartialEq)]
pub struct CrashSummary {
    pub prepare: Result<PrepareSummary, String>,
    /// Each slice that ran: the name of its run, or the label (or code) of the row that ended it.
    pub slices: Vec<Result<String, String>>,
    /// The restores of each point's checkpoint, one group for each point.
    pub points: Vec<Group>,
    /// How the session ended: `DONE`, or an `END:` code.
    pub end: String,
    pub names: Vec<String>,
    /// Per-slice records that could not be written because one was already there (left as it was); any makes the session
    /// not clean.
    pub record_errors: Vec<String>,
}

impl CrashSummary {
    pub fn to_json(&self) -> String {
        let prepare = match &self.prepare {
            Ok(p) => json!({"ok": true, "stamp": p.stamp, "checkpoint_sha256": p.checkpoint_sha256,
                "restored_pointer": p.restored_pointer, "seconds": p.seconds}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        let slices: Vec<Value> = self
            .slices
            .iter()
            .map(|s| match s {
                Ok(name) => json!({"ok": true, "name": name}),
                Err(e) => json!({"ok": false, "error": e}),
            })
            .collect();
        let points: Vec<Value> = self.points.iter().map(|g| g.json(false)).collect();
        json!({
            "prepare": prepare,
            "slices": slices,
            "points": points,
            "end": self.end,
            "names": self.names,
            "record_errors": self.record_errors,
        })
        .to_string()
    }

    /// Whether the prepare and every slice worked, no restore met an infrastructure error, and the session ran to its end.
    /// A restore that only read as a stop that failed (an exit 7 the guest reports) is not an infrastructure error; one
    /// that met an error with no `END:` code of its own, after the first, makes this false, so the driver's status is 1.
    pub fn clean(&self) -> bool {
        self.prepare.is_ok()
            && self.slices.len() == CRASH_SLICES as usize
            && self.slices.iter().all(Result::is_ok)
            && self.end == "DONE"
            && self.points.iter().all(|g| g.errors.is_empty())
            && self.record_errors.is_empty()
    }
}

/// What the session has seen so far.
struct Seen {
    prepare: Result<PrepareSummary, String>,
    slices: Vec<Result<String, String>>,
    points: Vec<Group>,
    names: Vec<String>,
    record_errors: Vec<String>,
}

impl Seen {
    fn early(why: &str) -> Seen {
        Seen {
            prepare: Err(why.to_string()),
            slices: Vec::new(),
            points: vec![Group::default(); usize::from(POINTS)],
            names: Vec::new(),
            record_errors: Vec::new(),
        }
    }
}

fn summary(steps: &Steps, seen: Seen, end: &str) -> CrashSummary {
    steps.driver("END", "row", "-", "-", end);
    CrashSummary {
        prepare: seen.prepare,
        slices: seen.slices,
        points: seen.points,
        end: end.to_string(),
        names: seen.names,
        record_errors: seen.record_errors,
    }
}

/// The code a fault of a restore of c(pk) ends the session with: a changed c(pk) is its own code.
pub fn restore_end_code(e: &InfraError) -> Option<&'static str> {
    match e.kind {
        InfraKind::CheckpointChanged => Some(ChainEnd::C2Changed.code_in(EndMode::Crash)),
        _ => end_code(e),
    }
}

fn slice_record(plan: &CrashPlan, point: u8, chained: &Chained) -> Value {
    let k = &chained.c2.keys;
    json!({
        "name": chained.name.as_str(),
        "point": point,
        "job": plan.job,
        "trigger": point,
        "c1_sha256": chained.c1_hashes,
        "cp_sha256": chained.c2.hashes,
        "cp_keys": {"stop_seq": k.stop_seq, "branch_count": k.branch_count, "vtime_ns": k.vtime_ns,
            "probe_id": k.probe_id, "probe_arg0": k.probe_arg0, "vcpu_id": k.vcpu_id},
        "cp_restored_pointer": format!("{:#x}", chained.c2.rip),
        "c1_sizes": sizes(&chained.c1_sizes),
        "cp_sizes": sizes(&chained.c2_sizes),
        "seconds": chained.elapsed.as_secs_f64(),
    })
}

fn sizes(s: &crate::chain::FileSizes) -> Value {
    json!({"boot": s.boot, "kern": s.kern, "meta": s.meta})
}

/// Runs the plan. The session is made a crash-point one here, so one budget of four saves and ten starts belongs to this run
/// and no other. A plan that is not the one plan starts nothing and writes nothing (`END:PLAN`).
pub fn run_crash_session(session: &Session, plan: &CrashPlan) -> CrashSummary {
    if plan.check().is_err() {
        return CrashSummary {
            prepare: Err("not started: the plan is not allowed".to_string()),
            slices: Vec::new(),
            points: vec![Group::default(); usize::from(POINTS)],
            end: "END:PLAN".to_string(),
            names: Vec::new(),
            record_errors: Vec::new(),
        };
    }
    if let Err(e) = session.check_access() {
        // Before the records directory or the steps log is made: a refused session leaves nothing.
        return CrashSummary {
            prepare: Err(e.to_string()),
            slices: Vec::new(),
            points: vec![Group::default(); usize::from(POINTS)],
            end: crate::driver::refusal_end(&e).to_string(),
            names: Vec::new(),
            record_errors: Vec::new(),
        };
    }
    let dir = records_dir(session);
    let _ = std::fs::create_dir_all(&dir);
    let steps = Arc::new(Steps::new(&steps_log(&dir), session.layout.root()));
    let log: Arc<dyn SpawnLog> = steps.clone();
    let session = session
        .with_crash_saves()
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
            return summary(&steps, Seen::early(&e.to_string()), end);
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
    let mut seen = Seen {
        prepare: Ok(PrepareSummary {
            stamp: prepared.stamp.as_str().to_string(),
            checkpoint_sha256: prepared.record.hashes.to_vec(),
            restored_pointer: format!("{:#x}", prepared.record.rip),
            seconds: prepared.elapsed.as_secs_f64(),
        }),
        slices: Vec::new(),
        points: vec![Group::default(); usize::from(POINTS)],
        names: Vec::new(),
        record_errors: Vec::new(),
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
        return summary(&steps, seen, "END:RDRAND");
    }
    let mut chained: Vec<Chained> = Vec::new();
    for point in 1..=POINTS {
        match run_slice(
            &session,
            plan,
            &prepared,
            point,
            &steps,
            &dir,
            &mut seen.record_errors,
        ) {
            Ok(done) => {
                seen.slices.push(Ok(done.name.as_str().to_string()));
                chained.push(done);
            }
            Err((code, reason)) => {
                seen.slices.push(Err(reason));
                return summary(&steps, seen, code);
            }
        }
    }
    let end = run_recoveries(&session, plan, &prepared, &chained, &steps, &dir, &mut seen);
    summary(&steps, seen, end)
}

fn not_started(steps: &Steps, end: &'static str, why: &str) -> CrashSummary {
    summary(steps, Seen::early(why), end)
}

/// One slice: its start rule (575 s charged in full before each), its run and its record. The error is the END code and the
/// reason that ended the session.
fn run_slice(
    session: &Session,
    plan: &CrashPlan,
    prepared: &Prepared,
    point: u8,
    steps: &Steps,
    dir: &std::path::Path,
    record_errors: &mut Vec<String>,
) -> Result<Chained, (&'static str, String)> {
    if !start_allowed(plan.deadline, plan.slice_worst) {
        return Err((
            ChainEnd::StartRule.code(),
            "not run: the session's time is used".to_string(),
        ));
    }
    let record_name = format!("chain-p{point}");
    steps.driver("SLICE", "start", "-", "-", &format!("k={point}"));
    let inputs = Inputs::new(plan.seed, plan.job).with_trigger(u64::from(point));
    match session.crash_slice(prepared, inputs, point) {
        Ok(chained) => {
            steps.driver(
                "SLICE",
                "done",
                "-",
                "-",
                &format!("k={point} name={}", chained.name.as_str()),
            );
            note_record(
                steps,
                record_errors,
                &record_name,
                write_new_record(dir, &record_name, &slice_record(plan, point, &chained)),
            );
            Ok(chained)
        }
        Err(e) => {
            let reason = e
                .end
                .label_in(EndMode::Crash, point)
                .unwrap_or_else(|| "none".to_string());
            steps.driver(
                "SLICE",
                "done",
                "-",
                "-",
                &format!("k={point} error={}", error_text(&reason)),
            );
            let record = json!({"ok": false, "point": point, "end": e.end.code_in(EndMode::Crash),
                "label": e.end.label_in(EndMode::Crash, point), "job": plan.job});
            note_record(
                steps,
                record_errors,
                &record_name,
                write_new_record(dir, &record_name, &record),
            );
            Err((e.end.code_in(EndMode::Crash), reason))
        }
    }
}

/// A record that could not be written (one is already there) is said in the steps log and kept in the summary, which then is
/// not clean; the record that was there stays as it was.
fn note_record(steps: &Steps, errors: &mut Vec<String>, name: &str, written: std::io::Result<()>) {
    if let Err(e) = written {
        errors.push(format!("{name}: {}", error_text(&e.to_string())));
        steps.driver(
            "RECORD",
            "done",
            name,
            "-",
            &format!("error={}", error_text(&e.to_string())),
        );
    }
}

fn run_recoveries(
    session: &Session,
    plan: &CrashPlan,
    prepared: &Prepared,
    chained: &[Chained],
    steps: &Steps,
    dir: &std::path::Path,
    seen: &mut Seen,
) -> &'static str {
    let bases: Vec<Prepared> = chained.iter().map(|c| c.as_base(prepared)).collect();
    let records: Vec<&crate::checkpoint::CheckpointRecord> =
        chained.iter().map(|c| &c.c2).collect();
    for (index, digit) in plan.literal.chars().enumerate() {
        let Some(point) = digit
            .to_digit(10)
            .and_then(|d| usize::try_from(d).ok())
            .filter(|p| (1..=usize::from(POINTS)).contains(p))
        else {
            return "END:PLAN";
        };
        if !start_allowed(plan.deadline, plan.run_worst) {
            return ChainEnd::StartRule.code();
        }
        let reference = format!("p{point}r{}", index + 1);
        // Every checkpoint (c1 when asked, and all three c(pk)) is read again before each restore.
        if let Err((end, changed)) =
            plan.checks
                .before_point_restore(&prepared.record, &records, point - 1)
        {
            let reason = end
                .label_in(EndMode::Crash, changed)
                .unwrap_or_else(|| "c1 changed".to_string());
            steps.driver(
                "TRIAL",
                "done",
                &reference,
                "-",
                &format!("error={}", error_text(&reason)),
            );
            return end.code_in(EndMode::Crash);
        }
        let base = &bases[point - 1];
        let slot = Slot {
            group: digit,
            reference,
            // The restores follow the prepare and the three slices: run number position + 1 is 5 for the first.
            position: index + FIRST_RECOVERY_RUN as usize,
            ordinal: u32::try_from(index + 1).unwrap_or(u32::MAX),
            arm_seed: plan.seed,
            end_of: restore_end_code,
            first_run: FIRST_RECOVERY_RUN,
            // The point comes from the literal and from nothing a base carries.
            inputs: base
                .inputs
                .with_seed(plan.seed)
                .with_trigger(u64::try_from(point).unwrap_or(0)),
        };
        let done = restore_into(
            session,
            base,
            &slot,
            steps,
            dir,
            &mut seen.names,
            &mut seen.points[point - 1],
        );
        if let Some(code) = done.stop {
            return code;
        }
        if index == 0 && !done.counted && !done.clean_exit_7 {
            return "END:FIRST-NOT-OK";
        }
    }
    "DONE"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::start_allowed_at;

    /// Whether a run of `worst` may start `at` seconds after T0 under a start bound of `bound` seconds.
    fn may_start(t0: Instant, at: u64, bound: u64, worst: Duration) -> bool {
        start_allowed_at(
            t0 + Duration::from_secs(at),
            Some(t0 + Duration::from_secs(bound)),
            worst,
        )
    }

    #[test]
    fn the_start_rule_pins_the_sixth_restore_and_the_third_slice_through_the_rule_itself() {
        let plan = CrashPlan::new(1);
        let t0 = Instant::now();
        // Six restores fit: the prefix (120 + 35 + 445), three slices of 575, then five restores of 95 put the sixth at 2,800.
        let prefix = 120 + 35 + plan.prepare_worst.as_secs();
        let sixth = prefix + 3 * plan.slice_worst.as_secs() + 5 * plan.run_worst.as_secs();
        assert_eq!(sixth, 2_800);
        assert!(may_start(t0, sixth, START_BOUND_S, plan.run_worst));
        assert!(!may_start(t0, sixth + 1, START_BOUND_S, plan.run_worst));
        // 575 s is charged in full before each slice: the third starts at 1,750 and needs a bound of 2,325 (a cap of 2,025).
        let third = prefix + 2 * plan.slice_worst.as_secs();
        assert_eq!(third, 1_750);
        assert!(may_start(t0, third, 2_025 + 300, plan.slice_worst));
        assert!(!may_start(t0, third, 2_024 + 300, plan.slice_worst));
        // And the first slice fits with room, so only the third is the edge of the plan.
        assert!(may_start(t0, prefix, START_BOUND_S, plan.slice_worst));
    }

    #[test]
    fn the_one_plan_is_three_slices_the_literal_and_job_two() {
        let plan = CrashPlan::new(1007);
        assert_eq!(
            (plan.slices, plan.literal.as_str(), plan.job),
            (3, "123123", 2)
        );
        assert!(plan.check().is_ok());
        assert_eq!(plan.prepare_worst, PREPARE_WORST);
    }

    #[test]
    fn a_changed_checkpoint_in_a_restore_has_its_own_code_and_the_other_faults_keep_theirs() {
        let changed = InfraError::bare(InfraKind::CheckpointChanged);
        assert_eq!(restore_end_code(&changed), Some("END:CP-CHANGED"));
        assert_eq!(
            restore_end_code(&InfraError::bare(InfraKind::InputFiles)),
            Some("END:FWCFG-MISMATCH")
        );
        assert_eq!(
            restore_end_code(&InfraError::bare(InfraKind::Refused)),
            Some("END:ARGV-REFUSED")
        );
        assert_eq!(
            restore_end_code(&InfraError::bare(InfraKind::NoConnect)),
            None
        );
    }

    #[test]
    fn the_summary_is_clean_only_when_every_part_of_it_is() {
        let ok = CrashSummary {
            prepare: Ok(PrepareSummary {
                stamp: "s".into(),
                checkpoint_sha256: vec![],
                restored_pointer: "0x0".into(),
                seconds: 0.0,
            }),
            slices: vec![Ok("a".into()), Ok("b".into()), Ok("c".into())],
            points: vec![Group::default(); 3],
            end: "DONE".into(),
            names: vec![],
            record_errors: vec![],
        };
        assert!(ok.clean());
        let two_slices = CrashSummary {
            slices: vec![Ok("a".into()), Ok("b".into())],
            ..ok.clone()
        };
        let failed_slice = CrashSummary {
            slices: vec![Ok("a".into()), Err("x".into()), Ok("c".into())],
            ..ok.clone()
        };
        let ended = CrashSummary {
            end: "END:FIRST-NOT-OK".into(),
            ..ok.clone()
        };
        let mut points = vec![Group::default(); 3];
        points[2].errors.push("e".into());
        let errored = CrashSummary {
            points,
            ..ok.clone()
        };
        let unrecorded = CrashSummary {
            record_errors: vec!["chain-p1".into()],
            ..ok
        };
        for bad in [two_slices, failed_slice, ended, errored, unrecorded] {
            assert!(!bad.clean());
        }
    }
}
