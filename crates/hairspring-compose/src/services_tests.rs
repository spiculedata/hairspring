use super::*;
use crate::image::Config;
use crate::work::Work;
use serde_json::json;

fn image(config: Config) -> Image {
    Image {
        reference: "i".into(),
        id: "sha256:i".into(),
        created: 0,
        config,
    }
}

fn with_command() -> Config {
    Config {
        command: vec!["run".into()],
        ..Config::default()
    }
}

/// The plan of a project whose services all have one image, with the given settings.
fn built_with(services: Value, more: Value, config: Config) -> Result<Built, String> {
    let mut project = json!({"name": "p", "services": services});
    for (key, value) in more.as_object().into_iter().flatten() {
        project[key] = value.clone();
    }
    let names = project["services"].as_object().unwrap().keys();
    let images = names
        .map(|name| (name.clone(), (0, image(config.clone()))))
        .collect();
    build(&project, Path::new("/nowhere"), "check", &images)
}

fn built(services: Value) -> Result<Built, String> {
    built_with(services, json!({}), with_command())
}

/// The plan of a project with only the test in it.
fn test_with(key: &str, value: Value) -> Result<Service, String> {
    let mut services = json!({"check": {}});
    services["check"][key] = value;
    built(services).map(|b| b.plan.services[0].clone())
}

#[test]
fn a_service_on_two_networks_has_its_names_on_both() {
    let healthy = json!({"test": ["CMD", "ok"]});
    let built = built(json!({
        "db": {"networks": {"back": null}, "healthcheck": healthy},
        "web": {"networks": {"back": null, "front": {"aliases": ["shop", "web"]}}, "container_name": "w1", "healthcheck": healthy},
        "check": {"networks": {"front": null}}
    }))
    .unwrap();
    assert_eq!(built.plan.networks, ["back", "front"]);
    let nets: Vec<Vec<(usize, Vec<String>)>> = built
        .plan
        .services
        .iter()
        .map(|s| {
            s.nets
                .iter()
                .map(|n| (n.network, n.names.clone()))
                .collect()
        })
        .collect();
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(nets[0], [(0, names(&["db", "p-db-1"]))]);
    assert_eq!(
        nets[1],
        [
            (0, names(&["web", "w1"])),
            (1, names(&["web", "w1", "shop"]))
        ]
    );
    assert_eq!(nets[2], [(1, names(&["check", "p-check-1"]))]);
    assert_eq!(built.notices, [""; 0]);
}

#[test]
fn a_service_without_a_network_has_none_and_one_that_names_none_has_the_usual_one() {
    assert_eq!(test_with("network_mode", json!("none")).unwrap().nets, []);
    let built = built(json!({"check": {}})).unwrap();
    assert_eq!(built.plan.networks, ["default"]);
    assert_eq!(built.plan.services[0].nets.len(), 1);
}

#[test]
fn a_name_that_two_services_have_on_one_network_gets_a_notice() {
    let healthy = json!({"test": ["CMD", "ok"]});
    let both = json!({"default": {"aliases": ["db"]}});
    let built = built(json!({
        "a": {"networks": both, "healthcheck": healthy}, "b": {"networks": both, "healthcheck": healthy}, "check": {}
    }));
    let notices = built.unwrap().notices;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("called db on the network default"));
}

#[test]
fn the_test_is_last_and_its_own_health_is_not_looked_at() {
    let healthy = json!({"test": ["CMD", "ok"]});
    let built = built(json!({
        "check": {"healthcheck": healthy, "depends_on": {"web": {"condition": "service_healthy"}}},
        "web": {"healthcheck": healthy, "depends_on": {"init": {"condition": "service_completed_successfully"}}},
        "init": {}
    }))
    .unwrap();
    let services = &built.plan.services;
    let names: Vec<&str> = services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["init", "web", "check"]);
    assert_eq!(services[2].role, Role::Test);
    assert_eq!(services[2].health, None);
    assert_eq!(services[1].after, [(0, Until::Completed)]);
    assert_eq!(services[2].after, [(1, Until::Healthy)]);
    assert_eq!(
        built.notices, [""; 0],
        "a job that has to end needs no health check"
    );
}

