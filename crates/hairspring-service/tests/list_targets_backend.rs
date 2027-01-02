//! The target listing names each target's backend, and a run records the same name.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::backend_info::{BackendLimits, TargetService, WaitUntil, WaitsFor};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::erased::Registry;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_service::{Service, StartRun};
use hairspring_store::{SqliteStore, Store};
use std::sync::Arc;

const CONFIG: &str = "[target.plain]\nkind = \"process\"\ncommand = [\"/bin/true\"]\n\
    [target.named]\nkind = \"process\"\ncommand = [\"/bin/true\"]\nbackend = \"hermit\"\n";

fn setup() -> (Service, Engine) {
    let engine = Engine::new(Arc::new(Registry::new()), Config::parse(CONFIG).unwrap());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    (Service::new(store), engine)
}

#[test]
fn a_process_target_is_listed_under_hermit_whether_or_not_it_names_it() {
    let (svc, engine) = setup();
    let listed = svc.list_targets(&engine);
    assert_eq!(listed.len(), 2);
    for target in &listed {
        assert_eq!(target.kind, "process");
        assert_eq!(target.backend, "hermit", "{}", target.name);
    }
}

#[test]
fn capabilities_are_unknown_when_this_engine_has_no_backend_for_the_target() {
    let (svc, engine) = setup();
    assert!(svc
        .list_targets(&engine)
        .iter()
        .all(|t| t.capabilities.is_none()));
}

#[test]
fn a_run_records_the_backend_the_listing_names() {
    let (svc, engine) = setup();
    for name in ["plain", "named"] {
        let run = svc
            .start_run(
                &engine,
                &StartRun {
                    target: name.into(),
                    seed: Some(1),
                    budget: None,
                },
            )
            .unwrap();
        assert_eq!(run.backend, "hermit", "{name}");
    }
}

const DHYVE: &str = "[target.plain]\nkind = \"process\"\ncommand = [\"/bin/true\"]\n\
    [target.vm]\nkind = \"process\"\ncommand = [\"/bin/app\"]\nbackend = \"dhyve\"\nrootfs = \"/srv/private-root\"\n\
    [target.big]\nkind = \"process\"\ncommand = [\"/bin/app\"]\nbackend = \"dhyve\"\nrootfs = \"/srv/private-root\"\n\
    memory_mib = 1024\nbranch_limit = 2000000000\ncheckpoint_at = \"ready\"\nready_timeout_secs = 60\n";

#[test]
fn only_a_dhyve_target_lists_its_machine_settings_with_the_defaults_filled_in() {
    let engine = Engine::new(Arc::new(Registry::new()), Config::parse(DHYVE).unwrap());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let listed = serde_json::to_value(Service::new(store).list_targets(&engine)).unwrap();
    let of = |name: &str| {
        let all = listed.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap().clone()
    };
    assert!(of("plain").get("dhyve").is_none());
    assert_eq!(
        of("vm")["dhyve"],
        serde_json::json!({"memory_mib": 256, "branch_limit": 4_000_000_000_u64, "checkpoint_at": "start"})
    );
    assert_eq!(
        of("big")["dhyve"],
        serde_json::json!({"memory_mib": 1024, "branch_limit": 2_000_000_000_u64, "checkpoint_at": "ready", "ready_timeout_secs": 60})
    );
    assert!(
        !listed.to_string().contains("private-root"),
        "no host path is listed"
    );
}

/// A backend that states how long a confirmation takes, or does not.
struct Stated(Option<u64>);

impl Backend for Stated {
    fn id(&self) -> &'static str {
        "hermit"
    }
    fn limits(&self) -> BackendLimits {
        BackendLimits {
            default_confirm_seconds: self.0,
            max_confirm_seconds: self.0,
            ..BackendLimits::default()
        }
    }
    fn supports(&self, _: &TargetKind) -> bool {
        true
    }
    fn run(
        &self,
        _: &TargetSpec,
        _: &RunRequest,
        _: Budget,
        _: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        unreachable!("not used")
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        unreachable!("not used")
    }
}

