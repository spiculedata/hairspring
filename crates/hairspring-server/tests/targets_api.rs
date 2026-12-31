//! `GET /api/targets` reads a file for a target that starts several services. A slow disk must hold up that answer only.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::backend_info::TargetService;
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, ServerConfig};
use hairspring_service::Service;
use hairspring_store::SqliteStore;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// More than the threads that serve requests.
const LISTINGS: usize = 12;
const PATIENCE: Duration = Duration::from_secs(20);

/// Answers what services a target has only when it is let go.
struct SlowDisk {
    asked: Mutex<Sender<()>>,
    go: Arc<(Mutex<bool>, Condvar)>,
}

impl Backend for SlowDisk {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        kind.backend_id() == "dhyve"
    }
    fn services(&self, _: &TargetSpec) -> Option<Vec<TargetService>> {
        let _ = self.asked.lock().unwrap().send(());
        let (go, changed) = &*self.go;
        let held = go.lock().unwrap();
        drop(changed.wait_timeout_while(held, PATIENCE, |go| !*go));
        None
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

fn status(url: &str, patience: Duration) -> Result<u16, ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(patience))
        .build()
        .into();
    Ok(agent.get(url).call()?.status().as_u16())
}

#[test]
fn a_slow_listing_does_not_hold_up_other_requests() {
    let config =
        "[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"/srv/shop.hspack\"\n";
    let (asked, was_asked) = channel();
    let go = Arc::new((Mutex::new(false), Condvar::new()));
    let engine = Engine::new(Arc::new(default_registry()), Config::parse(config).unwrap())
        .with_backend(Arc::new(SlowDisk {
            asked: Mutex::new(asked),
            go: go.clone(),
        }));
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), Auth::open());
    cfg.embedded_workers = 0;
    let service = Service::new(Arc::new(SqliteStore::open_in_memory().unwrap()));
    let server = start(cfg, service, engine).unwrap();
    let url = |path: &str| format!("http://{}{path}", server.addr());

    let listings: Vec<_> = (0..LISTINGS)
        .map(|_| {
            let url = url("/api/targets");
            std::thread::spawn(move || status(&url, 2 * PATIENCE))
        })
        .collect();
    was_asked.recv_timeout(PATIENCE).unwrap();
    // Time for the others to get as far.
    std::thread::sleep(Duration::from_millis(500));
    let health = status(&url("/api/health"), PATIENCE / 4);
    *go.0.lock().unwrap() = true;
    go.1.notify_all();
    assert_eq!(health.unwrap(), 200);
    for listing in listings {
        assert_eq!(listing.join().unwrap().unwrap(), 200);
    }
}