#[test]
fn a_service_without_a_health_check_gets_a_notice_and_cannot_be_waited_for() {
    let built = |condition: &str| {
        built(json!({"db": {}, "check": {"depends_on": {"db": {"condition": condition}}}}))
    };
    let notices = built("service_started").unwrap().notices;
    assert!(notices[0].starts_with("service db: has no health check"));
    let said = built("service_healthy").unwrap_err();
    assert!(said.contains("service db") && said.contains("no health check"));
}

#[test]
fn nothing_can_wait_for_the_test() {
    let said = built(
        json!({"web": {"depends_on": {"check": {"condition": "service_started"}}}, "check": {}}),
    );
    assert!(said.unwrap_err().contains("it waits for the test"));
}

#[test]
fn a_volume_that_two_services_share_has_one_number_and_unnamed_ones_have_their_own() {
    let named = json!({"type": "volume", "source": "d", "target": "/d/"});
    let unnamed = json!({"type": "volume", "target": "/a", "read_only": true});
    let built = built(json!({
        "db": {"volumes": [named, unnamed]}, "check": {"volumes": [unnamed, named]}
    }))
    .unwrap();
    let of = |service: usize| -> Vec<(usize, String, bool)> {
        let volumes = built.plan.services[service].volumes.iter();
        volumes
            .map(|v| (v.index, v.path.clone(), v.read_only))
            .collect()
    };
    assert_eq!(of(0), [(1, "/a".into(), true), (0, "/d".into(), false)]);
    assert_eq!(of(1), [(2, "/a".into(), true), (0, "/d".into(), false)]);
}

#[test]
fn a_volume_of_the_image_matters_only_when_the_rest_cannot_be_written() {
    let config = || Config {
        volumes: vec!["/data".into(), "/own".into()],
        ..with_command()
    };
    let volumes = |service: Value| {
        let built = built_with(json!({"check": service}), json!({}), config()).unwrap();
        let volumes = built.plan.services[0].volumes.iter();
        volumes.map(|v| v.path.clone()).collect::<Vec<_>>()
    };
    assert_eq!(volumes(json!({})), [""; 0]);
    let own = json!([{"type": "tmpfs", "target": "/own"}]);
    assert_eq!(
        volumes(json!({"read_only": true, "volumes": own})),
        ["/data"]
    );
    assert_eq!(volumes(json!({"tmpfs": ["/ow"]})), [""; 0]);
    // As with Docker, it is not hidden by what is mounted above it.
    let deep = Config {
        volumes: vec!["/app/data/".into(), "/apple".into()],
        ..with_command()
    };
    let mount = json!([{"type": "volume", "source": "v", "target": "/app"}]);
    let built = built_with(json!({"check": {"volumes": mount}}), json!({}), deep).unwrap();
    let seen: Vec<_> = built.plan.services[0]
        .volumes
        .iter()
        .map(|v| (v.index, v.path.as_str()))
        .collect();
    assert_eq!(seen, [(0, "/app"), (1, "/app/data")]);
}

