//! The fake's state: a directory next to the symlinks the fake is started through. Tests write scripts into it before a
//! run and read what the fake recorded after.
//!
//! * `modes`      one line per `bhyve` start, a list of words naming what that start does (see `bhyve.rs`); the last line
//!   repeats; no file or an empty line means a normal start.
//! * `lib`        the value `LD_LIBRARY_PATH` must have, and the only variable the environment may hold.
//! * `vms`        the names of the VMs that exist, one per line.
//! * `calls.log`  one line per program started, in order.
//! * `trials.log` one line per guest run: the seed it read.
//! * `args.log`   one line per `bhyve` start: its arguments.
//! * `events`     lines the guest prints before its exit report (`{seed}` is replaced).
//! * `ctl`        `key=value` lines for the checkpoint, destroy and `kldstat` commands; `checkpoint_c2=` is the checkpoint
//!   word for a VM that was started with `-r`. The lines that say which VM module is played are in `module.rs`.
//! * `restored`   the names of the VMs started with `-r`, one per line.
//! * `env-mode`   `vanish`: the fake `env` removes its own link after the first command, so a later start of it fails.
//! * `vm-dir`     the directory with an entry for each VM that exists, as the real kernel's `/dev/vmm` has; none when absent.
//! * `words.SEED` and `words.SEED.coreN` more words for a restore that reads this seed (on that host core), whatever its place in `modes`.
//! * `beside.log` one line per guest run: its seed and how many VMs existed once its work was done (after `guest_ms`).
//! * `run-dir`    the directory each `bhyve` start leaves a socket named for the VM in, as the real one does; none when absent.
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Fake {
    pub dir: PathBuf,
}

impl Fake {
    /// The fake next to the program named by `argv0` (the symlink it was started through).
    pub fn from_argv0(argv0: &str) -> Fake {
        let dir = Path::new(argv0)
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        Fake { dir }
    }

    pub fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join(file)).unwrap_or_default()
    }

    pub fn append(&self, file: &str, line: &str) {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(file))
        {
            let _ = writeln!(f, "{line}");
        }
    }

    pub fn log_call(&self, line: &str) {
        self.append("calls.log", line);
    }

    /// The words of the line for this start of `bhyve`, counting starts from zero in the `bhyve.count` file.
    pub fn mode_words(&self) -> Vec<String> {
        let n: usize = self.alone(|| {
            let n = self.read("bhyve.count").trim().parse().unwrap_or(0);
            let _ = std::fs::write(self.dir.join("bhyve.count"), (n + 1).to_string());
            n
        });
        let text = self.read("modes");
        let lines: Vec<&str> = text.lines().collect();
        let line = lines.get(n).or(lines.last()).copied().unwrap_or("");
        line.split_whitespace().map(String::from).collect()
    }

    /// How the fake `env` behaves: the first word of the `env-mode` file.
    pub fn env_mode(&self) -> Option<String> {
        self.read("env-mode")
            .split_whitespace()
            .next()
            .map(String::from)
    }

    /// Counts the module list's questions (`kldstat -q`, one of each pair) and returns how many have been asked, this one
    /// included.
    pub fn count_ask(&self) -> usize {
        let n: usize = self.read("kld.count").trim().parse().unwrap_or(0) + 1;
        let _ = std::fs::write(self.dir.join("kld.count"), n.to_string());
        n
    }

    /// How many module-list questions (`kldstat -q`) have been asked so far.
    pub fn asks_so_far(&self) -> usize {
        self.read("kld.count").trim().parse().unwrap_or(0)
    }

    /// The directory a started VM leaves its socket in, when the rig says one.
    pub fn run_dir(&self) -> Option<PathBuf> {
        let text = self.read("run-dir");
        let text = text.trim();
        (!text.is_empty()).then(|| PathBuf::from(text))
    }

    /// The directory with an entry for each VM that exists, when the rig says one.
    pub fn vm_dir(&self) -> Option<PathBuf> {
        let text = self.read("vm-dir");
        let text = text.trim();
        (!text.is_empty()).then(|| PathBuf::from(text))
    }

    pub fn expected_lib(&self) -> Option<String> {
        let text = self.read("lib");
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.read("ctl").lines().find_map(|l| {
            l.strip_prefix(&format!("{key}="))
                .map(|v| v.trim().to_string())
        })
    }

    /// The lines of the scripted file `name`.
    pub fn events_of(&self, name: &str, seed: u64) -> Vec<String> {
        self.read(name)
            .lines()
            .map(|l| l.replace("{seed}", &seed.to_string()))
            .collect()
    }

    pub fn registry(&self) -> Vec<String> {
        self.read("vms").lines().map(String::from).collect()
    }

    fn write_registry(&self, names: &[String]) {
        let mut text = names.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        // Put in place whole: another stand-in may be reading it.
        let new = self.dir.join(format!("vms.{}", std::process::id()));
        let _ = std::fs::write(&new, text);
        let _ = std::fs::rename(new, self.dir.join("vms"));
    }

    /// One at a time: several stand-ins may change a shared file at the same moment.
    fn alone<T>(&self, work: impl FnOnce() -> T) -> T {
        let gate = self.dir.join("gate");
        for _ in 0..1000 {
            if std::fs::create_dir(&gate).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let out = work();
        let _ = std::fs::remove_dir(&gate);
        out
    }

    /// The words planned for `seed`, on any core or on `core`.
    pub fn seed_words(&self, seed: &str, core: &str) -> Vec<String> {
        [format!("words.{seed}"), format!("words.{seed}.core{core}")]
            .iter()
            .flat_map(|f| {
                self.read(f)
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Adds `name`; true when it already existed (a start of a name that exists attaches to it).
    pub fn register(&self, name: &str) -> bool {
        self.alone(|| self.register_now(name))
    }

    fn register_now(&self, name: &str) -> bool {
        let mut names = self.registry();
        let existed = names.iter().any(|n| n == name);
        if !existed {
            names.push(name.to_string());
            self.write_registry(&names);
            if let Some(dir) = self.vm_dir() {
                let _ = std::fs::write(dir.join(name), b"");
            }
        }
        existed
    }

    /// Removes `name`; true when it was there.
    pub fn unregister(&self, name: &str) -> bool {
        self.alone(|| self.unregister_now(name))
    }

    fn unregister_now(&self, name: &str) -> bool {
        let names = self.registry();
        let kept: Vec<String> = names.iter().filter(|n| *n != name).cloned().collect();
        let was_there = kept.len() != names.len();
        if was_there {
            self.write_registry(&kept);
            if let Some(dir) = self.vm_dir() {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
        was_there
    }

    /// Whether `name` was started from a checkpoint, so that a checkpoint of it is a second-generation one.
    pub fn is_restored(&self, name: &str) -> bool {
        self.read("restored").lines().any(|l| l == name)
    }

    pub fn exists(&self, name: &str) -> bool {
        self.registry().iter().any(|n| n == name)
    }
}

/// Whether the environment is exactly the one variable the VM commands are given.
pub fn environment_ok(fake: &Fake) -> Result<(), String> {
    // A build instrumented for coverage adds one variable of its own at start-up; it is not the caller's.
    let vars: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| !k.starts_with("__LLVM_PROFILE"))
        .collect();
    let want = fake.expected_lib();
    match (vars.as_slice(), want) {
        ([(k, v)], Some(want)) if k == "LD_LIBRARY_PATH" && *v == want => Ok(()),
        (_, None) if vars.is_empty() => Ok(()),
        _ => Err(format!(
            "unexpected environment: {}",
            vars.iter()
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>()
                .join(",")
        )),
    }
}
