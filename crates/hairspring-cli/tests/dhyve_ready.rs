//! `hairspring test` on a dhyve target saved at `ready`, through the real command line against the stand-in VM programs:
//! what is said while it waits, and that the warning about a seed the program never picked up reaches the result that is
//! printed (text and JSON), which is read back from the store. Build the stand-ins first with
//! `cargo build -p hairspring-dhyve --features fake-vmm --bin dhyve-fake-vmm`, or name them in `HAIRSPRING_TEST_FAKE_VMM`.
#![cfg(all(unix, feature = "dhyve-fake"))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    fn new(name: &str, modes: &[&str]) -> Rig {
        let root = PathBuf::from(format!("{ROOT}/hsr-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (fake, lib) = (root.join("fake"), root.join("lib"));
        for dir in [&fake, &lib, &root.join("img"), &root.join("rootfs/bin")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for program in ["bhyve", "bhyvectl", "env", "kldstat", "cpuset"] {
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
        // An image with ready mode holds both of these words; the host looks for them before it starts a machine.
        std::fs::write(
            root.join("img/initrd"),
            b"initrd HS_SEED_READ HS_READY_FILE",
        )
        .unwrap();
        write_program(&root.join("rootfs/bin/app"));
        std::fs::write(
            root.join("hairspring.toml"),
            "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ntrial_timeout_secs = 3\ncheckpoint_at = \"ready\"\n",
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

const SWEEP: [&str; 6] = ["test", "t", "--sweep", "--seeds", "1..4", "--format"];

fn run(rig: &Rig, format: &str) -> std::process::Output {
    let mut args = SWEEP.to_vec();
    args.push(format);
    rig.command(&args).output().unwrap()
}

#[test]
fn the_warning_is_in_the_json_result_the_command_prints() {
    let rig = Rig::new("json", &["user", "seed_read=0"]);
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value =
        serde_json::from_slice(&o.stdout).expect("standard output is JSON only");
    let warnings = v[0]["outcome"]["warnings"]
        .as_array()
        .expect("warnings are in the result");
    assert_eq!(warnings.len(), 1, "{v}");
    let w = warnings[0].as_str().unwrap();
    assert!(w.contains("never picked up its seed"), "{w}");
    assert!(w.contains("/dev/hs/seed"), "{w}");
    assert!(!w.contains("no effect"), "{w}");
}

#[test]
fn the_warning_is_in_the_text_result_and_stays_beside_a_finding() {
    let rig = Rig::new("text", &["user", "exit_odd seed_read=0"]);
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let said = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(said.contains("warning: "), "{said}");
    assert!(said.contains("never picked up its seed"), "{said}");
    assert!(said.to_lowercase().contains("fail"), "{said}");
}

#[test]
fn a_program_that_took_its_seed_has_no_warning() {
    let rig = Rig::new("none", &["user"]);
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v[0]["outcome"].get("warnings").is_none(), "{v}");
}

#[test]
fn the_wait_for_ready_is_said_on_standard_error_and_not_in_json() {
    let rig = Rig::new("wait", &["user"]);
    let o = run(&rig, "json");
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    );
    assert!(
        err.contains("waiting for the program to say `ready`"),
        "{err}"
    );
    assert!(err.contains("s so far, up to 900 s"), "{err}");
    assert!(
        err.contains("start-up runs once and is the same for every seed"),
        "{err}"
    );
    assert!(!out.contains("waiting for"), "{out}");
    serde_json::from_str::<serde_json::Value>(&out).expect("standard output stays JSON");
}

#[test]
fn a_program_that_never_says_ready_ends_with_an_error_that_names_the_key() {
    let rig = Rig::new("never", &["user never_ready"]);
    std::fs::write(
        rig.root.join("hairspring.toml"),
        "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ncheckpoint_at = \"ready\"\nready_timeout_secs = 2\n",
    )
    .unwrap();
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("ready_timeout_secs"), "{}", text(&o));
}

#[test]
fn the_lines_of_a_failed_program_are_told_apart_in_one_line() {
    let rig = Rig::new(
        "tail",
        &["user ready_fail=ended-before-ready ready_fail_n=3"],
    );
    std::fs::write(
        rig.root.join("fake/pre_ready_events"),
        "O server starting\nE bind: address in use\n",
    )
    .unwrap();
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let said = text(&o);
    assert!(
        said.contains("The end of its output: server starting | bind: address in use"),
        "{said}"
    );
}

#[test]
fn a_java_stack_trace_in_the_error_keeps_the_exceptions_message() {
    let rig = Rig::new(
        "trace",
        &["user ready_fail=ended-before-ready ready_fail_n=1"],
    );
    let mut events = String::from(
        "E Exception in thread \"main\" java.lang.IllegalStateException: the price list is damaged\n",
    );
    for i in 1..=18 {
        events.push_str(&format!(
            "E \tat com.example.prices.Loader.step{i}(Loader.java:{i})\n"
        ));
    }
    events.push_str("E Caused by: java.io.IOException: unexpected end of file\nE \t... 3 more\n");
    std::fs::write(rig.root.join("fake/pre_ready_events"), events).unwrap();
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let said = text(&o);
    assert!(said.contains("the price list is damaged"), "{said}");
    assert!(said.contains("unexpected end of file"), "{said}");
    assert!(!said.contains("step9("), "{said}");
}