#[test]
fn a_folder_that_two_services_mount_is_copied_once() {
    let work = Work::new(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let dir = work.path("");
    std::fs::create_dir(dir.join("conf")).unwrap();
    let bind = |name: &str| json!({"type": "bind", "source": dir.join(name), "target": format!("/{name}")});
    let project = |mounts: Value| json!({"name": "p", "services": {"check": {"volumes": mounts}, "web": {"volumes": [bind("conf")]}}});
    let images: BTreeMap<_, _> = ["check", "web"]
        .map(|n| (n.to_string(), (0, image(with_command()))))
        .into();
    let dir = dir.canonicalize().unwrap();
    let built = build(
        &project(json!([bind("conf"), bind("gone")])),
        &dir,
        "check",
        &images,
    );
    let built = built.unwrap();
    assert_eq!(
        built.binds,
        [
            Bind::Path(dir.join("conf")),
            Bind::Missing(dir.join("gone"))
        ]
    );
    assert_eq!(built.plan.services[1].binds.len(), 2);
    std::os::unix::fs::symlink("/etc", dir.join("out")).unwrap();
    let said = build(&project(json!([bind("out")])), &dir, "check", &images).unwrap_err();
    assert!(said.contains("moved out of the project"), "{said}");
}

#[test]
fn secrets_and_configs_have_the_usual_places_and_modes() {
    let service = json!({
        "secrets": [{"source": "a"}, {"source": "b", "target": "pw", "mode": "0400", "uid": "70", "gid": "71"},
            {"source": "a", "target": "/x", "mode": "0400"}, {"source": "v"}],
        "configs": [{"source": "c", "uid": "70", "gid": "71", "mode": "0400"}, {"source": "w", "uid": "70"}]
    });
    let work = Work::new(&std::env::temp_dir()).unwrap();
    let file = |name: &str, mode| {
        std::fs::write(work.path(name), "x").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(work.path(name), mode).unwrap();
        work.path(name)
    };
    let more = json!({
        "secrets": {"a": {"file": file("a", 0o640)}, "b": {"environment": "B"}, "v": {"environment": "V"}},
        "configs": {"c": {"file": file("c", 0o600)}, "w": {"environment": "W"}}
    });
    let built = built_with(json!({"check": service}), more.clone(), with_command()).unwrap();
    let files = &built.plan.services[0].files;
    let seen: Vec<_> = files
        .iter()
        .map(|f| (f.path.as_str(), f.index, f.mode, f.uid, f.gid))
        .collect();
    assert_eq!(
        seen,
        [
            ("/c", 3, 0o600, 0, 0),
            ("/run/secrets/a", 0, 0o640, 0, 0),
            ("/run/secrets/pw", 1, 0o400, 70, 71),
            ("/run/secrets/v", 2, 0o444, 0, 0),
            ("/w", 4, 0o444, 70, 0),
            ("/x", 0, 0o640, 0, 0)
        ]
    );
    assert_eq!(built.files[1], Source::Variable("B".into()));
    let said = &built.notices[0];
    assert!(
        said.starts_with("service check: the `mode` in `secrets` has no effect"),
        "{said}"
    );
    assert!(said.contains("(0640)"), "{said}");
    let said = &built.notices[1];
    assert!(
        said.starts_with("service check: the `uid`, `gid` and `mode` in `configs` have no effect"),
        "{said}"
    );
    assert_eq!(built.notices.len(), 2, "{:?}", built.notices);
    let odd = json!({"check": {"secrets": [{"source": "a", "mode": 256}]}});
    assert!(built_with(odd, more, with_command()).is_err());
    assert!(test_with("secrets", json!([{"source": "gone"}])).is_err());
}

#[test]
fn the_places_of_a_service_are_checked_together() {
    let said = built(json!({"check": {
        "tmpfs": ["/data:size=1m"], "volumes": [{"type": "volume", "target": "/data"}]
    }}));
    assert!(said.unwrap_err().contains("same place"));
    let said = test_with(
        "volumes",
        json!([{"type": "volume", "target": "hunter2@x"}]),
    )
    .unwrap_err();
    assert!(!said.contains("hunter2"), "{said}");
    let service = test_with("tmpfs", json!(["/run:size=1m", "/a"])).unwrap();
    let paths: Vec<&str> = service.tmpfs.iter().map(|t| t.path.as_str()).collect();
    assert_eq!(paths, ["/a", "/run"]);
}

#[test]
fn the_folder_to_start_in_is_the_files_then_the_images_then_the_root() {
    let cwd = |service: Value, image: &str| {
        let config = Config {
            working_dir: image.into(),
            ..with_command()
        };
        built_with(json!({"check": service}), json!({}), config)
            .map(|b| b.plan.services[0].cwd.clone())
    };
    assert_eq!(cwd(json!({}), "").unwrap(), "/");
    assert_eq!(cwd(json!({}), "/srv").unwrap(), "/srv");
    assert_eq!(
        cwd(json!({"working_dir": "/own/"}), "/srv").unwrap(),
        "/own"
    );
    assert!(cwd(json!({"working_dir": "own"}), "/srv").is_err());
}

#[test]
fn the_user_of_the_file_goes_before_that_of_the_image() {
    let user = |service: Value| {
        let config = Config {
            user: "app".into(),
            ..with_command()
        };
        built_with(json!({"check": service}), json!({}), config)
            .unwrap()
            .users
    };
    assert_eq!(user(json!({})), ["app"]);
    assert_eq!(user(json!({"user": "5:6"})), ["5:6"]);
}

#[test]
fn a_project_over_the_limits_of_the_guest_is_refused_before_anything_is_exported() {
    let services: Map<String, Value> = (0..33).map(|i| (format!("s{i}"), json!({}))).collect();
    let mut services = Value::Object(services);
    services["check"] = json!({});
    assert!(built(services).unwrap_err().contains("32 is the most"));
    let networks: Map<String, Value> = (0..17).map(|i| (format!("n{i}"), Value::Null)).collect();
    let said = test_with("networks", Value::Object(networks)).unwrap_err();
    assert!(said.contains("16 is the most"), "{said}");
}

#[test]
fn nothing_that_is_written_for_a_folder_in_memory_a_secret_or_a_name_is_dropped() {
    let service = json!({
        "tmpfs": ["/run:size=1k,mode=700,ro"],
        "volumes": [{"type": "tmpfs", "target": "/a", "tmpfs": {"size": "5"}},
            {"type": "tmpfs", "target": "/b", "read_only": true}],
        "secrets": [{"source": "s", "uid": "103", "gid": "5"}],
        "extra_hosts": ["old=10.0.0.1", "gw=host-gateway"],
        "mem_limit": "67108864"
    });
    let more = json!({"secrets": {"s": {"environment": "S"}}});
    let built = built_with(json!({"check": service}), more, with_command()).unwrap();
    let text = built.plan.to_text().unwrap();
    for line in [
        "host old 10.0.0.1",
        "tmpfs /a 5 - rw",
        "tmpfs /b - - ro",
        "tmpfs /run 1024 0700 ro",
        "memory 67108864",
        "file 0 /run/secrets/s 0444 103 5",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}: {text}");
    }
    assert!(!text.contains("gw"));
    let of_limit = |n: &&String| n.contains("limit of its memory");
    let said: Vec<&String> = built.notices.iter().filter(of_limit).collect();
    assert_eq!(said.len(), 1, "{:?}", built.notices);
    assert!(
        said[0].starts_with("service check: ") && said[0].contains("the files it writes count"),
        "{said:?}"
    );
    let without = built_with(json!({"check": {}}), json!({}), with_command()).unwrap();
    assert!(!without.notices.iter().any(|n| of_limit(&n)));
}

