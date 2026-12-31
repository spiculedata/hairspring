//! Compose projects through the backend against the fake VM programs: what the guest is given, what the run says when the
//! services do not get ready, and what each kind of trial comes out as.
mod common;
use common::{quick, tiny_bounds, Rig};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::test_pack::{TestFile, TestPack};
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, RunRequest};
use hairspring_engine::config::{Budget, TargetKind, TargetSpec};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;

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
            trial_timeout_secs: Some(2),
            ready_timeout_secs: None,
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
        *ready_timeout_secs = std::num::NonZeroU16::new(2);
    }
    shop.rig.modes(&["user never_ready"]);
    shop.rig
        .put_pre_ready(&["HS_SVC 0 db", "O0 replaying the journal"]);
    let said = shop.error();
    assert!(said.contains("not ready within 2 seconds"), "{said}");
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
