//! A sweep on the dhyve backend keeps each finding's bundle on disk the moment it is judged, so that Ctrl-C or a crash
//! later in the sweep does not lose it. Run against the stand-in VM programs: build them first with
//! `cargo build -p hairspring-dhyve --features fake-vmm --bin dhyve-fake-vmm`, or name them in
//! `HAIRSPRING_TEST_FAKE_VMM`.
#![cfg(all(unix, feature = "dhyve-fake"))]
use hairspring_core::bundle::Bundle;
use hairspring_store::{SqliteStore, Store};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(180);
const EXIT_INTERRUPTED: i32 = 130;
/// A Unix socket path is short, so the rig lives directly under /tmp.
const ROOT: &str = "/tmp";

struct Rig {
    root: PathBuf,
    env: Vec<(String, String)>,
}

fn fake_vmm() -> PathBuf {
    if let Some(p) = std::env::var_os("HAIRSPRING_TEST_FAKE_VMM") {
        return PathBuf::from(p);
    }
    // The stand-in is built beside the command under test. Where cargo puts the test program itself differs between versions.
    let path = Path::new(env!("CARGO_BIN_EXE_hairspring")).with_file_name("dhyve-fake-vmm");
    assert!(
        path.is_file(),
        "{} is missing: run `cargo build -p hairspring-dhyve --features fake-vmm --bin dhyve-fake-vmm` first",
        path.display()
    );
    path
}