#[test]
fn the_seed_that_the_test_has_for_docker_is_replaced_and_no_other_service_may_have_one() {
    let seeded = json!({"environment": {"HAIRSPRING_SEED": "1", "A": "b"}});
    let built_ = built(json!({"check": seeded})).unwrap();
    assert!(built_.notices[0].contains("HAIRSPRING_SEED is not packed"));
    let env = &built_.plan.services[0].env;
    assert!(env.contains(&"A=b".to_string()));
    assert!(!env.iter().any(|v| v.contains("SEED")), "{env:?}");
    assert!(built(json!({"check": {}, "web": seeded})).is_err());
}

fn healthy(mut service: Value) -> Value {
    service["healthcheck"] = json!({"test": ["CMD", "ok"]});
    service
}

#[test]
fn two_keys_with_one_volume_name_are_one_volume() {
    let on =
        |source: &str| json!({"volumes": [{"type": "volume", "source": source, "target": "/v"}]});
    let built = built_with(
        json!({"a": healthy(on("v1")), "b": healthy(on("v3")), "check": on("v2")}),
        json!({"volumes": {"v1": {"name": "shared"}, "v2": {"name": "shared"}, "v3": {"name": "p_v3"}}}),
        with_command(),
    );
    let services = built.unwrap().plan.services;
    let numbers: Vec<usize> = services.iter().map(|s| s.volumes[0].index).collect();
    assert_eq!(numbers, [0, 1, 0]);
}

