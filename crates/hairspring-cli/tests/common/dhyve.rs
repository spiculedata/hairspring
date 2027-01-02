//! A machine of stand-in VM programs and the real command line on it.
#![allow(dead_code)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A Unix socket path is short, so the rig lives directly under /tmp.
const ROOT: &str = "/tmp";

pub struct Rig {
    pub root: PathBuf,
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
    pub fn new(name: &str, modes: &[&str]) -> Rig {
        let root = PathBuf::from(format!("{ROOT}/hsr-{}-{name}", std::process::id()));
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

    pub fn command(&self, args: &[&str]) -> Command {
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

pub fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}
