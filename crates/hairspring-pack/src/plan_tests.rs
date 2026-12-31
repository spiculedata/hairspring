use super::*;

fn service(name: &str) -> Service {
    Service {
        name: name.into(),
        role: Role::Service,
        image: 0,
        args: vec!["/bin/sh".into()],
        env: vec![],
        cwd: "/".into(),
        uid: 0,
        gid: 0,
        groups: vec![],
        hostname: name.into(),
        nets: vec![],
        hosts: vec![],
        volumes: vec![],
        binds: vec![],
        files: vec![],
        tmpfs: vec![],
        read_only: false,
        init: false,
        memory: None,
        health: None,
        after: vec![],
    }
}

fn tmpfs(path: &str, bytes: Option<u64>, mode: Option<u32>) -> Tmpfs {
    Tmpfs {
        path: path.into(),
        bytes,
        mode,
        read_only: false,
    }
}

fn host(name: &str, address: &str) -> Host {
    Host {
        name: name.into(),
        address: address.parse().unwrap(),
    }
}

fn plan(services: Vec<Service>) -> Plan {
    Plan {
        networks: vec!["front".into()],
        services,
    }
}

#[test]
fn a_plan_has_every_line_in_the_order_that_the_guest_reads() {
    let mount = |index, path: &str, read_only| Mount {
        index,
        path: path.into(),
        read_only,
    };
    let check = Service {
        role: Role::Test,
        image: 1,
        args: vec![
            "/bin/sh".into(),
            "-c".into(),
            "a  \"b\"\n%é".into(),
            "".into(),
        ],
        env: vec!["A=1".into(), "EMPTY=".into()],
        cwd: "/my app".into(),
        uid: 999,
        gid: 70,
        groups: vec![70, 5],
        nets: vec![Net {
            network: 0,
            names: vec!["check".into(), "shop".into()],
        }],
        volumes: vec![mount(0, "/data", false)],
        binds: vec![mount(0, "/etc/x", true)],
        files: vec![File {
            index: 0,
            path: "/run/secrets/pw".into(),
            mode: 0o444,
            uid: 5,
            gid: 6,
        }],
        hosts: vec![host("old.example", "10.0.0.1"), host("six", "fe80::2")],
        tmpfs: vec![
            tmpfs("/a", None, None),
            Tmpfs {
                read_only: true,
                ..tmpfs("/run", Some(1024), Some(0o770))
            },
        ],
        read_only: true,
        init: true,
        memory: Some(1 << 30),
        health: Some(Health {
            timeout_ms: 30000,
            retries: 3,
            start_period_ms: 0,
            args: vec!["ok".into()],
        }),
        after: vec![(0, Until::Healthy)],
        ..service("check")
    };
    let text = plan(vec![service("db"), check]).to_text().unwrap();
    let wanted = "hs-plan 1\nnetwork 0 front\n\
        service 0 db service\nimage 0\narg /bin/sh\ncwd /\nuser 0 0\nhostname db\n\
        service 1 check test\nimage 1\narg /bin/sh\narg -c\narg a%20%20%22b%22%0A%25%C3%A9\narg \n\
        env A=1\nenv EMPTY=\ncwd /my%20app\nuser 999 70\ngroups 70,5\nhostname check\nnet 0 check,shop\n\
        host old.example 10.0.0.1\nhost six fe80::2\n\
        volume 0 /data rw\nbind 0 /etc/x ro\nfile 0 /run/secrets/pw 0444 5 6\ntmpfs /a - - rw\ntmpfs /run 1024 0770 ro\nreadonly\ninit\nmemory 1073741824\n\
        health 30000 3 0\nharg ok\nafter 0 healthy\nend\n";
    assert_eq!(text, wanted);
}

#[test]
fn a_value_cannot_make_a_line_of_its_own() {
    let mut one = service("a");
    one.env = vec!["A=1\nend\nservice 9 x test".into()];
    let text = plan(vec![one]).to_text().unwrap();
    assert_eq!(text.lines().filter(|l| l.starts_with("service")).count(), 1);
    assert_eq!(text.lines().filter(|l| *l == "end").count(), 1);
}

#[test]
fn the_limits_hold_at_the_last_value_and_not_one_further() {
    let many = |n| plan((0..n).map(|i| service(&format!("s{i}"))).collect());
    assert!(many(MAX_SERVICES).to_text().is_ok());
    assert!(many(MAX_SERVICES + 1).to_text().unwrap_err().contains("33"));
    let networks = |n| Plan {
        networks: vec!["n".into(); n],
        services: vec![],
    };
    assert!(networks(MAX_NETWORKS).to_text().is_ok());
    assert!(networks(MAX_NETWORKS + 1).to_text().is_err());
    let with_env = |env: Vec<String>| {
        let one = Service {
            env,
            ..service("a")
        };
        plan(vec![one]).to_text()
    };
    let word = |bytes: usize| format!("A={}", "x".repeat(bytes - 2));
    assert!(with_env(vec!["A=".into(); MAX_WORDS - 1]).is_ok());
    assert!(with_env(vec!["A=".into(); MAX_WORDS]).is_err());
    assert!(with_env(vec![word(MAX_WORD_BYTES)]).is_ok());
    assert!(with_env(vec![word(MAX_WORD_BYTES + 1)]).is_err());
    let spaces = format!("A={}", " ".repeat(MAX_WORD_BYTES - 2));
    let said = with_env(vec![spaces; 6]).unwrap_err();
    assert!(said.contains("1024 KiB is the most"), "{said}");
}