#[test]
fn a_service_is_found_by_every_name_that_docker_knows() {
    let names = |service: Value| {
        let built = built(json!({"db": healthy(service), "check": {}})).unwrap();
        built.plan.services[0].nets[0].names.join(" ")
    };
    assert_eq!(names(json!({"hostname": "dbhost"})), "db p-db-1 dbhost");
    assert_eq!(names(json!({"container_name": "own"})), "db own");
}

#[test]
fn mounts_and_networks_are_in_one_order_whatever_the_file_says() {
    let work = Work::new(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let dir = work.path("").canonicalize().unwrap();
    let bind = |name: &str| json!({"type": "bind", "source": dir.join(name), "target": format!("/{name}")});
    let project = json!({"name": "p", "services": {
        "a": healthy(json!({"networks": {"z": null}})),
        "check": {"volumes": [bind("b"), bind("a")], "networks": {"b": null, "z": null}}
    }});
    let images: BTreeMap<_, _> = ["a", "check"]
        .map(|n| (n.to_string(), (0, image(with_command()))))
        .into();
    let built = build(&project, &dir, "check", &images).unwrap();
    let check = &built.plan.services[1];
    let binds: Vec<_> = check
        .binds
        .iter()
        .map(|b| (b.path.as_str(), b.index))
        .collect();
    assert_eq!(binds, [("/a", 1), ("/b", 0)]);
    let nets: Vec<usize> = check.nets.iter().map(|n| n.network).collect();
    assert_eq!(nets, [0, 1]);
}

#[test]
fn folders_in_one_another_are_said_to_be_copies_when_one_can_be_written() {
    let work = Work::new(&std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let dir = work.path("").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("data/in")).unwrap();
    std::fs::create_dir(dir.join("database")).unwrap();
    let notices = |mounts: &[(&str, bool)]| {
        let bind = |(name, read_only): &(&str, bool)| json!({"type": "bind", "source": dir.join(name), "target": format!("/m/{name}"), "read_only": read_only});
        let mounts: Vec<Value> = mounts.iter().map(bind).collect();
        let project = json!({"name": "p", "services": {"check": {"volumes": mounts}}});
        let images = [("check".to_string(), (0, image(with_command())))].into();
        build(&project, &dir, "check", &images).unwrap().notices
    };
    for (outer, inner) in [(false, false), (true, false), (false, true)] {
        let said = notices(&[("data", outer), ("data/in", inner), ("database", false)]);
        assert_eq!(said.len(), 1, "{outer} {inner}: {said:?}");
        assert!(
            said[0].starts_with("./data/in is mounted by itself and as a part of ./data."),
            "{said:?}"
        );
    }
    let said = notices(&[("data", true), ("data/in", true), ("database", false)]);
    assert_eq!(said, [""; 0]);
    let said = notices(&[("", false), ("data", false)]);
    assert!(
        said[0].contains("./data is mounted by itself and as a part of the project folder."),
        "{said:?}"
    );
}
