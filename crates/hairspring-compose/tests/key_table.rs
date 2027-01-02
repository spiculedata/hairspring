//! What each key of a Compose project is answered with. The projects are written as `docker compose config --format json`
//! prints them.
use hairspring_compose::Report;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const PROJECT: &str = "/project";

/// A check on a computer where only the variable `SET` has a value.
fn check(project: &Value, dir: &Path) -> Result<Report, String> {
    hairspring_compose::check(project, dir, &BTreeSet::from(["SET".to_string()]))
}

fn answer(project: Value) -> Report {
    check(&project, Path::new(PROJECT)).expect("a project")
}

/// One service `web` with an image and the given key.
fn service_with(key: &str, value: Value) -> Report {
    let mut project = json!({"name": "p", "services": {"web": {"image": "web:dev"}}});
    project["services"]["web"][key] = value;
    answer(project)
}

fn refusals(report: &Report) -> Vec<String> {
    report.refusals.iter().map(|l| l.to_string()).collect()
}

fn notices(report: &Report) -> Vec<String> {
    report.notices.iter().map(|l| l.to_string()).collect()
}

fn assert_taken(key: &str, value: Value) {
    let report = service_with(key, value.clone());
    assert!(
        report.refusals.is_empty() && report.notices.is_empty(),
        "{key} = {value}: {report:?}"
    );
}

fn assert_notice(key: &str, value: Value, named: &str) {
    let report = service_with(key, value.clone());
    assert_eq!(refusals(&report), [""; 0], "{key} = {value}");
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{key} = {value}: {lines:?}");
    let start = format!("service web: `{named}`");
    assert!(lines[0].starts_with(&start), "{key}: {lines:?}");
}

fn assert_refused(key: &str, value: Value, named: &str) {
    let lines = refusals(&service_with(key, value.clone()));
    assert_eq!(lines.len(), 1, "{key} = {value}: {lines:?}");
    let start = format!("service web: `{named}`");
    assert!(lines[0].starts_with(&start), "{key}: {lines:?}");
}

/// A new folder for one test, removed at its end.
struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("hs-compose-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap(); // fails if somebody else has made it
    Folder(dir.canonicalize().unwrap())
}

fn bind(source: &Path, make: bool) -> Value {
    let options = if make {
        json!({"create_host_path": true})
    } else {
        json!({})
    };
    json!({"name": "p", "services": {"web": {"image": "i", "volumes": [
        {"type": "bind", "source": source, "target": "/data", "bind": options}
    ]}}})
}

#[test]
fn ordinary_keys_are_taken_without_a_word() {
    assert_taken("command", json!(["serve"]));
    assert_taken("entrypoint", json!([]));
    assert_taken("working_dir", json!("/app"));
    assert_taken("environment", json!({"A": "1", "EMPTY": ""}));
    assert_taken("hostname", json!("web"));
    assert_taken("user", json!("1000:1000"));
    assert_taken("tmpfs", json!(["/run"]));
    assert_taken("read_only", json!(true));
    assert_taken("init", json!(true));
    assert_taken("container_name", json!("web-1"));
    assert_taken("profiles", json!(["test"]));
    assert_taken("network_mode", json!("none"));
    assert_taken("networks", json!({"default": {"aliases": ["shop"]}}));
    assert_taken("scale", json!(1));
    assert_taken("mem_limit", json!("1073741824"));
    assert_taken("healthcheck", json!({"disable": true}));
    assert_taken(
        "healthcheck",
        json!({"test": ["CMD", "ok"], "timeout": "5s", "retries": 3, "start_period": "1s", "interval": "9s"}),
    );
    assert_taken(
        "secrets",
        json!([{"source": "s", "target": "/run/secrets/s"}]),
    );
}

#[test]
fn keys_without_an_effect_get_one_notice_each() {
    for (key, value) in [
        ("ports", json!([{"target": 80}])),
        ("expose", json!(["80"])),
        ("restart", json!("always")),
        ("pids_limit", json!(5)),
        ("ulimits", json!({"nofile": 5})),
        ("cpus", json!(0.5)),
        ("cpu_shares", json!(5)),
        ("cpuset", json!("0")),
        ("stop_signal", json!("SIGINT")),
        ("stop_grace_period", json!("10s")),
        ("logging", json!({"driver": "none"})),
        ("labels", json!({"a": "b"})),
        ("platform", json!("linux/amd64")),
        ("pull_policy", json!("always")),
        ("cap_drop", json!(["ALL"])),
        ("security_opt", json!(["no-new-privileges:true"])),
        ("dns", json!(["10.0.0.1"])),
        ("build", json!({"context": "/project"})),
        ("tty", json!(true)),
        ("stdin_open", json!(true)),
    ] {
        assert_notice(key, value, key);
    }
}