#[test]
fn a_target_lists_how_long_a_confirmation_takes_only_when_its_backend_states_it() {
    for stated in [None, Some(1_800)] {
        let engine = Engine::new(Arc::new(Registry::new()), Config::parse(CONFIG).unwrap())
            .with_backend(Arc::new(Stated(stated)));
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
        let listed = serde_json::to_value(Service::new(store).list_targets(&engine)).unwrap();
        assert_eq!(
            listed[0].get("confirm_wall_secs").and_then(|v| v.as_u64()),
            stated,
            "{listed}"
        );
        assert_eq!(
            listed[0].get("confirm_wall_secs").is_some(),
            stated.is_some()
        );
    }
}

/// A backend that knows the services of a Compose target, and must not run anything.
struct KnowsServices;

impl Backend for KnowsServices {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        kind.backend_id() == "dhyve"
    }
    fn services(&self, spec: &TargetSpec) -> Option<Vec<TargetService>> {
        matches!(spec.kind, TargetKind::Compose { .. }).then(|| {
            vec![TargetService {
                name: "web".into(),
                test: false,
                networks: vec!["back".into()],
                after: vec![WaitsFor {
                    service: "db".into(),
                    until: WaitUntil::Healthy,
                }],
            }]
        })
    }
    fn run(
        &self,
        _: &TargetSpec,
        _: &RunRequest,
        _: Budget,
        _: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        unreachable!("a listing runs nothing")
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        unreachable!("a listing runs nothing")
    }
}

#[test]
fn a_target_lists_its_services_when_its_backend_is_here_and_knows_them() {
    let config = format!(
        "{DHYVE}[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"/srv/private-root/shop.hspack\"\n"
    );
    let engine = || Engine::new(Arc::new(Registry::new()), Config::parse(&config).unwrap());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let svc = Service::new(store);
    let listed = |engine: &Engine| serde_json::to_value(svc.list_targets(engine)).unwrap();
    let of = |listed: &serde_json::Value, name: &str| {
        let all = listed.as_array().unwrap();
        all.iter().find(|t| t["name"] == name).unwrap().clone()
    };
    let here = listed(&engine().with_backend(Arc::new(KnowsServices)));
    assert_eq!(
        of(&here, "shop")["services"],
        serde_json::json!([{"name": "web", "networks": ["back"], "after": [{"service": "db", "until": "healthy"}]}])
    );
    assert!(of(&here, "vm").get("services").is_none());
    assert!(!here.to_string().contains("private-root"));
    assert!(of(&listed(&engine()), "shop").get("services").is_none());
}

#[test]
fn a_target_says_itself_whether_it_has_moments_and_commands_and_its_machine_settings_say_so_too() {
    let vm = "kind = \"process\"\ncommand = [\"/bin/app\"]\nbackend = \"dhyve\"\nrootfs = \"r\"\n";
    let shop = "kind = \"compose\"\nbackend = \"dhyve\"\npack = \"p.hspack\"\n";
    let config = format!(
        "{CONFIG}[target.vm]\n{vm}[target.vm-on]\n{vm}branch_points = true\n[target.shop-on]\n{shop}branch_points = true\n"
    );
    let engine = Engine::new(Arc::new(Registry::new()), Config::parse(&config).unwrap());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    for target in Service::new(store).list_targets(&engine) {
        let on = target.name.ends_with("-on");
        let said = serde_json::to_value(&target).unwrap();
        for field in ["branch_points", "commands"] {
            // Left out means no, as before the fields existed.
            let want = on.then_some(serde_json::Value::Bool(true));
            assert_eq!(said.get(field), want.as_ref(), "{} {field}", target.name);
        }
        assert_eq!(said.pointer("/dhyve/branch_points").is_some(), on);
    }
}