fn write_program(path: &Path) {
    let mut header = vec![0u8; 64];
    header[..4].copy_from_slice(b"\x7fELF");
    header[4] = 2;
    header[5] = 1;
    header[6] = 1;
    header[18..20].copy_from_slice(&62u16.to_le_bytes());
    std::fs::write(path, header).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Rig {
    fn new(name: &str, modes: &[&str], trial_secs: u64) -> Rig {
        let root = PathBuf::from(format!("{ROOT}/hsc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (fake, lib) = (root.join("fake"), root.join("lib"));
        for dir in [&fake, &lib, &root.join("img"), &root.join("rootfs/bin")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for program in ["bhyve", "bhyvectl", "env", "kldstat", "sysctl", "cpuset"] {
            std::os::unix::fs::symlink(fake_vmm(), fake.join(program)).unwrap();
        }
        std::fs::write(fake.join("lib"), lib.display().to_string()).unwrap();
        std::fs::write(fake.join("modes"), modes.join("\n") + "\n").unwrap();
        let vmmctl = root.join("vmmctl");
        std::fs::write(&vmmctl, b"").unwrap();
        std::fs::set_permissions(&vmmctl, std::fs::Permissions::from_mode(0o600)).unwrap();
        let run_dir = root.join("bhyve-run");
        std::fs::create_dir(&run_dir).unwrap();
        std::fs::set_permissions(&run_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(fake.join("run-dir"), run_dir.display().to_string()).unwrap();
        let vmm_dir = root.join("vmm");
        std::fs::create_dir(&vmm_dir).unwrap();
        std::fs::write(fake.join("vm-dir"), vmm_dir.display().to_string()).unwrap();
        std::fs::write(root.join("img/kernel"), b"kernel").unwrap();
        std::fs::write(root.join("img/initrd"), b"initrd").unwrap();
        write_program(&root.join("rootfs/bin/app"));
        std::fs::write(
            root.join("hairspring.toml"),
            format!(
                "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ntrial_timeout_secs = {trial_secs}\n"
            ),
        )
        .unwrap();
        let path = |p: &Path| p.display().to_string();
        let env = [
            ("HAIRSPRING_DHYVE_BHYVE", path(&fake.join("bhyve"))),
            ("HAIRSPRING_DHYVE_BHYVECTL", path(&fake.join("bhyvectl"))),
            ("HAIRSPRING_DHYVE_LIB", path(&lib)),
            ("HAIRSPRING_DHYVE_STATE", path(&root.join("st"))),
            ("HAIRSPRING_DHYVE_KERNEL", path(&root.join("img/kernel"))),
            ("HAIRSPRING_DHYVE_INITRD", path(&root.join("img/initrd"))),
            ("HAIRSPRING_DHYVE_VMMCTL", path(&vmmctl)),
            ("HAIRSPRING_DHYVE_RUN_DIR", path(&run_dir)),
            ("HAIRSPRING_DHYVE_VMM_DIR", path(&vmm_dir)),
            ("HAIRSPRING_DHYVE_ENV", path(&fake.join("env"))),
            ("HAIRSPRING_DHYVE_KLDSTAT", path(&fake.join("kldstat"))),
            ("HAIRSPRING_DHYVE_CPUSET", path(&fake.join("cpuset"))),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .to_vec();
        Rig { root, env }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hairspring"));
        c.args(args).current_dir(&self.root).envs(self.env.clone());
        c
    }

    fn spawn(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Child {
        self.command(args)
            .envs(extra_env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("binary runs")
    }

    fn bundles(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.root.join(".hairspring/bundles"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.sort();
        files
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn seeds_of(files: &[PathBuf]) -> Vec<u64> {
    let mut seeds: Vec<u64> = files
        .iter()
        .map(|f| {
            Bundle::decode(&std::fs::read_to_string(f).unwrap())
                .unwrap()
                .seed
        })
        .collect();
    seeds.sort();
    seeds
}

fn wait_for_bundles(rig: &Rig, count: usize) {
    let until = Instant::now() + PATIENCE;
    while rig.bundles().len() < count {
        assert!(
            Instant::now() < until,
            "bundles never appeared: {:?}",
            rig.bundles()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What `show` and `replay` say about what a cut-short sweep left: the run is listed, and the bundle can be replayed.
fn the_leftovers_are_handled(rig: &Rig, bundle: &Path) {
    let results = rig.command(&["results", "--limit", "1"]).output().unwrap();
    let listing = text(&results);
    let run_id = listing
        .split_whitespace()
        .find(|w| w.starts_with("run_"))
        .unwrap_or_else(|| panic!("no run listed: {listing}"))
        .to_string();
    let shown = rig.command(&["show", &run_id]).output().unwrap();
    assert_eq!(shown.status.code(), Some(0), "{}", text(&shown));
    assert!(text(&shown).contains(&run_id), "{}", text(&shown));
    let replayed = rig
        .command(&["replay", &bundle.display().to_string()])
        .output()
        .unwrap();
    let said = text(&replayed);
    assert_eq!(replayed.status.code(), Some(1), "{said}");
    assert!(
        said.contains("reproduced: the property is still violated"),
        "{said}"
    );
}

/// Odd seeds are findings; seed 4 does not end, which keeps the sweep busy while the test acts.
const MODES: [&str; 2] = ["user", "user exit_odd hang_seed=4"];

#[test]
fn ctrl_c_after_two_findings_leaves_both_bundles() {
    let rig = Rig::new("sigint", &MODES, 3);
    let cli = rig.spawn(
        &[
            "test", "t", "--sweep", "--seeds", "1..9", "--format", "text",
        ],
        &[],
    );
    wait_for_bundles(&rig, 2);
    let sent = Command::new("kill")
        .args(["-INT", &cli.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let o = cli.wait_with_output().unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(EXIT_INTERRUPTED), "{said}");
    let files = rig.bundles();
    assert_eq!(seeds_of(&files), vec![1, 3], "{said}");
    for f in &files {
        assert!(
            said.contains(&f.display().to_string())
                || said.contains(&f.file_name().unwrap().to_string_lossy().to_string()),
            "{f:?} is not named in: {said}"
        );
    }
    the_leftovers_are_handled(&rig, &files[0]);
}

#[test]
fn what_each_seed_printed_is_stored_with_the_run() {
    let rig = Rig::new("stored-output", &["user exit_odd"], 20);
    std::fs::write(rig.root.join("fake/events"), "O seed {seed}\nE HS\n").unwrap();
    let o = rig
        .command(&[
            "test", "t", "--sweep", "--seeds", "1..4", "--format", "json",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let store = SqliteStore::open(&rig.root.join(".hairspring/hairspring.db")).unwrap();
    let run = store.list_runs(1).unwrap().remove(0);
    for (seq, seed) in (1..4).enumerate() {
        let row = store.get_trial(&run.id, seq as u64).unwrap().unwrap();
        assert_eq!((row.seed, row.exit_code), (seed, Some(seed as i32 % 2)));
        assert!(!row.rated, "a dhyve trial is in no rate");
        let output = store.get_blob(&row.output_ref.unwrap()).unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(v["stdout"], format!("seed {seed}\n"));
        assert_eq!(v["stderr"], "HS\n");
    }
}

#[test]
fn a_panic_in_a_later_trial_leaves_both_bundles() {
    let rig = Rig::new("panic", &["user exit_odd"], 3);
    // The panic comes before the fifth trial (seed 5): seeds 1 and 3 have been judged findings by then.
    let o = rig
        .spawn(
            &[
                "test", "t", "--sweep", "--seeds", "1..9", "--format", "text",
            ],
            &[("HAIRSPRING_DHYVE_FAKE_PANIC_AT_TRIAL", "4")],
        )
        .wait_with_output()
        .unwrap();
    let said = text(&o);
    assert_ne!(o.status.code(), Some(0), "{said}");
    // A prepare takes minutes, so a crashed sweep is not run again: the crash happened once, and the text says so.
    assert_eq!(said.matches("asked for by a test").count(), 1, "{said}");
    assert!(
        said.contains("not run again")
            && said.contains("the trials and findings judged before the crash are kept"),
        "{said}"
    );
    let files = rig.bundles();
    assert_eq!(seeds_of(&files), vec![1, 3], "{said}");
    for f in &files {
        assert!(
            said.contains(&f.file_name().unwrap().to_string_lossy().to_string()),
            "{f:?} is not named in: {said}"
        );
    }
    the_leftovers_are_handled(&rig, &files[0]);
}

/// Seeds 1 and 3 are findings; from seed 4 on the host fails to read an exit report, three times in a row.
const HOST_ERRORS: [&str; 1] = ["user exit_odd no_exit_from=4"];

#[test]
fn three_host_errors_after_two_findings_say_why_in_text_and_json() {
    let rig = Rig::new("host-errors", &HOST_ERRORS, 3);
    let text_run = rig
        .spawn(
            &[
                "test", "t", "--sweep", "--seeds", "1..9", "--format", "text",
            ],
            &[],
        )
        .wait_with_output()
        .unwrap();
    let said = text(&text_run);
    assert_eq!(text_run.status.code(), Some(1), "{said}");
    assert!(
        said.contains("ended early: 3 trials in a row failed in the host"),
        "{said}"
    );
    // Both findings are still shown, each with its bundle.
    assert!(
        said.matches("replay with `hairspring replay ").count() == 2,
        "{said}"
    );
    let json_run = rig
        .spawn(
            &[
                "test", "t", "--sweep", "--seeds", "1..9", "--format", "json",
            ],
            &[],
        )
        .wait_with_output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&json_run.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", text(&json_run)));
    let outcome = &doc[0]["outcome"];
    assert!(
        outcome["error"]
            .as_str()
            .unwrap_or("")
            .contains("3 trials in a row failed in the host"),
        "{outcome}"
    );
    assert_eq!(outcome["status"], "failed", "{outcome}");
    assert_eq!(outcome["trials"], 6, "{outcome}");
}

#[test]
fn an_unwritable_bundle_directory_is_refused_before_any_vm_starts() {
    let rig = Rig::new("no-dir", &MODES, 3);
    std::fs::write(rig.root.join("a-file"), b"x").unwrap();
    let o = rig
        .spawn(
            &[
                "test",
                "t",
                "--sweep",
                "--seeds",
                "1..9",
                "--bundle-dir",
                "a-file/bundles",
            ],
            &[],
        )
        .wait_with_output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(2), "{said}");
    assert!(
        said.contains("cannot write to the bundle directory"),
        "{said}"
    );
    assert!(
        !rig.root.join("fake/starts.log").exists(),
        "a VM was started"
    );
}

/// What `test` prints when the host is not set up: the reason, then what to do, whole, and never the server's refusal of a
/// text that was too long.
fn the_refusal_is_reported_whole(said: &str, reason: &str, what_to_do: &str) {
    assert!(said.contains(reason), "{said}");
    assert!(said.contains(what_to_do), "{said}");
    assert!(said.contains("hairspring doctor --backend dhyve"), "{said}");
    assert!(!said.contains("the result was refused"), "{said}");
    assert!(!said.contains("exceeds 500"), "{said}");
    let reason_at = said.find(reason).unwrap();
    assert!(reason_at < said.find(what_to_do).unwrap(), "{said}");
}

/// A device path long enough to matter and not there.
fn long_missing_device(rig: &Rig) -> String {
    format!("{}/{}/vmmctl", rig.root.display(), "d".repeat(200))
}

#[test]
fn a_sweep_without_the_vmm_module_says_so_and_what_to_do() {
    let rig = Rig::new("nomodule-sweep", &["user"], 3);
    let device = long_missing_device(&rig);
    let out = rig
        .command(&[
            "test",
            "t",
            "--sweep",
            "--seeds",
            "1001..1002",
            "--format",
            "text",
        ])
        .env("HAIRSPRING_DHYVE_VMMCTL", &device)
        .output()
        .unwrap();
    let said = text(&out);
    the_refusal_is_reported_whole(
        &said,
        "/vmmctl does not exist. As root",
        "dhyve-module.sh load --user NAME",
    );
}

#[test]
fn a_plain_test_without_the_vmm_module_says_so_and_what_to_do() {
    let rig = Rig::new("nomodule-plain", &["user"], 3);
    let device = long_missing_device(&rig);
    let out = rig
        .command(&["test", "t", "--format", "text"])
        .env("HAIRSPRING_DHYVE_VMMCTL", &device)
        .output()
        .unwrap();
    let said = text(&out);
    the_refusal_is_reported_whole(
        &said,
        "/vmmctl does not exist. As root",
        "dhyve-module.sh load --user NAME",
    );
}

#[test]
fn a_device_this_account_cannot_open_says_so_and_what_to_do() {
    let rig = Rig::new("nodevice-access", &["user"], 3);
    let device = rig.root.join("vmmctl");
    std::fs::set_permissions(&device, std::fs::Permissions::from_mode(0o000)).unwrap();
    for args in [
        &["test", "t", "--format", "text"][..],
        &[
            "test",
            "t",
            "--sweep",
            "--seeds",
            "1001..1002",
            "--format",
            "text",
        ][..],
    ] {
        let said = text(&rig.command(args).output().unwrap());
        the_refusal_is_reported_whole(
            &said,
            "cannot be opened for reading and writing",
            "`chown` it to the account that runs Hairspring and `chmod 0600` it",
        );
    }
}

/// A guest's violation marker can be as long as a line is kept (1024 bytes). It is still a finding: exit 1, a bundle, and
/// never the server's refusal of a message that is too long.
#[test]
fn a_long_violation_marker_is_still_a_finding_in_a_plain_test_and_a_sweep() {
    for (name, args) in [
        (
            "plain",
            &["test", "t", "--seed", "1", "--format", "text"][..],
        ),
        (
            "sweep",
            &[
                "test", "t", "--sweep", "--seeds", "1..3", "--format", "text",
            ][..],
        ),
    ] {
        for len in [300, 600] {
            let rig = Rig::new(&format!("longmarker-{name}-{len}"), &["user"], 3);
            std::fs::write(
                rig.root.join("fake/events"),
                format!("E HAIRSPRING_VIOLATION: {}\n", "x".repeat(len)),
            )
            .unwrap();
            let out = rig.command(args).output().unwrap();
            let said = text(&out);
            assert_eq!(out.status.code(), Some(1), "{name} {len}: {said}");
            assert!(!rig.bundles().is_empty(), "{name} {len}: {said}");
            assert!(!said.contains("was refused"), "{name} {len}: {said}");
        }
    }
}

/// Three seeds at once, on a stand-in host that says it has memory enough.
const THREE_AT_ONCE: [(&str, &str); 1] = [("HAIRSPRING_DHYVE_SEEDS_AT_ONCE", "3")];

fn with_memory(rig: &Rig) {
    for (name, value) in [
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "16777216"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        std::fs::write(rig.root.join(format!("fake/sysctl-{name}")), value).unwrap();
    }
}

fn vms(rig: &Rig) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(rig.root.join("vmm"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn wait_for_three_vms(rig: &Rig) {
    let until = Instant::now() + PATIENCE;
    while vms(rig).len() < 3 {
        assert!(Instant::now() < until, "three VMs never ran at once");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ctrl_c_while_three_seeds_run_counts_them_starts_no_more_and_leaves_no_vm() {
    let rig = Rig::new("sigint3", &["user", "user exit_odd guest_ms=1500"], 20);
    with_memory(&rig);
    let cli = rig.spawn(
        &[
            "test", "t", "--sweep", "--seeds", "1..9", "--format", "text",
        ],
        &THREE_AT_ONCE,
    );
    wait_for_three_vms(&rig);
    let pid = cli.id().to_string();
    assert!(Command::new("kill")
        .args(["-INT", &pid])
        .status()
        .unwrap()
        .success());
    let o = cli.wait_with_output().unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(EXIT_INTERRUPTED), "{said}");
    assert_eq!(seeds_of(&rig.bundles()), vec![1, 3], "{said}");
    let starts = std::fs::read_to_string(rig.root.join("fake/starts.log")).unwrap();
    assert_eq!(
        starts.lines().count(),
        4,
        "a prepare and one group: {starts}"
    );
    assert!(vms(&rig).is_empty(), "{:?}", vms(&rig));
}

#[test]
fn after_a_kill_the_next_run_of_several_names_what_is_left_and_starts_nothing() {
    let rig = Rig::new("sigkill3", &["user", "user guest_ms=1500"], 20);
    with_memory(&rig);
    let args = [
        "test", "t", "--sweep", "--seeds", "1..4", "--format", "text",
    ];
    let mut cli = rig.spawn(&args, &THREE_AT_ONCE);
    wait_for_three_vms(&rig);
    cli.kill().unwrap();
    cli.wait().unwrap();
    let left = vms(&rig);
    assert_eq!(left.len(), 3);
    let o = rig.spawn(&args, &THREE_AT_ONCE).wait_with_output().unwrap();
    let said = text(&o);
    assert_ne!(o.status.code(), Some(0), "{said}");
    for name in &left {
        assert!(said.contains(&format!("--destroy --vm={name}")), "{said}");
    }
    let starts = std::fs::read_to_string(rig.root.join("fake/starts.log")).unwrap();
    assert_eq!(
        starts.lines().count(),
        4,
        "nothing new was started: {starts}"
    );
    // The stand-ins end by themselves; the rig is not taken away under them.
    std::thread::sleep(Duration::from_secs(3));
}

#[test]
fn a_number_of_seeds_that_cannot_run_at_once_is_refused_by_name() {
    let rig = Rig::new("four", &["user"], 3);
    let o = rig
        .spawn(
            &["test", "t", "--sweep", "--seeds", "1..9"],
            &[("HAIRSPRING_DHYVE_SEEDS_AT_ONCE", "4")],
        )
        .wait_with_output()
        .unwrap();
    let said = text(&o);
    assert_ne!(o.status.code(), Some(0), "{said}");
    assert!(said.contains("HAIRSPRING_DHYVE_SEEDS_AT_ONCE"), "{said}");
    assert!(!rig.root.join("fake/starts.log").exists());
}

#[test]
fn a_seed_that_hangs_beside_others_never_leaves_a_pass_when_the_time_of_the_run_is_used_up() {
    // One seed at a time and three: with either, seeds 1 and 3 pass, seed 2 hangs, and the run is no pass.
    for at_once in ["1", "3"] {
        for sweep in [false, true] {
            let rig = Rig::new("hang3", &["user"], 3);
            with_memory(&rig);
            std::fs::write(rig.root.join("fake/words.2"), "hang").unwrap();
            let mut args = vec!["test", "t", "--seed", "1", "--budget-secs", "2"];
            if sweep {
                args.extend(["--sweep", "--trials", "3"]);
            }
            let o = rig
                .spawn(&args, &[("HAIRSPRING_DHYVE_SEEDS_AT_ONCE", at_once)])
                .wait_with_output()
                .unwrap();
            let said = text(&o);
            assert_eq!(o.status.code(), Some(3), "{at_once} {args:?}: {said}");
            assert!(said.contains("INCONCLUSIVE"), "{said}");
            assert!(said.contains("1 ran out of time"), "{said}");
            // What the server decided and stored is what is read back.
            let listing = text(&rig.command(&["results", "--limit", "1"]).output().unwrap());
            assert!(listing.contains("inconclusive"), "{listing}");
        }
    }
}

/// A sweep that found seed 1, and its bundle and run id.
fn swept(rig: &Rig) -> (PathBuf, String) {
    let o = rig
        .command(&["test", "t", "--sweep", "--seeds", "1..3"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let listing = text(&rig.command(&["results", "--limit", "1"]).output().unwrap());
    let run_id = listing
        .split_whitespace()
        .find(|w| w.starts_with("run_"))
        .unwrap_or_else(|| panic!("no run listed: {listing}"));
    (rig.bundles().remove(0), run_id.to_string())
}

/// The module's file, the CPU and the release can be read, so the host is wholly known, and a miss is a miss.
fn host_is_known(rig: &Rig) {
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    std::fs::write(
        rig.root.join("fake/ctl"),
        format!("kld_path={}\n", rig.root.join("vmm.ko").display()),
    )
    .unwrap();
    for (name, value) in [("hw.model", "A CPU"), ("kern.osrelease", "15.2")] {
        std::fs::write(rig.root.join(format!("fake/sysctl-{name}")), value).unwrap();
    }
}

/// The next starts of the stand-in play `modes`, counted from the first.
fn from_now(rig: &Rig, modes: &[&str]) {
    let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
    std::fs::write(rig.root.join("fake/modes"), modes.join("\n") + "\n").unwrap();
}

#[test]
fn a_finding_is_confirmed_by_its_run_id_and_the_checks_are_stored() {
    let rig = Rig::new("confirm", &["user exit_odd"], 20);
    let (_, run_id) = swept(&rig);
    let o = rig
        .command(&["confirm", &run_id, "--strict-verify"])
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("finding: verified"), "{said}");
    assert!(said.contains("3 passed, 0 failed"), "{said}");
    let shown = text(&rig.command(&["show", &run_id]).output().unwrap());
    assert!(shown.contains("verified"), "{shown}");
}

#[test]
fn a_replay_that_shows_nothing_exits_3_and_a_real_miss_exits_0() {
    let rig = Rig::new("replay-exit", &["user exit_odd"], 1);
    let (bundle, _) = swept(&rig);
    let bundle = bundle.display().to_string();
    from_now(&rig, &["user", "user hang"]);
    let o = rig.command(&["replay", &bundle]).output().unwrap();
    assert_eq!(o.status.code(), Some(3), "{}", text(&o));
    assert!(text(&o).contains("inconclusive: "), "{}", text(&o));
    assert!(text(&o).contains("gave no answer"), "{}", text(&o));
    host_is_known(&rig);
    from_now(&rig, &["user exit_odd"]);
    let _ = std::fs::remove_dir_all(rig.root.join(".hairspring"));
    let (bundle, _) = swept(&rig);
    from_now(&rig, &["user"]);
    let o = rig
        .command(&["replay", &bundle.display().to_string()])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
}

#[test]
fn a_changed_program_is_refused_by_replay_and_confirm() {
    let rig = Rig::new("changed", &["user exit_odd"], 20);
    let (bundle, run_id) = swept(&rig);
    std::fs::write(rig.root.join("rootfs/bin/more"), b"new").unwrap();
    for args in [
        ["replay", &bundle.display().to_string()],
        ["confirm", &run_id],
    ] {
        let o = rig.command(&args).output().unwrap();
        assert_eq!(o.status.code(), Some(2), "{}", text(&o));
        assert!(text(&o).contains("the program's files"), "{}", text(&o));
    }
}

#[test]
fn ctrl_c_in_a_replay_ends_the_vm_first() {
    let rig = Rig::new("replay-int", &["user exit_odd"], 6);
    let (bundle, _) = swept(&rig);
    from_now(&rig, &["user", "user hang"]);
    let cli = rig.spawn(&["replay", &bundle.display().to_string()], &[]);
    let until = Instant::now() + PATIENCE;
    // The second start is the seed's.
    while std::fs::read_to_string(rig.root.join("fake/bhyve.count"))
        .map_or(true, |n| n.trim() != "2")
    {
        assert!(Instant::now() < until, "the replay never got to its seed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let sent = Command::new("kill")
        .args(["-INT", &cli.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let o = cli.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(EXIT_INTERRUPTED), "{}", text(&o));
    let left = std::fs::read_dir(rig.root.join("vmm")).unwrap().count();
    assert_eq!(left, 0, "no VM is left: {}", text(&o));
}

#[test]
fn ctrl_c_in_the_prepare_of_a_confirmation_ends_it_and_its_vm() {
    let rig = Rig::new("prepare-int", &["user exit_odd"], 6);
    let (bundle, _) = swept(&rig);
    from_now(&rig, &["user no_ready"]);
    let cli = rig.spawn(&["confirm", &bundle.display().to_string()], &[]);
    let until = Instant::now() + PATIENCE;
    while std::fs::read_to_string(rig.root.join("fake/bhyve.count"))
        .map_or(true, |n| n.trim() != "1")
    {
        assert!(Instant::now() < until, "the prepare never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    let sent = Command::new("kill")
        .args(["-INT", &cli.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let (asked, o) = (Instant::now(), cli.wait_with_output().unwrap());
    // It is listened for every 5 s; the prepare would go on for 20 s here, and for minutes with a real machine.
    assert!(asked.elapsed() < Duration::from_secs(14), "{}", text(&o));
    assert_eq!(o.status.code(), Some(EXIT_INTERRUPTED), "{}", text(&o));
    let left = std::fs::read_dir(rig.root.join("vmm")).unwrap().count();
    assert_eq!(left, 0, "no VM is left: {}", text(&o));
}

#[test]
fn a_seed_that_fails_in_another_way_exits_3_and_is_not_said_to_be_fixed() {
    let rig = Rig::new("other", &["user exit_odd"], 20);
    let (bundle, _) = swept(&rig);
    for command in ["replay", "confirm"] {
        from_now(&rig, &["user", "user exit=4"]);
        let o = rig
            .command(&[command, &bundle.display().to_string()])
            .output()
            .unwrap();
        let said = text(&o);
        assert_eq!(o.status.code(), Some(3), "{said}");
        assert!(said.contains("another failure: "), "{said}");
        assert!(said.contains("in another way"), "{said}");
        for wrong in ["NOT reproduced", "no longer fails", "not_reproducible"] {
            assert!(!said.contains(wrong), "{said}");
        }
    }
}

/// Also after a confirmation that found it: the finding stays, and the exit code is that of this try.
#[test]
fn a_seed_that_fails_in_another_way_after_it_was_confirmed_exits_3_and_leaves_the_finding() {
    let rig = Rig::new("other-later", &["user exit_odd"], 20);
    let (_, run_id) = swept(&rig);
    let confirm = || rig.command(&["confirm", &run_id]).output().unwrap();
    let first = confirm();
    assert_eq!(first.status.code(), Some(1), "{}", text(&first));
    from_now(&rig, &["user", "user exit=4"]);
    let o = confirm();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(3), "{said}");
    assert!(said.contains("another failure: "), "{said}");
    assert!(said.contains("this confirmation changed nothing"), "{said}");
    assert!(said.contains("finding: confirmed"), "{said}");
}

/// After one that did not fail at all, it is worth a look again: the finding goes to candidate. The exit code stays 3.
#[test]
fn a_seed_that_fails_in_another_way_after_it_was_not_reproducible_makes_it_a_candidate() {
    let rig = Rig::new("other-after-miss", &["user exit_odd"], 20);
    host_is_known(&rig);
    let (_, run_id) = swept(&rig);
    let confirm = || rig.command(&["confirm", &run_id]).output().unwrap();
    from_now(&rig, &["user"]);
    let first = confirm();
    let said = text(&first);
    assert_eq!(first.status.code(), Some(0), "{said}");
    assert!(said.contains("finding: not_reproducible"), "{said}");
    from_now(&rig, &["user", "user exit=4"]);
    let o = confirm();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(3), "{said}");
    assert!(said.contains("another failure: "), "{said}");
    assert!(said.contains("finding: candidate"), "{said}");
    assert!(!said.contains("changed nothing"), "{said}");
    let shown = text(&rig.command(&["show", &run_id]).output().unwrap());
    assert!(shown.contains("candidate"), "{shown}");
    assert!(!shown.contains("changed nothing"), "{shown}");
}

/// The service refuses a failed check that counts no failure, and then nothing of the confirmation was stored.
#[test]
fn a_confirmation_whose_strict_verify_fails_is_stored() {
    let rig = Rig::new("strict-fail", &["user exit_odd"], 20);
    let (_, run_id) = swept(&rig);
    std::fs::write(rig.root.join("fake/ctl"), "checkpoint=memory_differs\n").unwrap();
    let o = rig
        .command(&["confirm", &run_id, "--strict-verify"])
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("finding: confirmed"), "{said}");
    let shown = text(&rig.command(&["show", &run_id]).output().unwrap());
    assert!(shown.contains("confirmed"), "{shown}");
}

/// Nothing a guest prints may cost the run its rows, or a program could hide its own finding.
#[test]
fn a_guests_huge_numbers_and_invisible_text_lose_no_row_and_hide_no_finding() {
    use hairspring_store::{RunState, SqliteStore, Store};
    let event = |l: &str| format!("E HAIRSPRING_EVENT {l}\n");
    let work = event(r#"{"v":1,"kind":"work","proc":"p1","ops":18446744073709551615}"#);
    let line = event(
        r#"{"v":1,"kind":"catalog","proc":"p1","id":"a.id","type":"always","must_hit":true,"loc":{"file":"a.c","line":18446744073709551615}}"#,
    );
    let text_of_a_finding = "O HAIRSPRING_VIOLATION: a\\xe2\\x80\\x8bb\n".to_string();
    for (name, said) in [("work", work), ("line", line), ("text", text_of_a_finding)] {
        let rig = Rig::new(&format!("cli-huge-{name}"), &["user exit_odd"], 20);
        let console = [
            event(r#"{"v":1,"kind":"hello","sdk":"c","sdk_version":"0.1.0","proc":"p1","catalog_hash":"x","signal_handlers":false}"#),
            said,
            event(r#"{"v":1,"kind":"end","proc":"p1","reason":"exit","status":0,"sites":0,"evals":0,"dropped":0,"threads":0}"#),
        ]
        .concat();
        std::fs::write(rig.root.join("fake/events"), console).unwrap();
        let out = rig
            .command(&["test", "t", "--sweep", "--seeds", "1..4"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{name}: {}", text(&out));
        let store = SqliteStore::open(&rig.root.join(".hairspring/hairspring.db")).unwrap();
        let run = store.list_runs(1).unwrap().remove(0);
        assert_eq!((run.state, run.error), (RunState::Failed, None), "{name}");
        assert_eq!(store.count_trials(&run.id).unwrap(), 3, "{name}");
    }
}

/// Three seeds at once, what each of them printed, and a confirmation under the same setting.
#[test]
fn a_finding_made_beside_other_seeds_has_its_output_and_can_be_confirmed() {
    let rig = Rig::new("three-confirm", &["user exit_odd"], 20);
    with_memory(&rig);
    std::fs::write(rig.root.join("fake/events"), "O a needle\n").unwrap();
    let ask = |args: &[&str]| rig.command(args).envs(THREE_AT_ONCE).output().unwrap();
    let swept = ask(&["test", "t", "--sweep", "--seeds", "1..4"]);
    assert_eq!(swept.status.code(), Some(1), "{}", text(&swept));
    assert_eq!(seeds_of(&rig.bundles()), vec![1, 3], "{}", text(&swept));
    let store = SqliteStore::open(&rig.root.join(".hairspring/hairspring.db")).unwrap();
    let run = store.list_runs(1).unwrap().remove(0);
    drop(store);
    let found = ask(&["search-output", &run.id, "a needle"]);
    assert_eq!(found.status.code(), Some(0), "{}", text(&found));
    assert_eq!(
        text(&found).matches("a needle").count(),
        3,
        "{}",
        text(&found)
    );
    let confirmed = ask(&["confirm", &run.id, "--strict-verify"]);
    let said = text(&confirmed);
    assert_eq!(confirmed.status.code(), Some(1), "{said}");
    assert!(said.contains("finding: verified"), "{said}");
}

/// The newest run of the store.
fn newest_run(rig: &Rig) -> Option<hairspring_store::RunRecord> {
    let store = SqliteStore::open(&rig.root.join(".hairspring/hairspring.db")).ok()?;
    store.list_runs(1).ok()?.pop()
}

#[test]
fn a_finding_of_a_run_for_a_set_time_is_confirmed_by_its_run_id() {
    let rig = Rig::new("for-confirm", &["user exit_odd"], 20);
    let o = rig
        .command(&[
            "test",
            "t",
            "--sweep",
            "--for",
            "10m",
            "--stop-after",
            "1",
            "--seed",
            "1",
        ])
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("enough different ways of failing"), "{said}");
    let run = newest_run(&rig).unwrap();
    let o = rig
        .command(&["confirm", &run.id, "--strict-verify"])
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("finding: verified"), "{said}");
    let shown = text(&rig.command(&["show", &run.id]).output().unwrap());
    assert!(shown.contains("verified"), "{shown}");
}

/// The finding was stored while the run went on. Its command is killed before the run ends.
#[test]
fn a_finding_stored_by_a_run_that_was_killed_can_be_confirmed() {
    let rig = Rig::new("killed-confirm", &MODES, 20);
    let mut cli = rig.spawn(
        &["test", "t", "--sweep", "--for", "10m", "--seed", "1"],
        &[],
    );
    let until = Instant::now() + PATIENCE;
    let stored = loop {
        let store = SqliteStore::open(&rig.root.join(".hairspring/hairspring.db"));
        let bundle = store.ok().and_then(|s| {
            let run = s.list_runs(1).ok()?.pop()?;
            let failure = s.list_failures(&run.id).ok()?.into_iter().next()?;
            s.get_blob(&failure.bundle_hash).ok()?
        });
        if let Some(b) = bundle {
            break b;
        }
        assert!(Instant::now() < until, "no finding was stored");
        std::thread::sleep(Duration::from_millis(50));
    };
    // Its file is there too, although the run goes on.
    wait_for_bundles(&rig, 1);
    assert!(cli.try_wait().unwrap().is_none(), "the run has ended");
    cli.kill().unwrap();
    cli.wait().unwrap();
    let stored = Bundle::decode(&String::from_utf8(stored).unwrap()).unwrap();
    let on_disk = Bundle::decode(&std::fs::read_to_string(&rig.bundles()[0]).unwrap()).unwrap();
    assert_eq!(stored, on_disk, "both have all that a replay needs");
    from_now(&rig, &["user exit_odd"]);
    let o = rig
        .command(&["confirm", &rig.bundles()[0].display().to_string()])
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("finding: confirmed"), "{said}");
}

/// A rig whose trials can be branched from, and its first run: seeds 101 to 103, all passing.
fn with_a_run_to_branch_from(name: &str) -> (Rig, String) {
    let rig = Rig::new(name, &["user timeline"], 60);
    let image = b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH end";
    std::fs::write(rig.root.join("img/initrd"), image).unwrap();
    std::fs::write(rig.root.join("fake/ctl"), "module=next\n").unwrap();
    let program = "200 O started {seed}\n4000 O half way {seed}\n20000 exit\n";
    std::fs::write(rig.root.join("fake/timeline"), program).unwrap();
    let config = rig.root.join("hairspring.toml");
    let text_of = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, text_of + "branch_points = true\n").unwrap();
    let o = rig
        .command(&["test", "t", "--sweep", "--seeds", "101..104"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let run = store_of(&rig).list_runs(1).unwrap().remove(0);
    (rig, run.id)
}

fn store_of(rig: &Rig) -> SqliteStore {
    SqliteStore::open(&rig.root.join(".hairspring/hairspring.db")).unwrap()
}

/// The seeds of the guests that were started, in order.
fn started(rig: &Rig) -> Vec<String> {
    let log = std::fs::read_to_string(rig.root.join("fake/trials.log")).unwrap_or_default();
    log.lines()
        .map(|l| l.split(' ').next().unwrap().to_string())
        .collect()
}

#[test]
fn a_branch_checks_its_start_first_and_stores_each_trial_once_while_it_runs() {
    let (rig, parent) = with_a_run_to_branch_from("branch-kept");
    let before = started(&rig).len();
    let hold = rig.root.join("fake/hold");
    std::fs::write(&hold, "").unwrap();
    // The repeated trial has an even seed, so it passes again as it did.
    from_now(&rig, &["user timeline exit_odd hold_seed=203"]);
    let args = [
        "branch",
        &parent,
        "--trial",
        "1",
        "--at",
        "5000",
        "--seeds",
        "4",
        "--first-seed",
        "200",
    ];
    let mut cli = rig.spawn(&args, &[]);
    let store = store_of(&rig);
    let rows = |run: &str| -> Vec<(u64, u64)> {
        let all = store.list_trials(run, None, 100).unwrap();
        all.iter().map(|t| (t.seq, t.seed)).collect()
    };
    let until = Instant::now() + PATIENCE;
    let run = loop {
        let newest = store.list_runs(1).unwrap().remove(0);
        if newest.id != parent && !rows(&newest.id).is_empty() {
            break newest;
        }
        assert!(
            cli.try_wait().unwrap().is_none(),
            "nothing was stored before the end"
        );
        assert!(Instant::now() < until, "no trial was stored");
        std::thread::sleep(Duration::from_millis(20));
    };
    // Seed 203 is held, so the run still goes on. What is stored now came after the start was checked: the trial, its stop
    // and its second half.
    assert!(cli.try_wait().unwrap().is_none(), "the run has ended");
    assert_eq!(
        started(&rig)[before..before + 4],
        ["seed=102", "seed=102", "seed=102", "seed=200"]
    );
    std::fs::remove_file(&hold).unwrap();
    let o = cli.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(rows(&run.id), [(0, 200), (1, 201), (2, 202), (3, 203)]);
    let findings = store.list_failures(&run.id).unwrap();
    assert_eq!(findings.len(), 2, "seeds 201 and 203: {findings:?}");
    assert_eq!(started(&rig)[before..].len(), 7);
    assert_eq!(rows(&parent), [(0, 101), (1, 102), (2, 103)]);
}

#[test]
fn a_branch_whose_start_is_not_the_same_again_stores_no_trial() {
    let (rig, parent) = with_a_run_to_branch_from("branch-refused");
    let before = started(&rig).len();
    from_now(&rig, &["user timeline first_drift_mem"]);
    let args = [
        "branch",
        &parent,
        "--trial",
        "1",
        "--at",
        "5000",
        "--seeds",
        "4",
        "--first-seed",
        "200",
    ];
    let o = rig.command(&args).output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let store = store_of(&rig);
    let run = store.list_runs(1).unwrap().remove(0);
    assert_ne!(run.id, parent);
    assert!(store.list_trials(&run.id, None, 100).unwrap().is_empty());
    assert!(store.list_failures(&run.id).unwrap().is_empty());
    let guests = &started(&rig)[before..];
    assert!(guests.iter().all(|s| s == "seed=102"), "{guests:?}");
}
