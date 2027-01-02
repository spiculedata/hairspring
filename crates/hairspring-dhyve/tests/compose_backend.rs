//! Compose projects through the backend against the fake VM programs: what the guest is given, what the run says when the
//! services do not get ready, and what each kind of trial comes out as.
mod common;
use common::{quick, tiny_bounds, Rig, AMPLE_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_core::faults::{FaultKind, Schedule};
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::test_pack::{TestFile, TestPack};
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::ask::{Ask, End, What};
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::branch::{BranchRequest, BranchStep, PointAt};
use hairspring_engine::config::{Budget, TargetKind, TargetSpec};
use hairspring_engine::confirm::{CheckKind, CheckResult, CheckStatus, ConfirmRequest};
use hairspring_engine::kept_faults::{KeptEvents, KeptPlan};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;
use hairspring_props::TrialDigest;
use std::time::{Duration, Instant};

/// What the guest image for Compose projects holds: `init`'s own text and the supervisor's.
const BASE: &[u8] = b"busybox init HS_READY_FILE supervisor HS_SVC_FAIL end";

struct Shop {
    rig: Rig,
    spec: TargetSpec,
}

fn shop_with(name: &str, pack: &TestPack) -> Shop {
    let mut rig = Rig::new(name);
    let (base, file) = (rig.root.join("img/compose"), rig.root.join("shop.hspack"));
    std::fs::write(&base, BASE).unwrap();
    std::fs::write(&file, pack.bytes()).unwrap();
    rig.host.compose_initrd = Some(base);
    rig.modes(&["user img_features=both"]);
    let spec = TargetSpec {
        name: "shop".into(),
        description: String::new(),
        kind: TargetKind::Compose {
            backend: "dhyve".into(),
            pack: file.display().to_string(),
            memory_mib: None,
            branch_limit: None,
            trial_timeout_secs: Some(AMPLE_SECS),
            ready_timeout_secs: None,
            branch_points: false,
            faults: None,
            checks: Default::default(),
        },
        budget: Budget::default(),
    };
    Shop { rig, spec }
}

fn shop(name: &str) -> Shop {
    shop_with(name, &TestPack::shop())
}

impl Shop {
    fn backend(&self) -> DhyveBackend {
        DhyveBackend::with_settings(self.rig.host.clone(), quick(), tiny_bounds())
    }

    fn run_as(&self, backend: &DhyveBackend, request: RunRequest, trials: u64) -> RunOutcome {
        let budget = Budget {
            max_trials: trials,
            ..Budget::default()
        };
        backend
            .run(&self.spec, &request, budget, &mut |_| true)
            .unwrap()
    }

    fn run(&self, trials: u64) -> RunOutcome {
        self.run_as(&self.backend(), RunRequest::new("shop", 100), trials)
    }

    fn error(&self) -> String {
        let out = self.run(1);
        assert_eq!(out.status, RunStatus::Error);
        assert_eq!(out.trials, 0, "no seed was run");
        assert!(out.failure.is_none());
        out.error.unwrap()
    }
}

#[test]
fn a_target_lists_its_services_before_any_run_and_nothing_of_what_they_hold() {
    let pack = TestPack::shop().change_service(0, |db| db.env = vec!["PASSWORD=hunter2".into()]);
    let mut shop = shop_with("cmp-list", &pack);
    let backend = shop.backend();
    let listed = serde_json::to_value(backend.services(&shop.spec)).unwrap();
    assert_eq!(
        listed,
        serde_json::json!([
            {"name": "db", "networks": ["default"], "after": []},
            {"name": "web", "networks": ["default"], "after": [{"service": "db", "until": "healthy"}]},
            {"name": "check", "test": true, "networks": ["default"], "after": [{"service": "web", "until": "healthy"}]}
        ])
    );
    if let TargetKind::Compose { pack, .. } = &mut shop.spec.kind {
        pack.push_str(".gone");
    }
    assert_eq!(backend.services(&shop.spec), None);
}

#[test]
fn a_target_with_a_very_long_network_name_lists_no_services() {
    for (bytes, listed) in [(128, true), (129, false)] {
        let pack = TestPack::shop().network(&"n".repeat(bytes));
        let shop = shop_with(&format!("cmp-net-{bytes}"), &pack);
        let services = shop.backend().services(&shop.spec);
        assert_eq!(services.is_some(), listed, "{bytes}");
    }
}

fn params(out: &RunOutcome) -> std::collections::BTreeMap<String, String> {
    let failure = out.failure.as_ref().unwrap();
    Bundle::decode(&failure.bundle).unwrap().params
}

#[test]
fn the_services_are_saved_once_they_are_ready_and_every_seed_starts_there() {
    let shop = shop("cb-pass");
    shop.rig
        .put_pre_ready(&["HS_SVC 0 db", "HS_SVC_CHECK 0 0", "HS_SVC 1 web"]);
    shop.rig
        .events(&["HS_SVC 2 check", "O2 paid", "O0 log line"]);
    let backend = shop.backend();
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 3);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(out.trials, 3);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let image = shop.rig.user_image();
    assert!(
        image.iter().any(|l| l == "hs/ready: compose\\x0a"),
        "{image:?}"
    );
    assert!(
        image
            .iter()
            .any(|l| l.starts_with("hs/root/images/0/bin/all ")),
        "{image:?}"
    );
    let limits: Vec<String> = shop
        .rig
        .start_words()
        .iter()
        .filter_map(|w| {
            w.iter()
                .find(|w| w.starts_with("deterministic.max_branches="))
                .cloned()
        })
        .collect();
    // The budget is counted from the save, which the fake makes at 395000 branches.
    assert!(
        limits.iter().any(|l| l.ends_with("=4000395000")),
        "{limits:?}"
    );
    let said = backend.notices().join("\n");
    assert!(said.contains("the services start once"), "{said}");
    assert!(shop.rig.left("cpio").is_empty(), "the image is removed");
}

#[test]
fn a_cut_log_beside_the_test_keeps_the_answer_and_the_run_says_whose_it_was() {
    let shop = shop("cb-cut");
    let start = ["HS_SVC 2 check", "HS_EVENT 1 50 start 2 -"];
    shop.rig
        .events(&[&start[..], &["O1 busy", "HS_CUT 1 2000000050"]].concat());
    let backend = shop.backend();
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 2);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let said = "web in 2 of 2 (first seed 100, from 2.000 s of the test on)";
    assert!(
        out.warnings.iter().any(|w| w.contains(said)),
        "{:?}",
        out.warnings
    );
    let kept: serde_json::Value =
        serde_json::from_str(out.trial_log[1].output.as_ref().unwrap()).unwrap();
    assert_eq!(kept["services"][1]["cut_at_ns"], 2_000_000_000u64);
    // The line of an older guest image, which drops the reports too, still costs the answer.
    shop.rig.events(&[&start[..], &["HS_CUT 1"]].concat());
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Unusable);
}

#[test]
fn a_kept_save_is_named_when_its_trials_did_not_come_to_their_end_and_not_when_their_output_was_cut(
) {
    for (name, mode, console, why, is_named) in [
        (
            "cb-kept-limit",
            "user limit_log",
            vec!["HS_SVC 2 check"],
            "branch_limit",
            true,
        ),
        (
            "cb-kept-cut",
            "user",
            vec!["HS_SVC 2 check", "HS_CUT 0"],
            "more output than was kept",
            false,
        ),
        ("cb-kept-unseen", "user", vec![], "was started", true),
    ] {
        let mut shop = shop(name);
        shop.rig.host.keep_saves = 2;
        let module = shop.rig.root.join("vmm.ko");
        std::fs::write(&module, b"module").unwrap();
        shop.rig.ctl(&[&format!("kld_path={}", module.display())]);
        for (name, value) in [
            ("hw.model", "A CPU"),
            ("kern.osrelease", "15.2"),
            ("kern.boottime", "{ sec = 1 }"),
        ] {
            std::fs::write(shop.rig.fake.join(format!("sysctl-{name}")), value).unwrap();
        }
        shop.rig.modes(&["user img_features=both", mode]);
        shop.rig.events(&console);
        let backend = shop.backend();
        let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
        let error = out.error.unwrap_or_default();
        assert!(error.contains(why), "{name}: {error}");
        let dir = shop.rig.host.state_dir.join("kept");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{name}");
        let said = backend.notices();
        let named = said
            .iter()
            .any(|l| l.contains("gave an answer from the kept save"));
        assert_eq!(named, is_named, "{name}: {said:?}");
    }
}