#[test]
fn keys_that_cannot_be_kept_are_refused() {
    for (key, value) in [
        ("privileged", json!(true)),
        ("cap_add", json!(["SYS_ADMIN"])),
        ("devices", json!(["/dev/kvm"])),
        ("gpus", json!([{"count": -1}])),
        ("sysctls", json!({"a": "b"})),
        ("volumes_from", json!(["db"])),
        ("pid", json!("host")),
        ("ipc", json!("service:db")),
        ("platform", json!("linux/arm64")),
        ("network_mode", json!("host")),
        ("network_mode", json!("service:db")),
        ("scale", json!(2)),
        ("shm_size", json!("67108864")),
        ("a_key_from_next_year", json!("x")),
    ] {
        assert_refused(key, value, key);
    }
}

#[test]
fn keys_inside_a_key_are_answered_too() {
    assert_notice(
        "healthcheck",
        json!({"test": ["CMD", "ok"], "start_interval": "1s"}),
        "healthcheck.start_interval",
    );
    assert_refused("healthcheck", json!({"new": 1}), "healthcheck.new");
    assert_notice(
        "deploy",
        json!({"replicas": 1, "resources": {"limits": {"memory": "5", "pids": 5}}, "placement": {}}),
        "deploy.resources.limits.pids",
    );
    assert_refused("deploy", json!({"replicas": 2}), "deploy.replicas");
    assert_refused("mem_limit", json!("half"), "mem_limit");
    for (key, value) in [("memory", json!("5")), ("cpus", json!("0.5"))] {
        assert_notice(
            "deploy",
            json!({"resources": {"reservations": {key: value}}}),
            &format!("deploy.resources.reservations.{key}"),
        );
    }
    assert_refused(
        "deploy",
        json!({"resources": {"reservations": {"devices": [{"capabilities": ["gpu"]}]}}}),
        "deploy.resources.reservations.devices",
    );
    assert_refused(
        "networks",
        json!({"default": {"ipv4_address": "10.0.0.5"}}),
        "networks.default.ipv4_address",
    );
    assert_refused("secrets", json!([{"source": "s", "new": 1}]), "secrets.new");
}

#[test]
fn an_order_of_start_is_taken_only_as_the_table_says() {
    for condition in [
        "service_started",
        "service_healthy",
        "service_completed_successfully",
    ] {
        assert_taken(
            "depends_on",
            json!({"db": {"condition": condition, "required": true}}),
        );
    }
    assert_refused(
        "depends_on",
        json!({"db": {"condition": "service_lucky"}}),
        "depends_on.db.condition",
    );
    assert_refused(
        "depends_on",
        json!({"db": {"condition": "service_started", "required": false}}),
        "depends_on.db.required",
    );
    assert_notice(
        "depends_on",
        json!({"db": {"condition": "service_started", "restart": true}}),
        "depends_on.db.restart",
    );
}

#[test]
fn an_unset_variable_that_is_passed_on_is_counted_and_nothing_of_it_is_shown() {
    let report = service_with(
        "environment",
        json!({"TOKEN": null, "PASSWORD": "hunter2", "B": null}),
    );
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("2 variables"), "{lines:?}");
    // A line of a key file can be taken for a name, so names are not shown either.
    assert!(!lines[0].contains("TOKEN"), "{lines:?}");
    assert!(!format!("{report:?}").contains("hunter2"));
}

#[test]
fn extra_names_are_taken_and_one_for_the_docker_host_leads_nowhere() {
    assert_taken("extra_hosts", json!(["other=10.0.0.1", "six=fe80::2"]));
    let gateway = json!(["host.docker.internal=host-gateway"]);
    assert_notice("extra_hosts", gateway, "extra_hosts");
    assert_refused("extra_hosts", json!(["other=elsewhere"]), "extra_hosts");
}

