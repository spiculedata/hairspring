//! `hairspring confirm --needed-faults` through the real command line against the stand-in VM programs, with the local store. Build the
//! stand-ins first (see dhyve_ready.rs).
#![cfg(all(unix, feature = "dhyve-fake"))]
mod common;
use common::dhyve::{text, Rig};

const CONFIG: &str = "[target.t]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"shop.hspack\"\ntrial_timeout_secs = 3\n";
const FAULTS: &str = "[target.t.faults]\nlevel = \"high\"\n";

fn command(rig: &Rig, args: &[&str]) -> (Option<i32>, String) {
    let mut c = rig.command(args);
    let image = rig.root.join("img/compose");
    let o = c.env("HAIRSPRING_DHYVE_COMPOSE_INITRD", image).output();
    let o = o.unwrap();
    (o.status.code(), text(&o))
}

/// The next starts of the stand-in play `modes`, counted from the first.
fn from_now(rig: &Rig, modes: &[&str]) {
    let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
    std::fs::write(rig.root.join("fake/modes"), modes.join("\n") + "\n").unwrap();
}

/// A project on a known host, and the id of its run, whose one seed failed.
fn found(name: &str, config: &str) -> (Rig, String) {
    let rig = Rig::new(name, &["user img_features=both", "user exit=1"]);
    let put = |path: &str, bytes: &[u8]| std::fs::write(rig.root.join(path), bytes).unwrap();
    put("hairspring.toml", config.as_bytes());
    let pack = hairspring_dhyve::test_pack::TestPack::shop().bytes();
    put("shop.hspack", &pack);
    put(
        "img/compose",
        b"busybox init HS_READY_FILE supervisor HS_SVC_FAIL faults-ask end",
    );
    put("fake/events", b"HS_SVC 2 check\n");
    put("vmm.ko", b"module");
    let module = format!("kld_path={}\n", rig.root.join("vmm.ko").display());
    put("fake/ctl", module.as_bytes());
    put("fake/sysctl-hw.model", b"A CPU");
    put("fake/sysctl-kern.osrelease", b"15.2");
    let (code, said) = command(&rig, &["test", "t", "--sweep", "--seeds", "100..101"]);
    assert_eq!(code, Some(1), "{said}");
    let (_, said) = command(&rig, &["results"]);
    let id = said.split_whitespace().find(|w| w.starts_with("run_"));
    let id = id.unwrap_or_else(|| panic!("{said}")).to_string();
    (rig, id)
}

#[test]
fn the_needed_faults_are_stored_and_shown_and_do_not_move_the_finding() {
    let (rig, run) = found("needed", &[CONFIG, FAULTS].concat());
    from_now(&rig, &["user", "user exit=1 exit_needs=2"]);
    let (code, said) = command(&rig, &["confirm", &run, "--needed-faults"]);
    assert_eq!(code, Some(1), "{said}");
    for part in [
        "needed_faults",
        " gave an answer, 0 gave none\n",
        "faults_left: 2\n",
        "faults: fault 2: ",
        "does not show that they are its cause",
        "finding: confirmed",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let (_, shown) = command(&rig, &["show", &run]);
    assert!(shown.contains(": confirmed (3 checks"), "{shown}");
    assert!(shown.contains("      faults_left: 2\n"), "{shown}");

    // Too few runs: no whole answer, and the finding stays.
    from_now(&rig, &["user", "user exit=1 exit_needs=2"]);
    let few = [
        "confirm",
        &run,
        "--needed-faults",
        "--needed-faults-runs",
        "2",
    ];
    let (code, said) = command(&rig, &few);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("the limit on runs was reached"), "{said}");
    assert!(said.contains("finding: confirmed"), "{said}");

    // `show` says why as well. Four runs come before those of this check: three reruns and the replay.
    let fails = "user exit=1";
    from_now(
        &rig,
        &["user", fails, fails, fails, fails, fails, "user exit=3"],
    );
    let (_, said) = command(&rig, &["confirm", &run, "--needed-faults"]);
    let (_, shown) = command(&rig, &["show", &run]);
    assert!(shown.contains("      failed_otherwise: "), "{said}{shown}");
    from_now(&rig, &["user", fails, fails, fails, fails, "user"]);
    let (code, said) = command(&rig, &["confirm", &run, "--needed-faults"]);
    assert_eq!(code, Some(3), "{said}");
    let (_, shown) = command(&rig, &["show", &run]);
    let why = "      inconclusive: the seed did not fail in the same way with all its faults";
    assert!(shown.contains(why), "{shown}");
}

#[test]
fn what_cannot_be_looked_for_is_refused_with_its_reason() {
    let (rig, run) = found("needed-no", CONFIG);
    let (code, said) = command(&rig, &["confirm", &run, "--needed-faults"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("this target has no `faults`"), "{said}");
    let (code, said) = command(&rig, &["confirm", &run, "--needed-faults-runs", "5"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("--needed-faults"), "{said}");
}
