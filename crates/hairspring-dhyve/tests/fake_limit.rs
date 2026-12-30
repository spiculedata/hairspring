//! A limit counted from the checkpoint, against the fake VM programs: the prepare gets no limit, every trial gets the
//! checkpoint's count plus the budget, a count past 2^32 is carried whole, and a log that names another number is not the
//! program using its budget. Counted from power-on, nothing here changes.
mod common;
use common::{quick, Rig};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::session::Session;
use hairspring_dhyve::shape::VmShape;
use hairspring_dhyve::user_judge::judge_user_trial;
use hairspring_engine::verdict::Verdict;
use std::time::Duration;

const INPUTS: Inputs = Inputs::new(7, 1);
const BUDGET: u64 = 4_000_000_000;
const AT_6_BILLION: u64 = 6_000_000_000;
const AT_20_BILLION: u64 = 20_000_000_000;
const BUDGET_USED: &str = "the program used its instruction budget";

fn from_checkpoint(rig: &Rig) -> Session {
    rig.session()
        .with_shape(VmShape::default().limited_from_checkpoint())
}

/// The value of the limit option in each start the fake saw, in order, `None` for a start that had none.
fn limits(rig: &Rig) -> Vec<Option<u64>> {
    rig.start_words()
        .iter()
        .map(|words| {
            words
                .iter()
                .find_map(|w| w.strip_prefix("deterministic.max_branches="))
                .map(|v| v.parse().unwrap())
        })
        .collect()
}

fn judged(session: &Session, rig: &Rig, prepare: &str, restore: &str) -> Result<Verdict, String> {
    rig.modes(&[prepare, restore]);
    let prepared = session.prepare(INPUTS).map_err(|e| e.to_string())?;
    let run = session
        .restore_trial(&prepared, 0, INPUTS)
        .map_err(|e| e.to_string())?;
    judge_user_trial(&run, 1)
        .map(|j| j.verdict)
        .map_err(|e| e.to_string())
}

#[test]
fn from_the_checkpoint_the_prepare_has_no_limit_and_a_trial_has_the_count_plus_the_budget() {
    for (count, tag) in [(AT_6_BILLION, "fl-6"), (AT_20_BILLION, "fl-20")] {
        let rig = Rig::new(tag);
        let verdict = judged(
            &from_checkpoint(&rig),
            &rig,
            &format!("user count={count}"),
            "limit_log",
        );
        assert_eq!(
            verdict,
            Ok(Verdict::Inconclusive(BUDGET_USED.into())),
            "a looping program ends as using its budget, at the limit the VM was given"
        );
        assert_eq!(limits(&rig), vec![None, Some(count + BUDGET)], "{count}");
    }
}

#[test]
fn a_checkpoint_past_2_to_the_32_is_kept_whole_in_the_record() {
    let rig = Rig::new("fl-record");
    rig.modes(&[&format!("user count={AT_20_BILLION}")]);
    let prepared = from_checkpoint(&rig).prepare(INPUTS).unwrap();
    assert_eq!(prepared.record.keys.branch_count, AT_20_BILLION);
}

#[test]
fn from_the_checkpoint_a_log_that_names_another_number_is_not_the_budget_used() {
    let rig = Rig::new("fl-off");
    let verdict = judged(
        &from_checkpoint(&rig),
        &rig,
        &format!("user count={AT_20_BILLION}"),
        "limit_log armed_off",
    );
    let error = verdict.unwrap_err();
    assert!(!error.is_empty());
    assert_ne!(error, BUDGET_USED);
}

#[test]
fn from_power_on_the_limit_is_the_budget_for_the_prepare_and_the_trial_whatever_the_count() {
    let rig = Rig::new("fl-power-on");
    let session = rig.session();
    let verdict = judged(&session, &rig, "user", "limit_log");
    assert_eq!(verdict, Ok(Verdict::Inconclusive(BUDGET_USED.into())));
    assert_eq!(limits(&rig), vec![Some(BUDGET), Some(BUDGET)]);
}

#[test]
fn a_start_that_never_gets_ready_counted_from_the_checkpoint_ends_at_the_time_limit_with_its_vm_removed(
) {
    let rig = Rig::new("fl-noready");
    let session = rig
        .session_with(Timings {
            prepare_cap: Duration::from_millis(900),
            ..quick()
        })
        .with_shape(VmShape::default().limited_from_checkpoint());
    rig.modes(&["no_ready"]);
    let err = session.prepare(INPUTS).unwrap_err();
    assert!(
        matches!(err.kind, InfraKind::PrepareTimeout | InfraKind::NoReady),
        "{err}"
    );
    assert!(rig.vms().is_empty(), "the VM was destroyed");
    assert!(rig.left("sock").is_empty(), "a socket is left");
    assert_eq!(limits(&rig), vec![None]);
}