#[test]
fn the_size_and_mode_of_a_folder_in_memory_are_taken() {
    assert_taken("tmpfs", json!(["/run:size=64m,mode=1777", "/a", "/b:ro"]));
    assert_notice("tmpfs", json!(["/run:uid=5"]), "tmpfs");
    assert_refused("tmpfs", json!("/run"), "tmpfs");
}

#[test]
fn the_owner_of_a_secret_is_a_number() {
    let owned =
        |uid: &str| json!([{"source": "s", "target": "/run/secrets/s", "uid": uid, "gid": "5"}]);
    assert_taken("secrets", owned("103"));
    assert_refused("secrets", owned("app"), "secrets.uid");
}

#[test]
fn the_same_notice_for_several_services_is_one_line() {
    let report = answer(json!({"services": {
        "web": {"image": "a", "restart": "always"}, "db": {"image": "b", "restart": "always"}
    }}));
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("services db, web: `restart`"),
        "{lines:?}"
    );
    assert_eq!(report.services, ["db", "web"]);
}

#[test]
fn every_refusal_is_listed_not_only_the_first() {
    let report = answer(json!({"services": {
        "web": {"image": "a", "privileged": true, "pid": "host"}, "db": {"image": "b", "shm_size": "1"}
    }}));
    assert_eq!(report.refusals.len(), 3, "{report:?}");
}

#[test]
fn several_networks_are_taken() {
    let report = answer(json!({
        "networks": {"front": {"name": "p_front", "ipam": {}}, "back": {"name": "p_back", "driver": "bridge"}},
        "services": {"web": {"image": "a", "networks": {"front": null, "back": {"aliases": ["w"]}}},
                     "db": {"image": "b", "networks": {"back": null}}}
    }));
    assert_eq!(
        (report.refusals.len(), report.notices.len()),
        (0, 0),
        "{report:?}"
    );
}

#[test]
fn things_made_outside_the_project_are_refused() {
    for (kind, name) in [
        ("networks", "networks.x.external"),
        ("volumes", "volumes.x.external"),
        ("secrets", "secrets.x.external"),
        ("configs", "configs.x.external"),
    ] {
        let mut project = json!({"services": {"web": {"image": "a"}}});
        project[kind] = json!({"x": {"name": "x", "external": true}});
        let lines = refusals(&answer(project));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with(&format!("`{name}`")), "{lines:?}");
    }
}

#[test]
fn drivers_other_than_the_ordinary_ones_are_refused() {
    let lines = refusals(&answer(json!({
        "services": {"web": {"image": "a"}},
        "volumes": {"ok": {"driver": "local"}, "nfs": {"driver": "local", "driver_opts": {"type": "nfs"}}, "far": {"driver": "cloud"}},
        "networks": {"n": {"driver": "overlay"}, "i": {"ipam": {"config": [{"subnet": "10.0.0.0/8"}]}}}
    })));
    let starts: Vec<&str> = lines.iter().filter_map(|l| l.split('`').nth(1)).collect();
    assert_eq!(
        starts,
        [
            "networks.i.ipam",
            "networks.n.driver",
            "volumes.far.driver",
            "volumes.nfs.driver_opts"
        ]
    );
}

#[test]
fn notes_for_other_tools_get_one_notice_for_the_whole_file() {
    let report = answer(json!({
        "x-common": {"a": 1},
        "services": {"web": {"image": "a", "x-mine": 1, "develop": {"watch": [{"path": "."}]}}, "db": {"image": "b", "x-b": 1}}
    }));
    assert!(report.refusals.is_empty(), "{report:?}");
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("`develop`") && lines[0].contains("`x-"),
        "{lines:?}"
    );
}

#[test]
fn an_unknown_key_at_the_top_is_refused() {
    let lines = refusals(&answer(
        json!({"services": {"web": {"image": "a"}}, "models": {"m": {"model": "x"}}}),
    ));
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("`models`"), "{lines:?}");
}

#[test]
fn volumes_are_taken_and_unknown_kinds_are_refused() {
    assert_taken(
        "volumes",
        json!([
            {"type": "volume", "source": "d", "target": "/d", "volume": {}},
            {"type": "volume", "target": "/anon", "read_only": true},
            {"type": "tmpfs", "target": "/t", "tmpfs": {"size": "10", "mode": 511}}
        ]),
    );
    assert_refused(
        "volumes",
        json!([{"type": "npipe", "source": "a", "target": "b"}]),
        "volumes",
    );
    assert_refused(
        "volumes",
        json!([{"type": "volume", "target": "/a", "volume": {"nocopy": true}}]),
        "volumes.volume.nocopy",
    );
}