#[test]
fn a_failing_test_is_a_finding_with_every_service_in_its_bundle() {
    let pack = TestPack::shop()
        .with_notices(&["web: `ports` has no effect", "db: `restart` has no effect"]);
    let shop = shop_with("cb-fail", &pack);
    shop.rig.modes(&["user", "user exit=1"]);
    shop.rig.events(&["O0 busy", "O2 order 17 was paid twice"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Failed);
    let message = &out.failure.as_ref().unwrap().message;
    assert_eq!(
        message,
        "service check ended with code 1: \"order 17 was paid twice\""
    );
    let params = params(&out);
    let of = |name: &str| params.get(name).map(String::as_str);
    assert_eq!(of("archive_encoding"), Some("none"));
    assert_eq!(of("service_end.check"), Some("code 1"));
    assert_eq!(of("service_end.db"), Some("still running"));
    assert_eq!(of("service_output.db"), Some("busy"));
    assert_eq!(
        (of("services"), of("test_service")),
        (Some("db,web,check"), Some("check"))
    );
    assert_eq!(of("checkpoint_at"), Some("ready"));
    assert_eq!(of("pack_sha256").map(str::len), Some(64));
    assert_eq!(
        out.warnings,
        ["from packing: web: `ports` has no effect | db: `restart` has no effect"]
    );
}

#[test]
fn a_sweep_tells_findings_from_seeds_that_say_nothing() {
    let shop = shop("cb-sweep");
    shop.rig.events(&["O0 the last row", "HS_SVC_END 0 1"]);
    let sweep = RunRequest::new("shop", 1).with_mode(RunMode::Sweep);
    let out = shop.run_as(&shop.backend(), sweep.clone(), 2);
    let verdicts: Vec<ReportedVerdict> = out.trial_log.iter().map(|t| t.verdict).collect();
    assert_eq!(verdicts, [ReportedVerdict::Violation; 2]);
    assert!(out
        .failure
        .unwrap()
        .message
        .starts_with("service db ended with code 1 while"));
    let kept: serde_json::Value =
        serde_json::from_str(out.trial_log[0].output.as_ref().unwrap()).unwrap();
    assert_eq!(kept["services"][0]["name"], "db");
    assert_eq!(kept["services"][0]["stdout"], "the last row\n");
    assert_eq!(kept["services"].as_array().unwrap().len(), 2);
    assert_eq!(
        kept["ends"][0],
        serde_json::json!({"name": "db", "code": 1})
    );
    shop.rig.reset();
    shop.rig
        .events(&["HS_SVC_OOM 0 guest", "HS_SVC_END 0 137", "HS_OOM"]);
    let out = shop.run_as(&shop.backend(), sweep, 2);
    assert!(out.failure.is_none());
    assert!(out
        .trial_log
        .iter()
        .all(|t| t.verdict == ReportedVerdict::Unusable && t.reason.contains("ran out of memory")));
}

#[test]
fn services_that_do_not_get_ready_are_an_error_that_names_them() {
    let shop = shop("cb-unhealthy");
    shop.rig
        .modes(&["user ready_fail=service-unhealthy ready_fail_n=1"]);
    shop.rig.put_pre_ready(&[
        "HS_SVC 1 web",
        "O1 no route to db",
        "HS_SVC_FAIL 1 unhealthy 1",
    ]);
    let said = shop.error();
    assert!(
        said.starts_with("Service web never became healthy. No seed was run"),
        "{said}"
    );
    assert!(
        said.ends_with("The last output of web: no route to db"),
        "{said}"
    );
}

#[test]
fn services_that_take_too_long_are_an_error_that_says_what_was_waited_for() {
    let mut shop = shop("cb-late");
    if let TargetKind::Compose {
        ready_timeout_secs, ..
    } = &mut shop.spec.kind
    {
        *ready_timeout_secs = std::num::NonZeroU16::new(5);
    }
    shop.rig.modes(&["user never_ready"]);
    shop.rig
        .put_pre_ready(&["HS_SVC 0 db", "O0 replaying the journal"]);
    let said = shop.error();
    assert!(said.contains("not ready within 5 seconds"), "{said}");
    assert!(
        said.contains("db (no health check has ended), web (not started)"),
        "{said}"
    );
    assert!(said.ends_with("replaying the journal"), "{said}");
}

#[test]
fn nothing_is_started_for_a_pack_an_image_or_a_memory_that_will_not_do() {
    let big = vec![TestFile::file("big", &vec![0; 100 << 20])];
    let shop = shop_with("cb-refused", &TestPack::shop().with_image(big));
    assert!(shop.error().contains("`memory_mib` = 320 may hold them"));
    let pack = shop.rig.root.join("shop.hspack");
    std::fs::write(&pack, b"not a pack").unwrap();
    assert!(shop
        .error()
        .contains("The pack of this target cannot be used"));
    std::fs::write(&pack, TestPack::shop().bytes()).unwrap();
    std::fs::write(
        shop.rig.root.join("img/compose"),
        b"an ordinary image HS_READY_FILE",
    )
    .unwrap();
    assert!(shop.error().contains("cannot run the services"));
    let mut shop = shop;
    shop.rig.host.compose_initrd = None;
    assert!(shop.error().contains("Set HAIRSPRING_DHYVE_COMPOSE_INITRD"));
    assert!(shop.rig.starts().is_empty(), "no VM was started");
}

fn input_id(shop: &Shop) -> String {
    let backend = shop.backend();
    shop.run_as(&backend, RunRequest::new("shop", 1), 1);
    let said = backend.notices();
    let line = said.iter().find(|l| l.starts_with("dhyve input ")).unwrap();
    line.split([' ', ':']).nth(2).unwrap().to_string()
}

#[test]
fn the_input_id_changes_with_the_pack_and_with_the_guest_image() {
    let shop = shop("cb-id");
    let first = input_id(&shop);
    shop.rig.reset();
    assert_eq!(input_id(&shop), first);
    // The notices are in the pack and nowhere in the guest's image.
    let other = TestPack::shop().with_notices(&["another"]);
    std::fs::write(shop.rig.root.join("shop.hspack"), other.bytes()).unwrap();
    shop.rig.reset();
    let second = input_id(&shop);
    assert_ne!(second, first);
    std::fs::write(
        shop.rig.root.join("img/compose"),
        [BASE, b" newer"].concat(),
    )
    .unwrap();
    shop.rig.reset();
    assert_ne!(input_id(&shop), second);
}

fn faults_of(table: &str) -> hairspring_engine::fault_config::Faults {
    let text = format!(
        "[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"x\"\n[target.shop.faults]\n{table}\n"
    );
    let config = hairspring_engine::config::Config::parse(&text).unwrap();
    config.targets["shop"].kind.faults().unwrap().clone()
}

fn with_faults(mut shop: Shop, table: &str) -> Shop {
    if let TargetKind::Compose { faults, .. } = &mut shop.spec.kind {
        *faults = Some(faults_of(table));
    }
    let base = [BASE, b" faults-ask faults-partition"].concat();
    std::fs::write(shop.rig.root.join("img/compose"), base).unwrap();
    // A guest that does not say that it started the test shows no pass, whatever it says of its faults.
    shop.rig.events(&["HS_SVC 2 check"]);
    shop
}

fn faults_given(shop: &Shop) -> Vec<String> {
    let text = std::fs::read_to_string(shop.rig.fake.join("faults.log")).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

#[test]
fn each_seed_gets_its_own_faults_and_the_same_ones_every_time() {
    let shop = with_faults(shop("cb-faults"), "level = \"high\"");
    let backend = shop.backend();
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 3);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let first = faults_given(&shop);
    assert_eq!(first.len(), 3, "one for each trial: {first:?}");
    assert!(first[0].starts_with("seed=100 hs-faults 1|run 5000000000 test|fault 1 "));
    assert_ne!(first[0][8..], first[1][8..]);
    let image = shop.rig.user_image();
    assert!(
        image.iter().any(|l| l == "hs/faults: schedule\\x0a"),
        "{image:?}"
    );
    let said = backend.notices().join("\n");
    assert!(
        said.contains("faults are on (experimental): level=high kinds=restart,pause,cut"),
        "{said}"
    );
    // The plan and what became of it are in the trial's kept output.
    let output = out.trial_log[0].output.as_deref().unwrap();
    let output: serde_json::Value = serde_json::from_str(output).unwrap();
    let planned = output["faults"]["planned"].as_array().unwrap().len();
    assert!(planned >= 1);
    let events = output["events"]["list"].as_array().unwrap();
    assert_eq!(events.len(), 2 * planned + 2);
    assert_eq!(events[0]["kind"], "go");
    let services = ["db", "web"];
    assert!(services.contains(&events[1]["service"].as_str().unwrap()));
    shop.rig.reset();
    shop.run(3);
    assert_eq!(faults_given(&shop), first);
}

/// A guest image from before partitions runs what it knows, and is refused for what it does not.
#[test]
fn an_older_guest_image_is_refused_only_for_a_target_with_partitions() {
    let older = [BASE, b" faults-ask"].concat();
    let run = |name: &str, kinds: &str| {
        let table = format!("level = \"high\"\nkinds = [{kinds}]");
        let shop = with_faults(shop(name), &table);
        std::fs::write(shop.rig.root.join("img/compose"), &older).unwrap();
        let out = shop.run(1);
        (out, faults_given(&shop).len())
    };
    let (out, given) = run("cb-old-image-cut", "\"cut\"");
    assert_eq!((out.status, given), (RunStatus::Passed, 1));
    let (out, given) = run("cb-old-image-split", "\"cut\", \"partition\"");
    assert_eq!((out.status, given), (RunStatus::Error, 0));
    let said = out.error.unwrap();
    assert!(
        said.contains("cannot split the services") && said.contains("No service was started"),
        "{said}"
    );
}

#[test]
fn a_finding_names_its_faults_and_a_guest_that_ignores_them_is_an_error() {
    let shop = with_faults(shop("cb-faults-found"), "level = \"low\"");
    shop.rig.modes(&["user", "user exit=1"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let params = params(&out);
    assert!(
        params["faults"].starts_with("level=low kinds="),
        "{params:?}"
    );
    assert!(params["fault.1"].contains("; over at "), "{params:?}");
    shop.rig.reset();
    shop.rig.modes(&["user no_faults", "user no_faults"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.failure.is_none());
    assert!(out
        .error
        .unwrap()
        .contains("carried out its faults: it never began"));
}

/// The kinds of the events that the first trial of `out` kept.
fn kinds_kept(out: &RunOutcome) -> Vec<String> {
    let output = out.trial_log[0].output.as_deref().unwrap();
    let output: serde_json::Value = serde_json::from_str(output).unwrap();
    let events = output["events"]["list"].as_array().unwrap();
    let kind = |e: &serde_json::Value| e["kind"].as_str().unwrap().to_string();
    events.iter().map(kind).collect()
}

#[test]
fn a_run_with_any_kind_of_fault_can_pass_and_can_find_something() {
    for kind in FaultKind::ALL {
        let word = kind.as_str();
        let table = format!("level = \"high\"\nkinds = [\"{word}\"]");
        let shop = with_faults(shop(&format!("cb-kind-{word}")), &table);
        let begins = match kind {
            FaultKind::Kill | FaultKind::Restart => "stop",
            _ => word,
        };
        let out = shop.run(1);
        assert_eq!(out.status, RunStatus::Passed, "{word}: {:?}", out.error);
        assert!(kinds_kept(&out).iter().any(|k| k == begins), "{word}");
        shop.rig.reset();
        shop.rig.modes(&["user", "user exit=1"]);
        let out = shop.run(1);
        assert_eq!(out.status, RunStatus::Failed, "{word}: {:?}", out.error);
        assert!(params(&out)["fault.1"].contains(word), "{word}");
    }
}

/// Free memory for several guests, and what a machine that is set up says of itself.
fn known_host(rig: &Rig) {
    let module = rig.root.join("vmm.ko");
    std::fs::write(&module, b"module").unwrap();
    rig.ctl(&[&format!("kld_path={}", module.display())]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "16777216"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
}

/// A target like the shop's, named `fixed`, with a pack of its own.
fn control_with(shop: &Shop, its_pack: &TestPack) -> TargetSpec {
    let file = shop.rig.root.join("fixed.hspack");
    std::fs::write(&file, its_pack.bytes()).unwrap();
    let mut fixed = shop.spec.clone();
    fixed.name = "fixed".into();
    if let TargetKind::Compose { pack, .. } = &mut fixed.kind {
        *pack = file.display().to_string();
    }
    fixed
}

#[test]
fn a_finding_of_a_project_is_replayed_and_confirmed_with_a_fixed_project_as_control() {
    let shop = shop("cb-confirm");
    known_host(&shop.rig);
    let (starts, fails) = ("user", "user exit=1");
    shop.rig.modes(&[starts, fails]);
    shop.rig
        .events(&["O0 busy", "HS_SVC 2 check", "O2 order 17 was paid twice"]);
    let backend = shop.backend().with_build("build one");
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert!(bundle.params.contains_key("output_sha256"));

    shop.rig.forget_calls();
    let replay = backend.replay(&shop.spec, &bundle).unwrap();
    assert!(replay.reproduced, "{replay:?}");

    shop.rig.forget_calls();
    shop.rig
        .modes(&[starts, fails, fails, fails, fails, starts]);
    let fixed_pack = TestPack::shop().change_service(1, |web| web.env.push("FIXED=1".into()));
    let fixed = control_with(&shop, &fixed_pack);
    let req = ConfirmRequest {
        control: Some("fixed".into()),
        strict_verify: true,
        ..ConfirmRequest::default()
    };
    let checks = backend
        .confirm(&shop.spec, Some(&fixed), &bundle, &req, &mut |_| true)
        .unwrap();
    assert_eq!(checks.len(), 4);
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    }

    // Another pack is another program.
    std::fs::write(shop.rig.root.join("shop.hspack"), fixed_pack.bytes()).unwrap();
    let refused = backend.replay(&shop.spec, &bundle).unwrap_err().to_string();
    assert!(
        refused.contains("the Compose project's pack changed"),
        "{refused}"
    );
}

#[test]
fn the_same_project_with_another_value_of_branch_points_is_not_run_as_the_control() {
    let shop = shop("cb-control-points");
    known_host(&shop.rig);
    let base = shop.rig.host.compose_initrd.clone().unwrap();
    std::fs::write(base, [BASE, b" HS_BRANCH ".as_slice()].concat()).unwrap();
    shop.rig.modes(&["user", "user exit=1"]);
    shop.rig.events(&["HS_SVC 2 check", "O2 paid twice"]);
    let backend = shop.backend().with_build("build one");
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();

    shop.rig.forget_calls();
    let fails = "user exit=1";
    // Were it run as the control, it would pass.
    shop.rig
        .modes(&["user", fails, fails, fails, fails, "user"]);
    let mut other = control_with(&shop, &TestPack::shop());
    if let TargetKind::Compose { branch_points, .. } = &mut other.kind {
        *branch_points = true;
    }
    let req = ConfirmRequest {
        control: Some("fixed".into()),
        ..ConfirmRequest::default()
    };
    let checks = backend
        .confirm(&shop.spec, Some(&other), &bundle, &req, &mut |_| true)
        .unwrap();
    let control = checks
        .iter()
        .find(|c| c.kind == CheckKind::FixedControl)
        .unwrap();
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    let why = &control.detail["inconclusive"];
    assert!(
        why.contains("`branch_points`") && why.contains("not a control"),
        "{why}"
    );
    assert_eq!(shop.rig.start_words().len(), 5, "nothing for the control");
}

#[test]
fn a_control_whose_pack_differs_only_in_its_notices_is_the_same_program() {
    let shop = shop("cb-same-control");
    known_host(&shop.rig);
    shop.rig.modes(&["user", "user exit=1"]);
    shop.rig.events(&["HS_SVC 2 check", "O2 paid twice"]);
    let backend = shop.backend().with_build("build one");
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();

    shop.rig.forget_calls();
    let fails = "user exit=1";
    // Were the control run, it would pass.
    shop.rig
        .modes(&["user", fails, fails, fails, fails, "user"]);
    let same = control_with(&shop, &TestPack::shop().with_notices(&["another"]));
    let req = ConfirmRequest {
        control: Some("fixed".into()),
        ..ConfirmRequest::default()
    };
    let checks = backend
        .confirm(&shop.spec, Some(&same), &bundle, &req, &mut |_| true)
        .unwrap();
    let control = checks
        .iter()
        .find(|c| c.kind == CheckKind::FixedControl)
        .unwrap();
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    assert!(
        format!("{control:?}").contains("the same program"),
        "{control:?}"
    );
    assert_eq!(shop.rig.start_words().len(), 5, "nothing for the control");
}

#[test]
fn a_project_runs_several_seeds_at_once_with_the_results_of_one_at_a_time() {
    let sweep = |name: &str, at_once: u32| {
        let mut shop = shop(name);
        known_host(&shop.rig);
        shop.rig.host.seeds_at_once = at_once;
        shop.rig.events(&["O0 the last row", "HS_SVC_END 0 1"]);
        let request = RunRequest::new("shop", 1).with_mode(RunMode::Sweep);
        let out = shop.run_as(&shop.backend(), request, 4);
        let rows = out.trial_log.into_iter();
        rows.map(|t| (t.seq, t.seed, t.verdict, t.reason, t.output))
            .collect::<Vec<_>>()
    };
    let one = sweep("cb-one", 1);
    assert_eq!(one.len(), 4);
    assert_eq!(one, sweep("cb-three", 3));
}

#[test]
fn a_seed_whose_machine_did_not_stop_where_it_was_told_to_is_run_once_more_and_only_that_counts() {
    let shop = shop("cb-wrong-once");
    shop.rig.events(&["HS_SVC 2 check", "O2 paid"]);
    // What the first go printed before the machine said so must not be used, so it fails and the second one does not.
    shop.rig
        .modes(&["user", "user", "user exit=1 wrong_stop", "user", "user"]);
    let backend = shop.backend();
    let sweep = RunRequest::new("shop", 100).with_mode(RunMode::Sweep);
    let out = shop.run_as(&backend, sweep, 3);
    let rows: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    let passed = |seed| (seed, ReportedVerdict::Pass);
    assert_eq!(rows, [passed(100), passed(101), passed(102)]);
    assert!(out.failure.is_none());
    assert_eq!(shop.rig.start_words().len(), 5, "one start more");
    let said = backend.notices().join("\n");
    assert!(
        said.contains("seed 101: the machine did not stop at the count it was told to")
            && said.contains("It is run once more"),
        "{said}"
    );
}

#[test]
fn a_seed_without_an_end_that_can_be_believed_is_an_error_whatever_its_services_said() {
    for (name, seeds, starts) in [
        ("cb-wrong-twice", &["user exit=1 wrong_stop"; 2][..], 3),
        ("cb-odd-status", &["user exit=1 vm_status=1"][..], 2),
        ("cb-odd-halt", &["user exit_halt"][..], 2),
    ] {
        let shop = shop(name);
        shop.rig.modes(&[&["user"], seeds, &["user"]].concat());
        shop.rig
            .events(&["HS_SVC 2 check", "O0 lost", "HS_SVC_END 0 1"]);
        let out = shop.run(1);
        assert_eq!(out.status, RunStatus::Error, "{name}");
        assert!(out.failure.is_none(), "{name}");
        assert_eq!(shop.rig.start_words().len(), starts, "{name}");
    }
}

#[test]
fn a_run_whose_test_never_asks_for_its_faults_says_so_beside_the_result() {
    let table = "level = \"high\"\nstart = \"asked\"";
    let shop = with_faults(shop("cb-faults-asked"), table);
    shop.rig.modes(&["user", "user", "user no_faults"]);
    let out = shop.run(2);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(faults_given(&shop)[0].contains("run 5000000000 asked|fault 1 "));
    let output: serde_json::Value =
        serde_json::from_str(out.trial_log[0].output.as_deref().unwrap()).unwrap();
    assert_eq!(output["faults"]["start"], "asked");
    let [warning] = &out.warnings[..] else {
        panic!("{:?}", out.warnings);
    };
    assert!(
        warning.starts_with("In 1 of 2 trials there were NO faults"),
        "{warning}"
    );
}

#[test]
fn a_run_whose_test_asks_for_quiet_can_pass_and_can_find_something() {
    let shop = with_faults(
        shop("cb-faults-quiet"),
        "level = \"high\"\nstart = \"asked\"",
    );
    // The stand-in says nothing of the faults here: the test has its quiet time before the first of them.
    shop.rig.events(&[
        "HS_SVC 2 check",
        "HS_EVENT 1 1000000000 go - -",
        "HS_EVENT 2 1000000100 quiet - -",
    ]);
    shop.rig.modes(&["user", "user no_faults"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(kinds_kept(&out), ["go", "quiet"]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    shop.rig.reset();
    shop.rig.modes(&["user", "user no_faults exit=1"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    assert_eq!(params(&out)["faults_quiet"], "0.000 s to the end");
}

#[test]
fn faults_change_the_input_id_and_a_target_without_them_has_nothing_of_them() {
    let mut shop = with_faults(shop("cb-faults-id"), "level = \"low\"");
    let mut id_with = |table: Option<&str>| {
        shop.rig.reset();
        if let TargetKind::Compose { faults, .. } = &mut shop.spec.kind {
            *faults = table.map(faults_of);
        }
        let id = input_id(&shop);
        (id, faults_given(&shop).len(), shop.rig.user_image())
    };
    let (none, given, image) = id_with(None);
    assert_eq!(given, 0);
    assert!(!image.iter().any(|l| l.contains("hs/faults")), "{image:?}");
    let (low, given, _) = id_with(Some("level = \"low\""));
    assert_eq!(given, 1);
    let (high, ..) = id_with(Some("level = \"high\""));
    assert!(none != low && low != high && none != high);
    assert_eq!(id_with(Some("level = \"low\"")).0, low);
}

#[test]
fn faults_are_refused_with_a_guest_image_that_cannot_carry_them_out() {
    let shop = with_faults(shop("cb-faults-image"), "level = \"low\"");
    std::fs::write(shop.rig.root.join("img/compose"), BASE).unwrap();
    assert!(shop.error().contains("cannot carry out faults"));
    let unknown = "level = \"low\"\n[target.shop.faults.services]\nnobody = \"low\"";
    let shop = with_faults(shop, unknown);
    assert!(shop.error().contains("a service there isn't"));
    assert!(shop.rig.starts().is_empty(), "no VM was started");
}

#[test]
fn a_run_without_its_faults_changes_nothing_but_the_schedule() {
    let shop = with_faults(shop("cb-faults-out"), "level = \"high\"");
    let run = |without: bool| {
        shop.rig.reset();
        let backend = shop.backend();
        let request = RunRequest::new("shop", 100).leaving_out_faults(without);
        let out = shop.run_as(&backend, request, 1);
        let said = backend.notices().join("\n");
        let id = said
            .lines()
            .find(|l| l.contains("input"))
            .unwrap_or_default();
        (
            out,
            id.to_string(),
            said.clone(),
            faults_given(&shop),
            shop.rig.user_image(),
        )
    };
    let (with, id, _, given, image) = run(false);
    let (without, id_without, said, given_without, image_without) = run(true);
    assert_eq!(
        (with.status, without.status),
        (RunStatus::Passed, RunStatus::Passed)
    );
    assert!(
        !id.is_empty() && id == id_without,
        "the same input, so the same save"
    );
    assert_eq!(image, image_without);
    assert!(given[0].contains("|fault 1 "));
    assert_eq!(
        given_without,
        ["seed=100 hs-faults 1|run 5000000000 test|end 0"]
    );
    assert!(said.contains("leaves the target's faults out"), "{said}");
    let row = &without.trial_log[0];
    let digest = TrialDigest::decode(&row.digest).unwrap();
    assert!(digest.flags.excluded, "it counts in no rate");
    assert!(digest.entries.is_empty() && row.catalog.is_empty());
    let output: serde_json::Value = serde_json::from_str(row.output.as_deref().unwrap()).unwrap();
    assert_eq!(output["faults"]["planned"], serde_json::json!([]));
}

#[test]
fn services_that_began_before_their_machine_was_set_up_are_started_again() {
    let shop = shop("cb-early");
    shop.rig.modes(&["user began_early", "user", "user"]);
    shop.rig.events(&["HS_SVC 2 check"]);
    let out = shop.run(1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(shop.rig.start_words().len(), 3, "two starts and one seed");

    shop.rig.reset();
    shop.rig.modes(&["user began_early"]);
    let said = shop.error();
    assert!(
        said.contains("the machine began before it was set up"),
        "{said}"
    );
    assert_eq!(shop.rig.start_words().len(), 3, "three starts and no seed");
}

/// The project's services, as they follow from the count and the seed. The last event tells of nothing that ends.
const SERVICES: &str = "\
150 HS_SVC 2 check
200 O2 started {seed}
3900 O0+ half of a
4000 O2 paid {seed}
9000 O0  long line {seed}
9500 HS_EVENT 1 9 go - 0
20000 exit
";

/// `shop` with branch points, its first run (seeds 101 to 103) and a request to branch from the second trial of it.
fn branching(name: &str, at: PointAt) -> (Shop, BranchRequest) {
    let image = [BASE, b" HS_BRANCH ".as_slice()].concat();
    branching_of(shop(name), SERVICES, &image, at)
}

fn branching_of(mut shop: Shop, program: &str, image: &[u8], at: PointAt) -> (Shop, BranchRequest) {
    if let TargetKind::Compose { branch_points, .. } = &mut shop.spec.kind {
        *branch_points = true;
    }
    let base = shop.rig.host.compose_initrd.clone().unwrap();
    std::fs::write(base, image).unwrap();
    std::fs::write(shop.rig.fake.join("timeline"), program).unwrap();
    known_host(&shop.rig);
    let module = format!("kld_path={}", shop.rig.root.join("vmm.ko").display());
    shop.rig.ctl(&["module=next", &module]);
    shop.rig.modes(&["user timeline"]);
    let sweep = RunRequest::new("shop", 101).with_mode(RunMode::Sweep);
    let out = shop.run_as(&shop.backend(), sweep, 3);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let (trial, saved) = (&out.trial_log[1], out.saved_point.as_ref().unwrap());
    let request = BranchRequest {
        run_id: "run_a".into(),
        trial: 1,
        run_seed: 101,
        input_id: saved.input_id.clone(),
        save_count: saved.save_count,
        steps: vec![BranchStep {
            seed: 102,
            at,
            verdict: trial.verdict,
            reason: trial.reason.clone(),
            behaviour: trial.behaviour_hash.clone(),
        }],
        check_only: false,
        ask: None,
    };
    (shop, request)
}

fn from_now(shop: &Shop, starts: &[&str]) {
    let _ = std::fs::remove_file(shop.rig.fake.join("bhyve.count"));
    shop.rig.modes(starts);
}

fn branch(shop: &Shop, request: &BranchRequest, seeds: u64) -> RunOutcome {
    let asked = RunRequest::new("shop", 200)
        .with_mode(RunMode::Sweep)
        .with_branch(request.clone());
    // Each trial is handed over once, as it is in the outcome, also when its seed was run twice.
    hairspring_engine::judged::checked(|sink| {
        let asked = asked.with_judged_sink(sink);
        Ok::<_, ()>(shop.run_as(&shop.backend(), asked, seeds))
    })
}

#[test]
fn other_seeds_of_a_project_run_from_a_moment_inside_one_of_its_trials() {
    let line = PointAt::AfterLine {
        text: "check: paid 102".into(),
        occurrence: 1,
    };
    let (shop, request) = branching("cb-branch", line);
    assert!(shop
        .rig
        .user_image()
        .iter()
        .any(|l| l == "hs/branch: seed\\x0a"));
    from_now(&shop, &["user timeline", "timeline exit_odd"]);
    let out = branch(&shop, &request, 2);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    use ReportedVerdict::{Pass, Violation};
    // A pass needs the whole console: the test's start and the first event are from before the point, or the line that was
    // half out at the point has its beginning there.
    assert_eq!(verdicts, [(200, Pass), (201, Violation)]);
    let receipt = out.saved_point.as_ref().unwrap().branch.as_ref().unwrap();
    assert_eq!(receipt.line.as_deref(), Some("check: paid 102"));
    let params = params(&out);
    assert_eq!(params["branch_of"], "run_a/1");
    assert!(
        params["service_output.db"].contains("half of a long line 201"),
        "{params:?}"
    );
    assert!(shop.rig.left("cpio").is_empty());
}

/// A project with both, its first run and a request to branch from the second trial, `at` branches after its save.
fn branching_with_faults(name: &str, at: u64) -> (Shop, BranchRequest) {
    let shop = with_faults(shop(name), "level = \"high\"");
    let program = "150 HS_SVC 2 check\n200 O2 started {seed}\n19000 O2 paid {seed}\n20000 exit\n";
    let image = [BASE, b" faults-ask faults-next HS_BRANCH ".as_slice()].concat();
    branching_of(shop, program, &image, PointAt::Branches(at))
}

/// What the trial of `seed` of `out` kept: the plan, and the events with their detail.
fn plan_and_events(out: &RunOutcome, seed: u64) -> (KeptPlan, Vec<(String, Option<String>)>) {
    let trial = out.trial_log.iter().find(|t| t.seed == seed).unwrap();
    let kept: serde_json::Value = serde_json::from_str(trial.output.as_deref().unwrap()).unwrap();
    let events: KeptEvents = serde_json::from_value(kept["events"].clone()).unwrap();
    let events = events.list.into_iter().map(|e| (e.kind, e.detail));
    let plan = serde_json::from_value(kept["faults"].clone()).unwrap();
    (plan, events.collect())
}

#[test]
fn a_seed_from_a_moment_keeps_the_faults_that_had_begun_and_brings_the_rest() {
    // 300 branches before the time for faults begins, and a millisecond of it to each after.
    let (shop, mut request) = branching_with_faults("cb-branch-faults", 1800);
    let starts = ["user timeline", "timeline exit_odd"];
    from_now(&shop, &starts);
    let out = branch(&shop, &request, 2);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    use ReportedVerdict::{Pass, Violation};
    assert_eq!(verdicts, [(200, Pass), (201, Violation)]);
    let taken = 1_540_000_000_u64;
    let own = |seed: u64| {
        let text = std::fs::read(shop.rig.fake.join(format!("schedule.{seed}"))).unwrap();
        Schedule::parse(&text).unwrap()
    };
    let (plan, events) = plan_and_events(&out, 201);
    let seeds = plan.seeds.clone().unwrap();
    assert_eq!(seeds.first, 102);
    assert_eq!(seeds.taken.len(), 1);
    assert_eq!(
        (seeds.taken[0].seed, seeds.taken[0].at.as_str()),
        (201, taken.to_string().as_str())
    );
    // The kept plan is the one that the two seeds give.
    let merged = own(102).branched(Some(taken), &own(201)).unwrap();
    let times = |s: &Schedule| -> Vec<(u8, u64)> {
        s.faults().iter().map(|f| (f.number, f.start_ns)).collect()
    };
    let planned = plan.planned.iter().map(|f| (f.number, f.start_ns));
    assert_eq!(planned.collect::<Vec<_>>(), times(&merged));
    assert_ne!(times(&merged), times(&own(102)));
    assert_ne!(times(&merged), times(&own(201)));
    let said = format!("seed:201,at:{taken}");
    let of_branch = events.iter().filter(|(kind, _)| kind == "branch");
    assert_eq!(of_branch.count(), 1);
    assert!(events.contains(&("branch".into(), Some(said))));
    assert_eq!(events.last().unwrap().0, "over");
    let params = params(&out);
    assert_eq!(
        params["faults_seeds"],
        format!("102, then 201 from {taken} ns")
    );

    // A branch of that branch has three seeds behind its plan.
    let steps = &out
        .saved_point
        .as_ref()
        .unwrap()
        .branch
        .as_ref()
        .unwrap()
        .steps;
    let trial = out.trial_log.iter().find(|t| t.seed == 201).unwrap();
    request.steps[0].at = PointAt::Branches(steps[0].branches);
    request.steps.push(BranchStep {
        seed: 201,
        at: PointAt::Branches(1200),
        verdict: trial.verdict,
        reason: trial.reason.clone(),
        behaviour: trial.behaviour_hash.clone(),
    });
    from_now(&shop, &starts);
    let out = branch(&shop, &request, 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let (plan, _) = plan_and_events(&out, 200);
    let seeds = plan.seeds.unwrap();
    let taken = seeds.taken.iter().map(|t| (t.seed, t.at.as_str()));
    let taken: Vec<_> = taken.collect();
    assert_eq!(taken, [(201, "1540000000"), (200, "2740000000")]);
}

#[test]
fn a_seed_taken_before_the_time_for_faults_has_only_its_own() {
    let (shop, request) = branching_with_faults("cb-branch-early", 250);
    from_now(&shop, &["user timeline", "timeline"]);
    let out = branch(&shop, &request, 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let (plan, _) = plan_and_events(&out, 200);
    assert_eq!(plan.seeds.unwrap().taken[0].at, "-");
    let text = std::fs::read(shop.rig.fake.join("schedule.200")).unwrap();
    let own = Schedule::parse(&text).unwrap();
    let starts = own.faults().iter().map(|f| f.start_ns);
    let planned = plan.planned.iter().map(|f| f.start_ns);
    assert_eq!(planned.collect::<Vec<_>>(), starts.collect::<Vec<_>>());
}

#[test]
fn a_guest_that_does_not_show_the_new_seeds_faults_is_not_believed() {
    for word in ["no_branch_event", "old_faults"] {
        let (shop, request) = branching_with_faults(&format!("cb-branch-{word}"), 1800);
        let start = format!("timeline exit_odd {word}");
        from_now(&shop, &["user timeline", &start]);
        let out = branch(&shop, &request, 2);
        for trial in &out.trial_log {
            assert_eq!(trial.verdict, ReportedVerdict::Infra, "{word}: {trial:?}");
            assert!(trial.reason.contains("its faults"), "{}", trial.reason);
        }
        assert!(out.failure.is_none());
    }
    // An image that can't is refused before anything starts.
    let (shop, _) = branching_with_faults("cb-branch-oldest", 1800);
    let image = [BASE, b" faults-ask HS_BRANCH ".as_slice()].concat();
    std::fs::write(shop.rig.host.compose_initrd.as_ref().unwrap(), image).unwrap();
    let starts = shop.rig.start_words().len();
    let said = shop.error();
    assert!(said.contains("the faults of a new seed"), "{said}");
    assert_eq!(shop.rig.start_words().len(), starts);
}

#[test]
fn a_projects_lines_are_listed_with_the_service_that_printed_them() {
    let (shop, mut request) = branching("cb-lines", PointAt::Branches(1));
    request.check_only = true;
    from_now(&shop, &["user timeline", "timeline"]);
    let out = branch(&shop, &request, 1);
    let lines = format!("{:?}", out.saved_point.as_ref().unwrap().lines);
    for text in [
        "check: started 102",
        "check: paid 102",
        "db: half of a long line 102",
    ] {
        assert!(lines.contains(text), "{lines}");
    }
    assert!(!lines.contains("HS_"), "{lines}");
}

#[test]
fn a_project_whose_supervisor_takes_no_new_seed_is_not_branched() {
    let (shop, request) = branching("cb-old-image", PointAt::Branches(5000));
    from_now(&shop, &["user timeline", "timeline no_branch_line"]);
    let out = branch(&shop, &request, 1);
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Infra, "{out:?}");
    // An image that was built without it is refused before any VM starts.
    std::fs::write(shop.rig.host.compose_initrd.as_ref().unwrap(), BASE).unwrap();
    let starts = shop.rig.start_words().len();
    let said = shop.error();
    assert!(said.contains("--branch-points"), "{said}");
    assert_eq!(shop.rig.start_words().len(), starts);
}

/// `branching`, with an image whose supervisor takes commands, and the request to do `what` in `service`.
fn asking(name: &str, what: What, service: Option<&str>) -> (Shop, BranchRequest) {
    let (shop, mut request) = branching(name, PointAt::Branches(5000));
    let base = shop.rig.host.compose_initrd.clone().unwrap();
    let held = [BASE, b" HS_BRANCH HS_ASK_END HS_ASK_OF end".as_slice()].concat();
    std::fs::write(base, held).unwrap();
    // The image is part of the input, so the first run is made with this one.
    let sweep = RunRequest::new("shop", 101).with_mode(RunMode::Sweep);
    from_now(&shop, &["user timeline"]);
    let out = shop.run_as(&shop.backend(), sweep, 3);
    request.input_id = out.saved_point.unwrap().input_id;
    request.steps[0].behaviour = out.trial_log[1].behaviour_hash.clone();
    request.ask = Some(Ask {
        what,
        service: service.map(String::from),
        time_ms: 5000,
        limit: 4096,
    });
    from_now(&shop, &["user timeline", "timeline"]);
    (shop, request)
}

fn answer_with(shop: &Shop, says: &str) {
    std::fs::write(shop.rig.fake.join("ask_answer"), says).unwrap();
}

#[test]
fn a_command_runs_in_the_service_that_was_named() {
    let ls = What::Run(vec!["ls".into()]);
    let (shop, request) = asking("cb-ask", ls, Some("web"));
    answer_with(
        &shop,
        "HS_ASK_OF 3\nO0 the database goes on\nA1 one\nB1 two\nHS_ASK_END 3 0 8 0 0\n",
    );
    let out = branch(&shop, &request, 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!((out.trials, out.trial_log.len()), (0, 0));
    assert!(out.failure.is_none() && out.sweep.is_none());
    let answer = out.saved_point.unwrap().answer.unwrap();
    let texts: Vec<_> = answer.lines.iter().map(|l| l.text.as_slice()).collect();
    assert_eq!(texts, [b"one", b"two"]);
    let got = std::fs::read_to_string(shop.rig.fake.join("asks.log")).unwrap();
    assert_eq!(
        got.trim_end(),
        "hs-ask 1\nservice 1\nrun\narg ls\ntime 5000\noutput 4096\nend"
    );
    let last = shop.rig.trials().pop().unwrap();
    assert!(
        last.contains("seed=102") && last.contains("look=1"),
        "{last}"
    );
    assert!(shop.rig.left("cpio").is_empty());
}

#[test]
fn a_file_is_read_as_the_named_service_sees_it_and_not_from_one_that_has_ended() {
    let file = What::Copy("/data/a".into());
    let (shop, request) = asking("cb-ask-copy", file, Some("db"));
    answer_with(&shop, "HS_ASK_OF 3\nF Zg==\nHS_ASK_END 0 0 1 0 0\n");
    let out = branch(&shop, &request, 1);
    let answer = out.saved_point.unwrap().answer.unwrap();
    assert_eq!(answer.file, b"f");
    let got = std::fs::read_to_string(shop.rig.fake.join("asks.log")).unwrap();
    assert!(
        got.starts_with("hs-ask 1\nservice 0\ncopy /data/a\n"),
        "{got}"
    );

    answer_with(&shop, "HS_ASK_OF 3\nHS_ASK_FAIL gone 3\n");
    from_now(&shop, &["user timeline", "timeline"]);
    let out = branch(&shop, &request, 1);
    let (step, errno) = ("gone".to_string(), 3);
    assert_eq!(
        out.saved_point.unwrap().answer.unwrap().end,
        End::NotDone { step, errno }
    );
    // A guest with other services than the target has numbered them in another way.
    answer_with(&shop, "HS_ASK_OF 2\nF Zg==\nHS_ASK_END 0 0 1 0 0\n");
    from_now(&shop, &["user timeline", "timeline"]);
    let out = branch(&shop, &request, 1);
    assert!(out.saved_point.unwrap().answer.is_none());
    let said = out.error.unwrap();
    assert!(said.contains("does not have the services"), "{said}");
}

#[test]
fn a_service_that_does_not_exist_or_is_not_named_is_refused_before_any_machine_starts() {
    let ls = || What::Run(vec!["ls".into()]);
    for (service, part) in [
        (
            None,
            "several services: name the one to use, `db`, `web`, `check`",
        ),
        (
            Some("wbe"),
            "no service of that name. It has `db`, `web`, `check`",
        ),
    ] {
        let (shop, request) = asking("cb-ask-who", ls(), service);
        let starts = shop.rig.start_words().len();
        let out = branch(&shop, &request, 1);
        assert_eq!(out.status, RunStatus::Error);
        let said = out.error.unwrap();
        assert!(said.contains(part), "{said}");
        assert_eq!(shop.rig.start_words().len(), starts);
    }
}

/// The launcher is in the same image, so what it knows says nothing of the supervisor.
#[test]
fn an_image_whose_supervisor_knows_no_commands_is_refused_before_any_machine_starts() {
    let (shop, request) = asking("cb-ask-old", What::Copy("/a".into()), Some("db"));
    let base = shop.rig.host.compose_initrd.clone().unwrap();
    std::fs::write(
        base,
        [BASE, b" HS_BRANCH HS_ASK_END end".as_slice()].concat(),
    )
    .unwrap();
    let starts = shop.rig.start_words().len();
    let out = branch(&shop, &request, 1);
    let said = out.error.unwrap();
    assert!(
        said.contains("supervisor of services cannot run a command"),
        "{said}"
    );
    assert!(said.contains("--compose MODULES"), "{said}");
    assert_eq!(shop.rig.start_words().len(), starts);
}

/// The finding of seed 201 of a branch of two seeds, as the run hands it over.
fn found_by_a_branch(shop: &Shop, request: &BranchRequest) -> Bundle {
    from_now(shop, &["user timeline", "timeline exit_odd"]);
    let out = branch(shop, request, 2);
    let failure = out.failure.unwrap_or_else(|| panic!("{:?}", out.error));
    let bundle = Bundle::decode(&failure.bundle).unwrap();
    assert_eq!(bundle.seed, 201);
    from_now(shop, &["user timeline", "timeline exit_odd"]);
    bundle
}

/// Runs the finding again in both ways: it must be the same failure, with the same end.
fn is_found_again(shop: &Shop, bundle: &Bundle) {
    let replay = shop.backend().replay(&shop.spec, bundle).unwrap();
    assert!(replay.reproduced, "{replay:?}");
    assert!(replay.warnings.is_empty(), "{replay:?}");
    from_now(shop, &["user timeline", "timeline exit_odd"]);
    let req = ConfirmRequest {
        strict_verify: true,
        ..ConfirmRequest::default()
    };
    let checks = shop
        .backend()
        .confirm(&shop.spec, None, bundle, &req, &mut |_| true)
        .unwrap();
    let states: Vec<_> = checks.iter().map(|c| c.status).collect();
    assert_eq!(states, [CheckStatus::Pass; 3], "{checks:#?}");
    assert!(shop.rig.left("kern").is_empty() && shop.rig.left("cpio").is_empty());
}

#[test]
fn a_finding_of_a_branch_of_a_project_is_replayed_and_confirmed_from_the_point() {
    let line = PointAt::AfterLine {
        text: "check: paid".into(),
        occurrence: 1,
    };
    for (name, at) in [
        ("cb-again-count", PointAt::Branches(5000)),
        ("cb-again-line", line),
    ] {
        let (shop, request) = branching(name, at);
        let bundle = found_by_a_branch(&shop, &request);
        let before = shop.rig.trials().len();
        is_found_again(&shop, &bundle);
        let ran = &shop.rig.trials()[before..];
        let of_seed = ran.iter().filter(|l| l.starts_with("seed=201 "));
        let of_seed: Vec<_> = of_seed.collect();
        assert_eq!(of_seed.len(), 1 + 4);
        assert!(of_seed.iter().all(|l| l.contains(" look=1 ")), "{ran:?}");
        assert_eq!(ran.len(), 3 + 1 + 3 + 4, "{ran:?}");
    }
}

#[test]
fn a_finding_of_a_branch_with_faults_is_run_again_with_the_faults_of_every_seed_on_the_way() {
    let (shop, mut request) = branching_with_faults("cb-again-faults", 1800);
    let bundle = found_by_a_branch(&shop, &request);
    let held = |bundle: &Bundle, seed: u64| {
        let text = bundle.params[&format!("fault_plan.{seed}")].clone();
        Schedule::parse(text.as_bytes()).unwrap()
    };
    let own = |seed: u64| {
        let text = std::fs::read(shop.rig.fake.join(format!("schedule.{seed}"))).unwrap();
        Schedule::parse(&text).unwrap()
    };
    for seed in [102, 201] {
        assert_eq!(held(&bundle, seed), own(seed));
    }
    is_found_again(&shop, &bundle);

    // The fixed project goes the same way with the same faults.
    let fixed_pack = TestPack::shop().change_service(1, |web| web.env.push("FIXED=1".into()));
    let fixed = control_with(&shop, &fixed_pack);
    let odd = "timeline exit_odd";
    let mut starts = vec!["user timeline"];
    starts.extend([odd; 7]);
    starts.extend(["user timeline", "timeline"]);
    from_now(&shop, &starts);
    let req = ConfirmRequest {
        control: Some("fixed".into()),
        ..ConfirmRequest::default()
    };
    let checks = shop
        .backend()
        .confirm(&shop.spec, Some(&fixed), &bundle, &req, &mut |_| true)
        .unwrap();
    let states: Vec<_> = checks.iter().map(|c| c.status).collect();
    assert_eq!(states, [CheckStatus::Pass; 3], "{checks:#?}");

    // Two moments deep: the plan comes from three seeds.
    from_now(&shop, &["user timeline", "timeline exit_odd"]);
    let out = branch(&shop, &request, 3);
    let trial = out.trial_log.iter().find(|t| t.seed == 202).unwrap();
    request.steps.push(BranchStep {
        seed: 202,
        at: PointAt::Branches(1200),
        verdict: trial.verdict,
        reason: trial.reason.clone(),
        behaviour: trial.behaviour_hash.clone(),
    });
    let deep = found_by_a_branch(&shop, &request);
    for seed in [102, 202, 201] {
        assert_eq!(held(&deep, seed), own(seed));
    }
    is_found_again(&shop, &deep);
}

#[test]
fn the_faults_of_a_finding_come_from_its_bundle_and_not_from_what_this_build_would_draw() {
    let (shop, request) = branching_with_faults("cb-held-faults", 1800);
    let bundle = found_by_a_branch(&shop, &request);
    let key = "fault_plan.201";
    let drawn = Schedule::parse(bundle.params[key].as_bytes()).unwrap();
    let last = drawn.faults().last().unwrap().number;
    let fewer = drawn.keeping(|f| f.number != last);
    let mut changed = bundle.clone();
    changed.params.insert(key.into(), fewer.to_text());
    let replay = shop.backend().replay(&shop.spec, &changed).unwrap();
    let given = std::fs::read(shop.rig.fake.join("schedule.201")).unwrap();
    assert_eq!(Schedule::parse(&given).unwrap(), fewer);
    assert!(replay.reproduced, "{replay:?}");
    let said = replay.warnings.join("\n");
    assert!(said.contains("would draw other faults"), "{said}");

    // What cannot be read, is not whole or is not about this project is refused before anything starts.
    let text = |from: &str, to: &str| {
        let was = &bundle.params[key];
        let now = was.replacen(from, to, 1);
        assert_ne!(was, &now, "{was}");
        now
    };
    // Service 9 is not one of the three.
    let long = drawn.faults().iter().find(|f| f.length_ns > 0).unwrap();
    let nowhere = format!("fault 1 pause 9 - 0 {} 0 0", long.length_ns);
    let nowhere = format!("hs-faults 1\nrun 5000000000 test\n{nowhere}\nend 1\n");
    Schedule::parse(nowhere.as_bytes()).unwrap();
    let starts = shop.rig.start_words().len();
    for (name, value) in [
        (key, Some("hs-faults 1".to_string())),
        (key, Some(text("run 5000000000", "run 6000000000"))),
        (key, Some(nowhere)),
        (key, None),
        ("fault_plan.102", None),
        ("fault_plan.7", Some(bundle.params[key].clone())),
        ("fault_plan.x", Some(bundle.params[key].clone())),
    ] {
        let mut changed = bundle.clone();
        match &value {
            Some(value) => changed.params.insert(name.into(), value.clone()),
            None => changed.params.remove(name),
        };
        let refused = shop.backend().replay(&shop.spec, &changed);
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("damaged"), "{name} {value:?}: {refused}");
        assert!(refused.contains("nothing was run"), "{refused}");
    }
    assert_eq!(shop.rig.start_words().len(), starts);
}

#[test]
fn a_finding_of_a_usual_run_has_its_faults_in_the_bundle_too_and_an_older_one_has_them_drawn() {
    let (shop, backend, bundle, given) = found_with_faults("cb-held-usual", false);
    let drawn = Schedule::parse(bundle.params["fault_plan.100"].as_bytes()).unwrap();
    let mut older = bundle.clone();
    older.params.remove("fault_plan.100").unwrap();
    let again = || {
        shop.rig.forget_calls();
        std::fs::remove_file(shop.rig.fake.join("faults.log")).unwrap();
    };
    for bundle in [&bundle, &older] {
        again();
        let replay = backend.replay(&shop.spec, bundle).unwrap();
        assert!(
            replay.reproduced && replay.warnings.is_empty(),
            "{replay:?}"
        );
        assert_eq!(faults_given(&shop), std::slice::from_ref(&given));
    }
    let fewer = drawn.keeping(|f| f.number == 1);
    let mut changed = bundle;
    changed
        .params
        .insert("fault_plan.100".into(), fewer.to_text());
    again();
    let replay = backend.replay(&shop.spec, &changed).unwrap();
    assert!(!replay.warnings.is_empty());
    let given = &faults_given(&shop)[0];
    assert!(given.ends_with("|end 1"), "{given}");
}

#[test]
fn a_projects_seed_from_the_point_is_run_once_more_after_a_wrong_stop() {
    let (shop, request) = branching("cb-branch-again", PointAt::Branches(5000));
    let good = "timeline exit_odd";
    let mut starts = vec!["user timeline"];
    starts.extend([good; 3]);
    starts.extend(["timeline exit_odd wrong_stop", good]);
    from_now(&shop, &starts);
    let before = shop.rig.trials().len();
    let out = branch(&shop, &request, 2);
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    use ReportedVerdict::{Pass, Violation};
    assert_eq!(verdicts, [(200, Pass), (201, Violation)], "{:?}", out.error);
    let seeds = &shop.rig.trials()[before + 3..];
    assert_eq!(seeds.len(), 3, "{seeds:?}");
    // From the save at the point, not from the one before the trial.
    for (line, seed) in seeds.iter().zip([200, 200, 201]) {
        let start = format!("seed={seed} from=400000 look=1 ");
        assert!(line.starts_with(&start), "{line}");
    }
}

#[test]
fn a_projects_seed_from_the_point_has_no_third_go() {
    let (shop, request) = branching("cb-branch-twice", PointAt::Branches(5000));
    let (good, bad) = ("timeline exit_odd", "timeline exit_odd wrong_stop");
    from_now(&shop, &["user timeline", good, good, good, bad, bad, good]);
    let before = shop.rig.trials().len();
    let out = branch(&shop, &request, 2);
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    use ReportedVerdict::{Infra, Violation};
    assert_eq!(verdicts, [(200, Infra), (201, Violation)], "{out:?}");
    let why = &out.trial_log[0].reason;
    assert!(why.contains("did not stop at the count"), "{why}");
    let seeds = &shop.rig.trials()[before + 3..];
    assert_eq!(seeds.len(), 3, "two goes of 200 and one of 201: {seeds:?}");
}

#[test]
fn a_replay_and_a_rerun_of_a_projects_finding_have_one_second_go_after_a_wrong_stop() {
    let shop = shop("cb-replay-again");
    known_host(&shop.rig);
    let (starts, fails, wrong) = ("user", "user exit=1", "user exit=1 wrong_stop");
    shop.rig.modes(&[starts, fails]);
    shop.rig
        .events(&["HS_SVC 2 check", "O2 order 17 was paid twice"]);
    let backend = shop.backend().with_build("build one");
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();

    for (goes, reproduced) in [([wrong, fails], true), ([wrong, wrong], false)] {
        shop.rig.forget_calls();
        shop.rig.modes(&[starts, goes[0], goes[1], fails]);
        let replay = backend.replay(&shop.spec, &bundle).unwrap();
        assert_eq!(replay.reproduced, reproduced, "{replay:?}");
        assert_eq!(replay.inconclusive.is_none(), reproduced, "{replay:?}");
        let said = replay.warnings.join("\n");
        assert!(said.contains("It is run once more"), "{said}");
        assert_eq!(shop.rig.start_words().len(), 3, "the prepare and two goes");
    }

    // In a confirmation the second of three reruns has one, and the record of that check alone says so.
    shop.rig.forget_calls();
    shop.rig.modes(&[starts, fails, wrong, fails, fails, fails]);
    let checks = backend
        .confirm(
            &shop.spec,
            None,
            &bundle,
            &ConfirmRequest::default(),
            &mut |_| true,
        )
        .unwrap();
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
        let goes = check.detail.get("second_goes").map(String::as_str);
        let rerun = check.kind == CheckKind::SameSeedRerun;
        assert_eq!(goes, rerun.then_some("1"), "{check:?}");
    }
    assert!(checks.iter().any(|c| c.kind == CheckKind::SameSeedRerun));
    let started = shop.rig.start_words().len();
    assert_eq!(
        started, 6,
        "the prepare, three reruns, the replay and one more"
    );
}

/// A project with faults on a host that is known, whose first run has found something: its bundle, and the faults that the seed had.
fn found_with_faults(name: &str, without: bool) -> (Shop, DhyveBackend, Bundle, String) {
    let shop = with_faults(shop(name), "level = \"high\"");
    known_host(&shop.rig);
    shop.rig.modes(&["user", "user exit=1"]);
    let backend = shop.backend().with_build("build one");
    let request = RunRequest::new("shop", 100).leaving_out_faults(without);
    let out = shop.run_as(&backend, request, 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    let mut given = faults_given(&shop);
    assert_eq!(given.len(), 1);
    (shop, backend, bundle, given.remove(0))
}

#[test]
fn a_finding_with_faults_is_run_again_with_the_faults_of_its_seed() {
    let (mut shop, backend, bundle, given) = found_with_faults("cb-faults-again", false);
    assert!(given.starts_with("seed=100 ") && given.contains("|fault 1 "));
    shop.rig.forget_calls();
    let replay = backend.replay(&shop.spec, &bundle).unwrap();
    assert!(replay.reproduced, "{replay:?}");
    assert_eq!(faults_given(&shop), vec![given.clone(); 2]);

    let fixed_file = shop.rig.root.join("fixed.hspack");
    let fixed_pack = TestPack::shop().change_service(1, |web| web.env.push("FIXED=1".into()));
    let mut fixed = control_with(&shop, &fixed_pack);
    let req = ConfirmRequest {
        control: Some("fixed".into()),
        ..ConfirmRequest::default()
    };
    let checks_with = |control: &TargetSpec| {
        shop.rig.forget_calls();
        let (starts, fails) = ("user", "user exit=1");
        shop.rig
            .modes(&[starts, fails, fails, fails, fails, starts]);
        backend
            .confirm(&shop.spec, Some(control), &bundle, &req, &mut |_| true)
            .unwrap()
    };
    let checks = checks_with(&fixed);
    let states: Vec<_> = checks.iter().map(|c| c.status).collect();
    assert_eq!(states, [CheckStatus::Pass; 3], "{checks:?}");
    let all = faults_given(&shop);
    assert_eq!(
        all.len(),
        2 + 4 + 3,
        "the reruns, the replay and the control"
    );
    assert!(all.iter().all(|g| *g == given), "{all:?}");

    // A control without the faults, or with others, would show nothing.
    if let TargetKind::Compose { faults, .. } = &mut fixed.kind {
        *faults = None;
    }
    let control = checks_with(&fixed).pop().unwrap();
    assert_eq!(control.status, CheckStatus::Inconclusive);
    assert!(
        format!("{control:?}").contains("set of faults differs"),
        "{control:?}"
    );
    let cut_off = TestPack::shop().change_service(1, |web| web.nets.clear());
    std::fs::write(&fixed_file, cut_off.bytes()).unwrap();
    if let (TargetKind::Compose { faults, .. }, TargetKind::Compose { faults: own, .. }) =
        (&mut fixed.kind, &shop.spec.kind)
    {
        faults.clone_from(own);
    }
    let control = checks_with(&fixed).pop().unwrap();
    assert_eq!(control.status, CheckStatus::Inconclusive);
    assert!(
        format!("{control:?}").contains("this seed has other faults in the control"),
        "{control:?}"
    );

    // Other settings are another program.
    for table in [None, Some("level = \"low\"")] {
        if let TargetKind::Compose { faults, .. } = &mut shop.spec.kind {
            *faults = table.map(faults_of);
        }
        let refused = backend.replay(&shop.spec, &bundle).unwrap_err().to_string();
        assert!(
            refused.contains("the faults that the target asks for"),
            "{refused}"
        );
    }
}

#[test]
fn a_finding_without_its_faults_is_run_again_without_them() {
    let (shop, backend, bundle, given) = found_with_faults("cb-faults-out-again", true);
    assert!(given.ends_with("|end 0"), "{given}");
    shop.rig.forget_calls();
    assert!(backend.replay(&shop.spec, &bundle).unwrap().reproduced);
    assert_eq!(faults_given(&shop), vec![given; 2]);
}

#[test]
fn seeds_that_run_at_once_or_a_second_time_have_their_own_faults() {
    let sweep = |name: &str, at_once: u32, modes: &[&str]| {
        let mut shop = with_faults(shop(name), "level = \"high\"");
        known_host(&shop.rig);
        shop.rig.host.seeds_at_once = at_once;
        shop.rig.modes(modes);
        let request = RunRequest::new("shop", 1).with_mode(RunMode::Sweep);
        let out = shop.run_as(&shop.backend(), request, 4);
        let verdicts: Vec<_> = out.trial_log.iter().map(|t| t.verdict).collect();
        assert_eq!(verdicts, [ReportedVerdict::Pass; 4], "{:?}", out.error);
        let mut given = faults_given(&shop);
        given.sort();
        given
    };
    let one = sweep("cb-faults-one", 1, &["user"]);
    assert_eq!(one.len(), 4);
    assert_eq!(sweep("cb-faults-three", 3, &["user"]), one);
    let twice = ["user", "user", "user wrong_stop", "user"];
    let mut again = sweep("cb-faults-twice", 1, &twice);
    assert_eq!(again.len(), 5);
    again.dedup();
    assert_eq!(again, one);
}

#[test]
fn a_test_that_never_asks_is_counted_when_seeds_run_at_once_too() {
    let mut shop = with_faults(
        shop("cb-faults-asked-3"),
        "level = \"high\"\nstart = \"asked\"",
    );
    known_host(&shop.rig);
    shop.rig.host.seeds_at_once = 3;
    shop.rig.modes(&["user", "user no_faults"]);
    let request = RunRequest::new("shop", 1).with_mode(RunMode::Sweep);
    let out = shop.run_as(&shop.backend(), request, 4);
    assert_eq!(out.trial_log.len(), 4);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    assert!(
        out.warnings[0].starts_with("In 4 of 4 trials there were NO faults"),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_finding_with_a_quiet_time_is_found_again_and_another_start_is_refused() {
    let mut shop = with_faults(
        shop("cb-quiet-again"),
        "level = \"high\"\nstart = \"asked\"",
    );
    known_host(&shop.rig);
    shop.rig.events(&[
        "HS_SVC 2 check",
        "HS_EVENT 1 1000000000 go - -",
        "HS_EVENT 2 1000000100 quiet - -",
    ]);
    shop.rig.modes(&["user", "user no_faults exit=1"]);
    let backend = shop.backend().with_build("build one");
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    shop.rig.forget_calls();
    let again = backend.replay(&shop.spec, &bundle).unwrap();
    assert!(again.reproduced, "{again:?}");
    if let TargetKind::Compose { faults, .. } = &mut shop.spec.kind {
        *faults = Some(faults_of("level = \"high\""));
    }
    let refused = backend.replay(&shop.spec, &bundle).unwrap_err().to_string();
    assert!(
        refused.contains("the faults that the target asks for"),
        "{refused}"
    );
}

/// Confirms the finding of `found_with_faults` and looks for the faults it needs in at most `runs` runs; `trials` says how each trial
/// after the prepare goes, the last one for all that follow. Gives the check and the faults that each of its runs had.
fn needed_faults(
    (shop, backend, bundle): (&Shop, &DhyveBackend, &Bundle),
    runs: u32,
    trials: &[&str],
) -> (CheckResult, Vec<Vec<u8>>) {
    shop.rig.forget_calls();
    let before = faults_given(shop).len();
    shop.rig.modes(&[&["user"], trials].concat());
    let req = ConfirmRequest {
        needed_faults: Some(runs),
        reruns: 1,
        ..ConfirmRequest::default()
    };
    let checks = backend.confirm(&shop.spec, None, bundle, &req, &mut |_| true);
    let mut checks = checks.unwrap();
    assert_eq!(checks.len(), 3, "{checks:?}");
    let starts = shop.rig.start_words().len();
    let given = faults_given(shop);
    let numbers = |line: &String| {
        let faults = line.split('|').filter_map(|l| l.strip_prefix("fault "));
        let number = |l: &str| l.split(' ').next().unwrap().parse().unwrap();
        faults.map(number).collect::<Vec<u8>>()
    };
    // The rerun and the replay come first. The prepare, which is given no faults, is not among them.
    let own: Vec<Vec<u8>> = given[before + 2..].iter().map(numbers).collect();
    assert_eq!(starts, 3 + own.len(), "one start was made for all of them");
    (checks.pop().unwrap(), own)
}

fn detail<'a>(check: &'a CheckResult, key: &str) -> &'a str {
    check.detail.get(key).map_or("", String::as_str)
}

#[test]
fn the_faults_that_a_finding_needs_are_found_by_running_its_seed_with_fewer() {
    let (shop, backend, bundle, given) = found_with_faults("cb-needed", false);
    let case = (&shop, &backend, &bundle);
    let all: Vec<u8> = (1..=given.matches("|fault ").count() as u8).collect();
    assert!(all.len() >= 3, "{given}");
    let last = all.len();
    let two = format!("user exit=1 exit_needs=2,{last}");
    let (check, runs) = needed_faults(case, 100, &[&two]);
    assert_eq!(check.kind, CheckKind::NeededFaults);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_eq!(detail(&check, "faults_left"), format!("2, {last}"));
    assert!(detail(&check, "shows").contains("does not show that they are its cause"));
    assert!(
        detail(&check, "faults").starts_with("fault 2: "),
        "{check:?}"
    );
    assert_eq!(runs[0], all);
    assert!(runs[1].is_empty());
    let left = vec![2, last as u8];
    assert!(runs.contains(&left) && runs.contains(&vec![2]) && runs.contains(&left[1..].to_vec()));
    assert_eq!(check.counts.total() as usize, runs.len());
    assert_eq!(
        detail(&check, "runs"),
        format!("{} of at most 100", runs.len())
    );

    // It fails without any of them.
    let (check, runs) = needed_faults(case, 100, &["user exit=1"]);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_eq!(detail(&check, "faults_left"), "none");
    assert!(detail(&check, "shows")
        .contains("failed in the same way without these faults too, in this trial"));
    assert_eq!(runs, [all, vec![]]);
}

#[test]
fn needed_faults_without_a_whole_answer_are_no_pass() {
    let (shop, backend, bundle, _) = found_with_faults("cb-needed-open", false);
    let case = (&shop, &backend, &bundle);
    let fails = "user exit=1";
    // Out of runs: what is left still failed, and nothing more is claimed.
    let (check, runs) = needed_faults(case, 3, &["user exit=1 exit_needs=2"]);
    assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    assert_eq!(runs.len(), 3);
    assert!(detail(&check, "stopped").contains("limit on runs"));
    assert!(detail(&check, "shows").contains("some of them may not be"));
    // The seed does not fail again with all of them.
    let (check, runs) = needed_faults(case, 100, &[fails, fails, "user"]);
    assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    assert_eq!(runs.len(), 1);
    assert!(
        detail(&check, "inconclusive").contains("did not fail in the same way with all its faults")
    );
    assert!(!check.detail.contains_key("shows"), "{check:?}");
    // No run has an end.
    let (check, _) = needed_faults(case, 100, &[fails, fails, "user no_exit"]);
    assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    assert!(!detail(&check, "no_answer").is_empty(), "{check:?}");
    assert!(!check.detail.contains_key("faults_left"), "{check:?}");
    // With fewer faults it fails, but otherwise: that is not this failure.
    let (check, _) = needed_faults(case, 100, &[fails, fails, fails, "user exit=3"]);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_ne!(detail(&check, "faults_left"), "none");
    assert!(
        detail(&check, "failed_otherwise").contains("in another way"),
        "{check:?}"
    );
}

/// A run without an answer on the way does not spoil an answer that is whole without it, and it is counted.
#[test]
fn a_whole_answer_stays_one_when_a_run_on_the_way_gave_none() {
    let (shop, backend, bundle, _) = found_with_faults("cb-needed-gap", false);
    let needs = "user exit=1 exit_needs=2";
    let trials = [needs, needs, needs, needs, "user no_exit", needs];
    let (check, runs) = needed_faults((&shop, &backend, &bundle), 100, &trials);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_eq!(detail(&check, "faults_left"), "2");
    assert_eq!((check.counts.failed, check.counts.inconclusive), (0, 1));
    assert_eq!(check.counts.passed as usize, runs.len() - 1);
    assert!(
        detail(&check, "no_answer").starts_with("1 of the runs"),
        "{check:?}"
    );
}

/// Stopped while a run goes on, the search ends with what the runs before it showed, and that run is not among them.
#[test]
fn a_stop_is_heard_while_the_needed_faults_are_looked_for() {
    let (shop, _, bundle, _) = found_with_faults("cb-needed-stop", false);
    let listening = Timings {
        listen_every: Duration::from_millis(200),
        ..quick()
    };
    let host = shop.rig.host.clone();
    let backend = DhyveBackend::with_settings(host, listening, tiny_bounds());
    let backend = backend.with_build("build one");
    let req = ConfirmRequest {
        needed_faults: Some(100),
        reruns: 1,
        ..ConfirmRequest::default()
    };
    // The rerun and the replay come first, then as many runs of the search as are to end before the stop.
    for whole in [0, 2] {
        shop.rig.forget_calls();
        let fails = vec!["user exit=1 exit_needs=2"; 2 + whole];
        shop.rig
            .modes(&[&["user"], &fails[..], &["user hang"]].concat());
        let hangs = 1 + fails.len() + 1;
        let mut asked = None;
        let checks = backend.confirm(&shop.spec, None, &bundle, &req, &mut |p| {
            let goes_on = p.message.starts_with("running the seed: ");
            if goes_on && shop.rig.start_words().len() == hangs {
                asked.get_or_insert_with(Instant::now);
            }
            asked.is_none()
        });
        let took = asked.expect("nothing said that the run goes on").elapsed();
        assert!(took < Duration::from_secs(AMPLE_SECS / 2), "{took:?}");
        let check = checks.unwrap().pop().unwrap();
        assert_eq!(check.kind, CheckKind::NeededFaults);
        assert_eq!(shop.rig.start_words().len(), hangs, "nothing came after it");
        if whole == 0 {
            assert_eq!(check.status, CheckStatus::Skipped, "{check:?}");
            assert_eq!(detail(&check, "skipped"), "cancelled");
            continue;
        }
        assert_eq!(check.counts.passed as usize, whole, "{check:?}");
        assert_eq!(check.counts.inconclusive, 0, "{check:?}");
        assert_eq!(detail(&check, "stopped"), "cancelled");
        assert_eq!(detail(&check, "runs"), "2 of at most 100");
        assert!(!check.detail.contains_key("no_answer"), "{check:?}");
    }
}

#[test]
fn needed_faults_are_not_looked_for_where_there_were_none() {
    let (shop, backend, bundle, _) = found_with_faults("cb-needed-none", true);
    shop.rig.forget_calls();
    let req = ConfirmRequest {
        needed_faults: Some(10),
        ..ConfirmRequest::default()
    };
    let refused = backend.confirm(&shop.spec, None, &bundle, &req, &mut |_| true);
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("needed none of them"), "{refused}");
    assert!(shop.rig.start_words().is_empty());
}

#[test]
fn the_needed_faults_are_looked_for_among_those_that_the_bundle_holds() {
    let (shop, backend, mut bundle, _) = found_with_faults("cb-needed-held", false);
    let key = "fault_plan.100";
    let drawn = Schedule::parse(bundle.params[key].as_bytes()).unwrap();
    let held = drawn.keeping(|f| f.number != 1);
    bundle.params.insert(key.into(), held.to_text());
    let case = (&shop, &backend, &bundle);
    let (check, runs) = needed_faults(case, 100, &["user exit=1 exit_needs=2"]);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_eq!(detail(&check, "faults_left"), "2");
    let numbers: Vec<u8> = held.faults().iter().map(|f| f.number).collect();
    assert_eq!(runs[0], numbers);
    assert!(runs.iter().all(|run| !run.contains(&1)), "{runs:?}");
    assert!(detail(&check, "faults_of_bundle").contains("would draw other faults"));
}

#[test]
fn the_needed_faults_of_a_finding_of_a_branch_are_refused_before_anything_starts() {
    let (shop, request) = branching_with_faults("cb-needed-branch", 1800);
    let bundle = found_by_a_branch(&shop, &request);
    let starts = shop.rig.start_words().len();
    let req = ConfirmRequest {
        needed_faults: Some(10),
        ..ConfirmRequest::default()
    };
    let refused = shop
        .backend()
        .confirm(&shop.spec, None, &bundle, &req, &mut |_| true);
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("chosen moment"), "{refused}");
    assert!(refused.contains("nothing was run"), "{refused}");
    assert_eq!(shop.rig.start_words().len(), starts);
}

/// What was asked to stop says how far it came, and starts nothing more.
#[test]
fn looking_for_needed_faults_can_be_stopped() {
    let (shop, backend, bundle, _) = found_with_faults("cb-needed-stop", false);
    shop.rig.forget_calls();
    shop.rig.modes(&["user", "user exit=1 exit_needs=2"]);
    let req = ConfirmRequest {
        needed_faults: Some(100),
        reruns: 1,
        ..ConfirmRequest::default()
    };
    let mut tell = |p: Progress| !p.message.starts_with("needed faults 2 ");
    let checks = backend.confirm(&shop.spec, None, &bundle, &req, &mut tell);
    let check = checks.unwrap().pop().unwrap();
    assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    assert_eq!(check.counts.total(), 2);
    assert_eq!(detail(&check, "stopped"), "cancelled");
}

#[test]
fn a_crash_that_a_service_tells_of_is_a_finding_and_can_be_switched_off() {
    let mut shop = shop("cb-crash");
    shop.rig.events(&[
        "HS_SVC 2 check",
        "E0 panic: boom",
        "E0",
        "E0 goroutine 7 [running]:",
    ]);
    let out = shop.run(1);
    let failure = out.failure.as_ref().expect("a finding");
    assert!(
        failure.message.contains("service db printed a Go panic"),
        "{failure:?}"
    );
    let with_all = params(&out);
    assert!(with_all.contains_key("service_crash.db") && !with_all.contains_key("checks_off"));

    let off = "[target.a]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"p\"\n[target.a.checks]\ngo_panic = false\n";
    let config = hairspring_engine::config::Config::parse(off).unwrap();
    if let TargetKind::Compose { checks, .. } = &mut shop.spec.kind {
        *checks = config.targets["a"].kind.checks();
    }
    let backend = shop.backend();
    let out = shop.run_as(&backend, RunRequest::new("shop", 100), 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(backend
        .notices()
        .join("\n")
        .contains("switched off for this target: go_panic"));
}
