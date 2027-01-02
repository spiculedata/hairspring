//! What a run on the dhyve backend stores of each trial, against the fake VM programs.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS};
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, RunRequest};
use hairspring_engine::config::Budget;
use hairspring_engine::kept_output::INCOMPLETE_NOTE;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use serde_json::Value;

const EVENTS: [&str; 6] = [
    "O seed {seed} says hello",
    "E a warning",
    r#"E HAIRSPRING_EVENT {"v":1,"kind":"hello","sdk":"c","sdk_version":"0.1.0","proc":"p1","catalog_hash":"x","signal_handlers":false}"#,
    r#"E HAIRSPRING_EVENT {"v":1,"kind":"catalog","proc":"p1","id":"a.id","type":"always","must_hit":true}"#,
    r#"E HAIRSPRING_EVENT {"v":1,"kind":"assert","proc":"p1","id":"a.id","hits":3,"trues":3,"falses":0,"first_false":null,"first_true":null}"#,
    r#"E HAIRSPRING_EVENT {"v":1,"kind":"end","proc":"p1","reason":"exit","status":0,"sites":1,"evals":1,"dropped":0,"threads":0}"#,
];

fn sweep(rig: &Rig, trials: u64) -> RunOutcome {
    let request = RunRequest {
        mode: RunMode::Sweep,
        ..RunRequest::new("demo", 100)
    };
    let budget = Budget {
        max_trials: trials,
        ..Budget::default()
    };
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .run(&user_spec(rig, AMPLE_SECS), &request, budget, &mut |_| true)
        .unwrap()
}

fn output(row: &TrialReport) -> Value {
    serde_json::from_str(row.output.as_ref().expect("output is kept")).unwrap()
}

#[test]
fn each_seed_keeps_its_own_output_exit_and_properties() {
    let rig = Rig::new("tr-output");
    rig.modes(&["user", "", "exit=3", "signal=11"]);
    rig.events(&EVENTS);
    let out = sweep(&rig, 3);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let exits: Vec<_> = out
        .trial_log
        .iter()
        .map(|t| (t.verdict, t.exit_code, t.signal))
        .collect();
    assert_eq!(
        exits,
        [
            (ReportedVerdict::Pass, Some(0), None),
            (ReportedVerdict::Violation, Some(3), None),
            (ReportedVerdict::Violation, None, Some(11)),
        ]
    );
    for (row, seed) in out.trial_log.iter().zip(100..) {
        let v = output(row);
        assert_eq!(v["stdout"], format!("seed {seed} says hello\n"));
        assert_eq!(v["stderr"], "a warning\n");
        assert!(row.detail.as_ref().unwrap().contains("a.id"));
    }
    assert!(out.properties.is_empty(), "in no rate, as shipped");
}

#[test]
fn a_seed_with_no_exit_report_keeps_what_it_printed() {
    let rig = Rig::new("tr-noexit");
    rig.modes(&["user", "no_exit", ""]);
    rig.events(&["O the last words"]);
    let out = sweep(&rig, 2);
    let row = &out.trial_log[0];
    assert_eq!(row.verdict, ReportedVerdict::Infra);
    assert_eq!((row.exit_code, row.signal), (None, None));
    let v = output(row);
    assert_eq!(
        v["stdout"],
        format!("the last words\n{INCOMPLETE_NOTE}\n"),
        "it may have written more"
    );
    assert_eq!(v["incomplete"], true);
}