#[test]
fn a_folder_of_the_project_is_copied_with_a_notice() {
    let dir = folder("inside");
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    for (source, shown) in [
        (dir.join("conf"), "uses ./conf, which is copied"),
        (
            dir.to_path_buf(),
            "uses the project folder, which is copied",
        ),
    ] {
        let report = check(&bind(&source, true), &dir).unwrap();
        assert!(report.refusals.is_empty(), "{report:?}");
        let lines = notices(&report);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains(shown), "{lines:?}");
        assert!(!lines[0].contains(dir.to_str().unwrap()), "{lines:?}");
    }
}

#[test]
fn a_missing_folder_starts_empty_only_where_docker_would_make_it() {
    let dir = folder("missing");
    let report = check(&bind(&dir.join("nothing/here"), true), &dir).unwrap();
    assert!(report.refusals.is_empty(), "{report:?}");
    assert!(notices(&report)[0].contains("does not exist"), "{report:?}");
    let report = check(&bind(&dir.join("nothing/here"), false), &dir).unwrap();
    assert_eq!(report.refusals.len(), 1, "{report:?}");
}

#[test]
fn paths_outside_the_project_are_refused() {
    let dir = folder("outside");
    let other = folder("outside-sibling");
    for source in [
        other.to_path_buf(),
        dir.join("../elsewhere-not-there"),
        PathBuf::from("/var/run/docker.sock"),
        PathBuf::from("relative"),
        dir.join("no/../../elsewhere"),
        dir.join("no/../../../../../../../../../../../../var/run/docker.sock"),
        dir.join("no/../inside"),
    ] {
        let report = check(&bind(&source, true), &dir).unwrap();
        assert_eq!(report.refusals.len(), 1, "{source:?}: {report:?}");
        assert!(refusals(&report)[0].starts_with("service web: `volumes`"));
    }
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_project_is_refused() {
    let dir = folder("link");
    let target = folder("link-target");
    let (link, broken) = (dir.join("way-out"), dir.join("broken"));
    std::os::unix::fs::symlink(&*target, &link).unwrap();
    std::os::unix::fs::symlink(target.join("not-there"), &broken).unwrap();
    for source in [link.clone(), link.join("not-there"), broken] {
        let report = check(&bind(&source, true), &dir).unwrap();
        assert_eq!(report.refusals.len(), 1, "{source:?}: {report:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_path_with_dots_is_refused_even_when_it_seems_to_stay_inside() {
    let dir = folder("dots");
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    std::fs::create_dir(dir.join("inside")).unwrap();
    std::os::unix::fs::symlink(dir.join("a/b"), dir.join("l")).unwrap();
    for source in ["l/../../inside", "a/../inside"] {
        let report = check(&bind(&dir.join(source), true), &dir).unwrap();
        assert_eq!(report.refusals.len(), 1, "{source}: {report:?}");
        assert!(refusals(&report)[0].contains("`..`"), "{report:?}");
    }
}

#[cfg(unix)]
#[test]
fn only_a_path_that_is_not_there_counts_as_missing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("not-missing");
    std::fs::write(dir.join("file"), "").unwrap();
    let report = check(&bind(&dir.join("file/x"), true), &dir).unwrap();
    assert_eq!(report.refusals.len(), 1, "{report:?}");
    let locked = dir.join("locked");
    std::fs::create_dir(&locked).unwrap();
    let mode = |mode| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    let is_root = std::fs::read_dir(&locked).is_ok();
    let report = check(&bind(&locked.join("x"), true), &dir).unwrap();
    mode(0o700).unwrap();
    assert_eq!(report.refusals.len(), usize::from(!is_root), "{report:?}");
}

#[test]
fn a_target_that_is_not_a_path_in_the_service_gets_a_notice() {
    // What `/srv/u:hunter2@x:/x` comes to: the target is a piece of what was meant as a path, or as a password.
    let report = service_with(
        "volumes",
        json!([{"type": "volume", "target": "hunter2@x"}]),
    );
    assert!(report.refusals.is_empty(), "{report:?}");
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("does not start with `/`") && !lines[0].contains("hunter2"));
}

#[cfg(unix)]
#[test]
fn a_socket_or_a_pipe_of_the_project_cannot_be_copied() {
    let dir = folder("socket");
    let socket = dir.join("s");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let report = check(&bind(&socket, true), &dir).unwrap();
    assert!(report.notices.is_empty(), "{report:?}");
    assert!(
        refusals(&report)[0].contains("neither a file nor a folder"),
        "{report:?}"
    );
}

fn from_file(kind: &str, file: &Path) -> Value {
    let mut project = json!({"services": {"web": {"image": "a"}}});
    project[kind] = json!({"x": {"name": "p_x", "file": file}});
    project
}

#[test]
fn a_secret_comes_from_an_ordinary_file_that_is_there() {
    let dir = folder("secret");
    std::fs::write(dir.join("pw"), "x").unwrap();
    for kind in ["secrets", "configs"] {
        let report = check(&from_file(kind, &dir.join("pw")), &dir).unwrap();
        assert_eq!((report.refusals.len(), report.notices.len()), (0, 0));
        for bad in [dir.join("missing"), dir.to_path_buf(), "/dev/null".into()] {
            let lines = refusals(&check(&from_file(kind, &bad), &dir).unwrap());
            assert_eq!(lines.len(), 1, "{bad:?}");
            assert!(
                lines[0].starts_with(&format!("`{kind}.x.file`")),
                "{lines:?}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn a_secret_from_a_socket_is_refused_also_through_a_link() {
    let dir = folder("secret-socket");
    let (socket, link) = (dir.join("s"), dir.join("link"));
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::os::unix::fs::symlink(&socket, &link).unwrap();
    for file in [socket, link] {
        let report = check(&from_file("configs", &file), &dir).unwrap();
        assert_eq!(report.refusals.len(), 1, "{report:?}");
    }
}

#[test]
fn a_secret_file_outside_the_project_is_taken_with_a_notice_that_names_it() {
    let (dir, other) = (folder("secret-in"), folder("secret-out"));
    let file = other.join("pw");
    std::fs::write(&file, "x").unwrap();
    let report = check(&from_file("secrets", &file), &dir).unwrap();
    assert!(report.refusals.is_empty(), "{report:?}");
    let lines = notices(&report);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let from_project = format!(
        "uses ../{}/pw, which is outside",
        other.file_name().unwrap().to_str().unwrap()
    );
    assert!(lines[0].contains(&from_project), "{lines:?}");
}

#[test]
fn a_secret_from_a_variable_without_a_value_is_refused() {
    let from = |name: &str| {
        answer(json!({"services": {"web": {"image": "a"}},
                      "secrets": {"x": {"name": "p_x", "environment": name}}}))
    };
    assert!(from("SET").refusals.is_empty());
    let lines = refusals(&from("NOT_SET"));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("`secrets.x.environment`"), "{lines:?}");
    assert!(!lines[0].contains("NOT_SET"), "{lines:?}");
}

#[test]
fn a_form_docker_does_not_print_today_is_refused_not_passed_over() {
    assert_refused("volumes", json!("a:/a"), "volumes");
    assert_refused("secrets", json!({"s": 1}), "secrets");
    assert_refused("extra_hosts", json!({"a": "host-gateway"}), "extra_hosts");
    assert_refused("environment", json!(["A=1"]), "environment");
}

#[test]
fn text_from_the_file_cannot_drive_the_terminal() {
    let report = service_with("bad\u{1b}[2Jkey", json!(1));
    let lines = refusals(&report);
    assert_eq!(lines.len(), 1);
    assert!(!lines[0].chars().any(char::is_control), "{lines:?}");
}

#[test]
fn something_that_is_not_a_project_is_an_error() {
    for bad in [
        json!([]),
        json!({}),
        json!({"services": {}}),
        json!({"services": {"a": 1}}),
    ] {
        assert!(check(&bad, Path::new(PROJECT)).is_err(), "{bad}");
    }
}

/// The page is where a user looks a key up, so it names every key of the table.
#[test]
fn the_page_names_every_service_key() {
    let page = include_str!("../../../docs/experimental-compose.md");
    for name in hairspring_compose::keys::service_keys() {
        assert!(page.contains(&format!("`{name}`")), "{name}");
    }
}