#[test]
fn what_the_guest_could_not_use_is_refused_without_showing_it() {
    let bad = |change: fn(&mut Service)| {
        let mut one = service("web");
        change(&mut one);
        let said = plan(vec![one]).to_text().unwrap_err();
        assert!(said.starts_with("service web: "), "{said}");
        assert!(!said.contains("hunter2"), "{said}");
    };
    bad(|s| s.env = vec!["PW=hunter2\0".into()]);
    bad(|s| s.hostname = "h".repeat(65));
    bad(|s| s.hostname = String::new());
    for name in ["a,b", "a b", ""] {
        let mut one = service("web");
        one.nets = vec![Net {
            network: 0,
            names: vec![name.into()],
        }];
        assert!(plan(vec![one]).to_text().is_err(), "{name}");
    }
}

#[test]
fn what_the_guest_would_refuse_is_refused_here() {
    type Change = fn(&mut Service, bool);
    let cases: [(&str, Change); 13] = [
        ("4095 bytes", |s, over| {
            s.cwd = format!("/{}", "a".repeat(4094 + usize::from(over)))
        }),
        ("64 groups", |s, over| {
            s.groups = vec![1; 64 + usize::from(over)]
        }),
        ("number over", |s, over| {
            s.uid = MAX_NUMBER + u32::from(over)
        }),
        ("number over", |s, over| {
            s.groups = vec![MAX_NUMBER + u32::from(over)]
        }),
        ("1 to 128", |s, over| {
            s.name = "a".repeat(128 + usize::from(over))
        }),
        ("1 to 64", |s, over| {
            s.hostname = if over { "a b" } else { "a.b" }.into()
        }),
        ("name a program", |s, over| {
            s.args = vec![if over { "" } else { "a" }.into()]
        }),
        ("512 is the most", |s, over| {
            s.tmpfs = vec![tmpfs("/a", None, None); 512 + usize::from(over)]
        }),
        ("256 is the most", |s, over| {
            s.hosts = vec![host("a", "::1"); 256 + usize::from(over)]
        }),
        ("1 to 999999999999999999 bytes", |s, over| {
            s.memory = Some(u64::from(!over))
        }),
        ("1 to 128", |s, over| {
            s.hosts = vec![host(if over { "a b" } else { "a" }, "::1")]
        }),
        ("retries", |s, over| {
            s.health = Some(health(1, MAX_RETRIES + u32::from(over)))
        }),
        ("timeout", |s, over| {
            s.health = Some(health(u32::from(!over), 1))
        }),
    ];
    for (what, change) in cases {
        for over in [false, true] {
            let mut service = service("a");
            change(&mut service, over);
            match plan(vec![service]).to_text() {
                Ok(_) => assert!(!over, "{what}"),
                Err(why) => assert!(over && why.contains(what), "{what}: {why}"),
            }
        }
    }
}

fn health(timeout_ms: u32, retries: u32) -> Health {
    Health {
        timeout_ms,
        retries,
        start_period_ms: 0,
        args: vec!["ok".into()],
    }
}

#[test]
fn a_plan_reads_back_as_it_was_written() {
    let mut db = service("db");
    db.health = Some(health(5, 3));
    let mut check = service("check");
    check.role = Role::Test;
    check.args.push(String::new());
    check.env = vec!["A=%\n é".into()];
    check.groups = vec![5, 6];
    check.nets = vec![Net {
        network: 0,
        names: vec!["check".into(), "x".into()],
    }];
    check.hosts = vec![host("old", "10.0.0.1"), host("six", "::1")];
    check.volumes = vec![Mount {
        index: 3,
        path: "/a b".into(),
        read_only: true,
    }];
    check.files = vec![File {
        index: 0,
        path: "/f".into(),
        mode: 0o7,
        uid: 1,
        gid: 2,
    }];
    check.tmpfs = vec![tmpfs("/t", Some(9), None), tmpfs("/u", None, Some(0o1777))];
    check.tmpfs[1].read_only = true;
    (check.read_only, check.init) = (true, true);
    check.memory = Some(MAX_LIMIT_BYTES);
    check.after = vec![(0, Until::Healthy)];
    let plan = plan(vec![db, check]);
    assert_eq!(Plan::parse(&plan.to_text().unwrap()), Ok(plan));
}

#[test]
fn a_plan_in_any_other_writing_is_refused() {
    let mut check = service("check");
    check.role = Role::Test;
    check.tmpfs = vec![tmpfs("/t", None, None)];
    let text = plan(vec![check]).to_text().unwrap();
    assert!(Plan::parse(&text).is_ok());
    for (from, to) in [
        ("arg /bin/sh", "arg %2Fbin/sh"),
        ("arg /bin/sh", "arg /bin/sh more"),
        ("arg /bin/sh", "arg %zz"),
        ("arg /bin/sh", "arg %f"),
        ("tmpfs /t - - rw", "tmpfs /t - -"),
        ("tmpfs /t - - rw", "tmpfs /t - - rx"),
        ("tmpfs /t ", "tmpfs / "),
        ("tmpfs /t ", "tmpfs t "),
        ("tmpfs /t ", "tmpfs /t/ "),
        ("tmpfs /t ", "tmpfs /a//t "),
        ("tmpfs /t ", "tmpfs /./t "),
        ("tmpfs /t ", "tmpfs /a/../../t "),
        ("cwd /", "cwd /../"),
        ("image 0", "image 00"),
        ("image 0", "image -1"),
        ("image 0", "picture 0"),
        ("end\n", "end"),
        ("end\n", ""),
        ("hs-plan 1\n", ""),
        ("service 0", "service 1"),
        ("network 0", "network 1"),
    ] {
        let changed = text.replacen(from, to, 1);
        assert_ne!(changed, text, "{from}");
        assert!(Plan::parse(&changed).is_err(), "{from} -> {to}");
    }
}
