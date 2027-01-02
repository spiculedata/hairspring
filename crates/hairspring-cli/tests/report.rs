//! The report of a run from the server is, to the byte, the one that `hairspring test` writes.
use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_server::{start, Auth, ServerConfig};
use hairspring_service::Service;
use hairspring_store::SqliteStore;
use std::process::Command;
use std::sync::Arc;

#[test]
fn the_servers_report_is_the_one_the_command_line_writes() {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-report-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, seed) in [("lock-lease", "7"), ("pubsub-atomic", "1")] {
        for (format, kind) in [
            ("junit", "application/xml"),
            ("sarif", "application/sarif+json"),
        ] {
            let db = dir.join(format!("{name}-{format}.db"));
            let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
                .args([
                    "--db",
                    &db.to_string_lossy(),
                    "test",
                    name,
                    "--seed",
                    seed,
                    "--format",
                    format,
                ])
                .current_dir(&dir)
                .env_remove("HAIRSPRING_DATABASE_URL")
                .output()
                .unwrap();
            let written = String::from_utf8(o.stdout).unwrap();
            assert!(written.contains("hairspring"), "{written}");

            let registry = Arc::new(default_registry());
            let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
            let svc = Service::new(Arc::new(SqliteStore::open(&db).unwrap()));
            let run = svc.list_runs(1).unwrap()[0].id.clone();
            let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), Auth::open());
            config.embedded_workers = 0;
            let server = start(config, svc, engine).unwrap();
            let url = format!(
                "http://{}/api/runs/{run}/report?format={format}",
                server.addr()
            );
            let mut answer = ureq::get(url).call().expect("the report is served");
            assert!(answer.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with(kind));
            assert_eq!(
                answer.body_mut().read_to_string().unwrap(),
                written,
                "{name} {format}"
            );
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}
