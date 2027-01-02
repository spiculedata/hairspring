//! Whether the account that runs Hairspring may use the VM device, checked before anything is started, before the host lock
//! is taken and before anything is written. An operator sets the host up (see `setup_advice!`): the `vmm` module is
//! loaded, `/dev/vmmctl` belongs to that account with mode 0600, and
//! `/var/run/bhyve` belongs to it with mode 0700. That set-up does not survive a restart of the machine: it is done again
//! after every restart. Nothing here changes the host. An account that can open `/dev/vmmctl` can create and control VMs on the machine.
//!
//! The judgement is pure (facts in, verdict out) so every refusal is tested on any operating system. Group membership is
//! never what makes a check pass: the device must be opened for reading and writing, and it and the directory must be
//! owned by this account.
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// What an operator does to set the host up, in commands that work on their own. NAME is the account that runs Hairspring.
/// A macro so that it can be part of a constant text elsewhere.
macro_rules! setup_advice {
    () => {
        "As root, run `dhyve-module.sh load --user NAME` from packaging/dhyve, where NAME is the account that runs \
         Hairspring (step 8 of its README.md says what to install first; the script checks the machine before it loads \
         anything, and puts everything back if a step fails). Or by hand, only if `sysctl hw.apic.x2apic_mode` is 1: run \
         `kldload PATH/vmm.ko`, where PATH/vmm.ko is the full path of the patched vmm.ko that belongs to this bhyve \
         (FreeBSD's own vmm module does not work here; if it is loaded, stop every VM and run `kldunload vmm` first). \
         Then hand the device to the account that runs Hairspring (NAME): `chown NAME /dev/vmmctl` and \
         `chmod 0600 /dev/vmmctl`, and `mkdir -p /var/run/bhyve`, `chown NAME /var/run/bhyve` and `chmod 0700 \
         /var/run/bhyve`"
    };
}
pub(crate) use setup_advice;

/// Where the full steps are. The short texts a run prints end with it, so they can stay short enough to be reported whole.
macro_rules! doctor_pointer {
    () => {
        "`hairspring doctor --backend dhyve` has the full steps"
    };
}
pub(crate) use doctor_pointer;

/// What an operator does when the module is not loaded, in one line.
macro_rules! load_short {
    () => {
        "As root, run `dhyve-module.sh load --user NAME` in packaging/dhyve, where NAME is the account that runs \
         Hairspring (its README.md says what to install first)"
    };
}
pub(crate) use load_short;

/// Why the version of the module cannot be told, and what to do.
macro_rules! version_untold {
    () => {
        "`sysctl -N hw.vmm.vmx` did not answer, or does not list the settings of a version this Hairspring works with. Run it \
         by hand; if it answers, load the vmm module that belongs to this bhyve"
    };
}
pub(crate) use version_untold;

/// The longest a path is shown in a short text; a longer one keeps its end, which is what tells it apart.
const SHORT_PATH_CHARS: usize = 100;

/// A path for a short text: whole when it is short, otherwise its last characters after a mark.
fn short_path(path: &Path) -> String {
    let text = path.display().to_string();
    let count = text.chars().count();
    if count <= SHORT_PATH_CHARS {
        return text;
    }
    let tail: String = text.chars().skip(count - SHORT_PATH_CHARS).collect();
    format!("...{tail}")
}

/// What an operator does when the device is there but is not this account's: the advice names what the device must be.
const DEVICE_FIX: &str =
    "As root, make it owned by the account that runs Hairspring with mode 0600 (`chown NAME` and \
                          `chmod 0600` on it)";

/// What an operator does about the socket directory, whatever is wrong with it: say what it must be.
fn dir_fix(dir: &str) -> String {
    format!(
        "As root, make {dir} a directory (remove it first if it is a link) owned by the account that runs Hairspring \
         with mode 0700: `mkdir -p {dir}`, `chown NAME {dir}`, `chmod 0700 {dir}`"
    )
}
/// The permission bits that let a group or anyone else write.
const GROUP_OR_OTHER_WRITE: u32 = 0o022;
/// What the owner needs on a directory to make and remove entries in it.
const OWNER_WRITE_AND_SEARCH: u32 = 0o300;

extern "C" {
    fn geteuid() -> u32;
}

/// The user id this process runs as.
pub fn effective_uid() -> u32 {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    unsafe { geteuid() }
}

/// What `stat` said about a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub uid: u32,
    /// The permission bits only.
    pub mode: u32,
    pub is_dir: bool,
}

/// What was read about the device and the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessFacts {
    pub euid: u32,
    /// The device itself (a link in `/dev` is followed); `None` when it is not there.
    pub vmmctl: Option<Node>,
    /// Whether the device could be opened for reading and writing by this process.
    pub vmmctl_opens: bool,
    /// The socket directory, not followed if it is a link; `None` when it is not there.
    pub run_dir: Option<Node>,
}

/// A refusal, in words an operator can act on. It names the path and the fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessError {
    /// The whole text, with every step. `hairspring doctor` shows it.
    pub text: String,
    /// The same refusal in a few lines, which a run reports: the reason first, then what to do, then where the full steps are.
    pub short: String,
    /// The device is not there, which is what an unloaded module looks like.
    pub module_missing: bool,
}

impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for AccessError {}

fn refuse(text: String, short: String) -> Result<(), AccessError> {
    Err(AccessError {
        text,
        short,
        module_missing: false,
    })
}

/// Judges the facts. The first problem found is the answer.
pub fn judge(facts: &AccessFacts, vmmctl: &Path, run_dir: &Path) -> Result<(), AccessError> {
    let (device, dir) = (vmmctl.display(), run_dir.display());
    let (short_device, short_dir) = (short_path(vmmctl), short_path(run_dir));
    let fix = dir_fix(&dir.to_string());
    let advice = setup_advice!();
    let pointer = doctor_pointer!();
    if facts.euid == 0 {
        return refuse(
            format!(
                "the dhyve backend must not run as root: run Hairspring as the ordinary account that \
                 the device was handed to. {advice}"
            ),
            format!(
                "the dhyve backend must not run as root: run Hairspring as the ordinary account that the device was \
                 handed to; {pointer}."
            ),
        );
    }
    let Some(node) = facts.vmmctl else {
        return Err(AccessError {
            text: format!("{device} does not exist, so the vmm module is not loaded. {advice}."),
            short: format!(
                "{short_device} does not exist. {}; {pointer}.",
                load_short!()
            ),
            module_missing: true,
        });
    };
    if node.is_dir || node.uid != facts.euid || !facts.vmmctl_opens {
        return refuse(
            format!(
                "{device} cannot be opened for reading and writing by this account (uid {}) as its owner. {DEVICE_FIX}.",
                facts.euid
            ),
            format!(
                "{short_device} cannot be opened for reading and writing by this account (uid {}) as its owner. \
                 As root, `chown` it to the account that runs Hairspring and `chmod 0600` it; {pointer}.",
                facts.euid
            ),
        );
    }
    let short_fix = format!(
        "As root, make it a directory owned by this account with mode 0700 (remove it first if it is a link); {pointer}."
    );
    let Some(node) = facts.run_dir else {
        return refuse(
            format!("{dir} does not exist. {fix}."),
            format!("{short_dir} does not exist. {short_fix}"),
        );
    };
    if !node.is_dir {
        return refuse(
            format!("{dir} is not a directory (a link does not count). {fix}."),
            format!("{short_dir} is not a directory (a link does not count). {short_fix}"),
        );
    }
    if node.uid != facts.euid {
        return refuse(
            format!(
                "{dir} is owned by uid {}, not by this account (uid {}). {fix}.",
                node.uid, facts.euid
            ),
            format!(
                "{short_dir} is owned by uid {}, not by this account (uid {}). {short_fix}",
                node.uid, facts.euid
            ),
        );
    }
    if node.mode & GROUP_OR_OTHER_WRITE != 0 {
        return refuse(
            format!(
                "{dir} has mode {:04o}, which lets a group or other users write to it; it must have no group or other write \
                 (0700 is what the set-up gives it). {fix}.",
                node.mode
            ),
            format!(
                "{short_dir} has mode {:04o}, which lets a group or other users write to it. {short_fix}",
                node.mode
            ),
        );
    }
    if node.mode & OWNER_WRITE_AND_SEARCH != OWNER_WRITE_AND_SEARCH {
        return refuse(
            format!(
                "{dir} has mode {:04o}, so this account cannot create and remove sockets in it; its owner needs write and \
                 search permission (0700 is what the set-up gives it). {fix}.",
                node.mode
            ),
            format!(
                "{short_dir} has mode {:04o}, so this account cannot create and remove sockets in it. {short_fix}",
                node.mode
            ),
        );
    }
    Ok(())
}

fn node_of(meta: &std::fs::Metadata) -> Node {
    Node {
        uid: meta.uid(),
        mode: meta.mode() & 0o7777,
        is_dir: meta.is_dir(),
    }
}

/// Reads the facts for `vmmctl` and `run_dir`. Opening the device for reading and writing does nothing to it.
pub fn read_facts(vmmctl: &Path, run_dir: &Path) -> AccessFacts {
    AccessFacts {
        euid: effective_uid(),
        vmmctl: std::fs::metadata(vmmctl).ok().map(|m| node_of(&m)),
        vmmctl_opens: std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(vmmctl)
            .is_ok(),
        run_dir: std::fs::symlink_metadata(run_dir).ok().map(|m| node_of(&m)),
    }
}

/// Reads the facts and judges them as a fault of the run path: a device that is not there is an unloaded module.
pub fn check_infra(vmmctl: &Path, run_dir: &Path) -> Result<(), crate::error::InfraError> {
    use crate::error::{InfraError, InfraKind};
    check(vmmctl, run_dir).map_err(|e| {
        let kind = if e.module_missing {
            InfraKind::VmmNotLoaded
        } else {
            InfraKind::HostAccess
        };
        InfraError::new(kind, e.short)
    })
}

/// Reads the facts and judges them.
pub fn check(vmmctl: &Path, run_dir: &Path) -> Result<(), AccessError> {
    judge(&read_facts(vmmctl, run_dir), vmmctl, run_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 1001;
    const DEVICE: &str = "/dev/vmmctl";
    const DIR: &str = "/var/run/bhyve";

    fn node(uid: u32, mode: u32, is_dir: bool) -> Option<Node> {
        Some(Node { uid, mode, is_dir })
    }

    fn good() -> AccessFacts {
        AccessFacts {
            euid: ME,
            vmmctl: node(ME, 0o600, false),
            vmmctl_opens: true,
            run_dir: node(ME, 0o700, true),
        }
    }

    fn verdict(facts: &AccessFacts) -> Result<(), AccessError> {
        judge(facts, Path::new(DEVICE), Path::new(DIR))
    }

    fn refusal(facts: &AccessFacts) -> String {
        verdict(facts).unwrap_err().to_string()
    }

    #[test]
    fn a_host_set_up_by_the_module_script_is_accepted() {
        assert_eq!(verdict(&good()), Ok(()));
    }

    #[test]
    fn root_is_refused_even_when_everything_else_is_right() {
        let text = refusal(&AccessFacts {
            euid: 0,
            vmmctl: node(0, 0o600, false),
            run_dir: node(0, 0o700, true),
            ..good()
        });
        assert!(text.contains("must not run as root"), "{text}");
        assert!(text.contains("kldload PATH/vmm.ko"), "{text}");
    }

    #[test]
    fn a_missing_device_says_the_module_is_not_loaded_and_names_the_path_and_the_fix() {
        let text = refusal(&AccessFacts {
            vmmctl: None,
            vmmctl_opens: false,
            ..good()
        });
        assert!(
            text.contains(DEVICE) && text.contains("not loaded"),
            "{text}"
        );
        assert!(text.contains("kldload PATH/vmm.ko"), "{text}");
    }

    #[test]
    fn a_device_that_cannot_be_opened_for_reading_and_writing_is_refused() {
        let text = refusal(&AccessFacts {
            vmmctl_opens: false,
            ..good()
        });
        assert!(
            text.contains(DEVICE) && text.contains("reading and writing"),
            "{text}"
        );
    }

    #[test]
    fn a_device_owned_by_someone_else_is_refused_even_if_it_opens_by_group() {
        let text = refusal(&AccessFacts {
            vmmctl: node(0, 0o660, false),
            vmmctl_opens: true,
            ..good()
        });
        assert!(text.contains(DEVICE), "{text}");
    }

    #[test]
    fn a_missing_socket_directory_is_refused_with_its_path() {
        let text = refusal(&AccessFacts {
            run_dir: None,
            ..good()
        });
        assert!(
            text.contains(DIR) && text.contains("does not exist"),
            "{text}"
        );
        assert!(text.contains("mkdir -p"), "{text}");
    }

    #[test]
    fn a_socket_directory_that_is_not_a_directory_is_refused() {
        let text = refusal(&AccessFacts {
            run_dir: node(ME, 0o700, false),
            ..good()
        });
        assert!(
            text.contains(DIR) && text.contains("not a directory"),
            "{text}"
        );
    }

    #[test]
    fn a_socket_directory_owned_by_someone_else_is_refused() {
        let text = refusal(&AccessFacts {
            run_dir: node(0, 0o700, true),
            ..good()
        });
        assert!(
            text.contains(DIR) && text.contains("owned by uid 0"),
            "{text}"
        );
    }

    #[test]
    fn a_socket_directory_that_a_group_or_others_can_write_is_refused_whichever_it_is() {
        for mode in [0o770, 0o720, 0o707, 0o702, 0o777, 0o1777] {
            let text = refusal(&AccessFacts {
                run_dir: node(ME, mode, true),
                ..good()
            });
            assert!(
                text.contains(DIR) && text.contains("write"),
                "{mode:o}: {text}"
            );
        }
    }

    #[test]
    fn a_directory_others_can_read_but_not_write_is_not_the_problem() {
        for mode in [0o700, 0o750, 0o755] {
            let facts = AccessFacts {
                run_dir: node(ME, mode, true),
                ..good()
            };
            assert_eq!(verdict(&facts), Ok(()), "{mode:o}");
        }
    }

    #[test]
    fn a_directory_its_owner_cannot_write_or_search_is_refused() {
        for mode in [0o500, 0o600, 0o400, 0o000] {
            let text = refusal(&AccessFacts {
                run_dir: node(ME, mode, true),
                ..good()
            });
            assert!(
                text.contains(DIR) && text.contains("write and search"),
                "{mode:o}: {text}"
            );
        }
    }

    #[test]
    fn each_refusal_gives_advice_that_works_in_its_state() {
        let missing = refusal(&AccessFacts {
            vmmctl: None,
            vmmctl_opens: false,
            ..good()
        });
        assert!(
            missing.contains("kldload PATH/vmm.ko")
                && missing.contains("dhyve-module.sh load --user NAME"),
            "{missing}"
        );
        // The module is loaded, so `load` would refuse and `unload` refuses a directory that is not as `load` left it:
        // the advice says what the device and the directory must be.
        let device = refusal(&AccessFacts {
            vmmctl_opens: false,
            ..good()
        });
        assert!(
            device.contains("chown NAME") && device.contains("0600") && !device.contains("unload"),
            "{device}"
        );
        for facts in [
            AccessFacts {
                run_dir: None,
                ..good()
            },
            AccessFacts {
                run_dir: node(0, 0o700, true),
                ..good()
            },
            AccessFacts {
                run_dir: node(ME, 0o777, true),
                ..good()
            },
            AccessFacts {
                run_dir: node(ME, 0o500, true),
                ..good()
            },
        ] {
            let text = refusal(&facts);
            assert!(
                text.contains(&format!("mkdir -p {DIR}"))
                    && text.contains(&format!("chown NAME {DIR}"))
                    && text.contains(&format!("chmod 0700 {DIR}"))
                    && !text.contains("unload"),
                "{text}"
            );
        }
    }

    /// What a run reports for each way the host can be refused, with the longest paths and numbers the texts take.
    fn every_refusal(device: &Path, dir: &Path) -> Vec<(String, AccessError)> {
        let me = u32::MAX - 1;
        let facts = |change: &dyn Fn(&mut AccessFacts)| {
            let mut f = AccessFacts {
                euid: me,
                vmmctl: node(me, 0o600, false),
                vmmctl_opens: true,
                run_dir: node(me, 0o700, true),
            };
            change(&mut f);
            f
        };
        let cases: Vec<(&str, AccessFacts)> = vec![
            ("root", facts(&|f| f.euid = 0)),
            ("no device", facts(&|f| f.vmmctl = None)),
            ("device not opened", facts(&|f| f.vmmctl_opens = false)),
            (
                "device not ours",
                facts(&|f| f.vmmctl = node(u32::MAX, 0o600, false)),
            ),
            ("no directory", facts(&|f| f.run_dir = None)),
            (
                "not a directory",
                facts(&|f| f.run_dir = node(me, 0o700, false)),
            ),
            (
                "directory not ours",
                facts(&|f| f.run_dir = node(u32::MAX, 0o700, true)),
            ),
            ("group write", facts(&|f| f.run_dir = node(me, 0o777, true))),
            (
                "no owner write",
                facts(&|f| f.run_dir = node(me, 0o500, true)),
            ),
        ];
        cases
            .into_iter()
            .map(|(name, f)| (name.to_string(), judge(&f, device, dir).unwrap_err()))
            .collect()
    }

    #[test]
    fn every_refusal_a_run_reports_fits_in_the_limit_with_long_paths_and_says_why_first() {
        // A reported error text is refused by the server above this many characters.
        const LIMIT: usize = 500;
        let long = |tag: &str| std::path::PathBuf::from(format!("/{}/{tag}", "d".repeat(400)));
        for (device, dir) in [
            (
                Path::new(DEVICE).to_path_buf(),
                Path::new(DIR).to_path_buf(),
            ),
            (long("vmmctl"), long("run")),
        ] {
            for (name, e) in every_refusal(&device, &dir) {
                let kind = if e.module_missing {
                    crate::error::InfraKind::VmmNotLoaded
                } else {
                    crate::error::InfraKind::HostAccess
                };
                let reported = crate::error::InfraError::new(kind, e.short.clone()).to_string();
                assert!(reported.chars().count() <= LIMIT, "{name}: {reported}");
                assert!(
                    e.short.contains("hairspring doctor --backend dhyve"),
                    "{name}: {reported}"
                );
                assert!(!e.short.contains("kldload"), "{name}: {reported}");
                // The reason comes before the advice.
                assert!(!e.short.starts_with("As root"), "{name}: {reported}");
                assert!(!e.text.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn the_short_texts_say_what_to_do_in_each_state() {
        let (device, dir) = (Path::new(DEVICE), Path::new(DIR));
        let said: std::collections::HashMap<_, _> =
            every_refusal(device, dir).into_iter().collect();
        assert!(said["no device"]
            .short
            .contains("dhyve-module.sh load --user NAME"));
        assert!(said["no device"].short.contains("does not exist"));
        assert!(said["device not opened"]
            .short
            .contains("`chown` it to the account that runs Hairspring"));
        assert!(said["no directory"].short.contains("mode 0700"));
        assert!(said["group write"].short.contains("0777"));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hs-access-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_facts_read_from_real_paths_are_judged_the_same_way() {
        use std::os::unix::fs::PermissionsExt;
        if effective_uid() == 0 {
            return;
        }
        let root = scratch("real");
        let (device, dir) = (root.join("vmmctl"), root.join("run"));
        std::fs::write(&device, b"").unwrap();
        std::fs::create_dir(&dir).unwrap();
        let mode = |path: &Path, bits: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(&device, 0o600);
        mode(&dir, 0o700);
        assert_eq!(check(&device, &dir), Ok(()));
        // Readable but not writable is not enough: the device is opened for both.
        mode(&device, 0o400);
        assert!(check(&device, &dir)
            .unwrap_err()
            .text
            .contains("reading and writing"));
        mode(&device, 0o600);
        mode(&dir, 0o770);
        assert!(check(&device, &dir).unwrap_err().text.contains("write"));
        mode(&dir, 0o700);
        mode(&device, 0o000);
        assert!(check(&device, &dir)
            .unwrap_err()
            .text
            .contains("reading and writing"));
        std::fs::remove_file(&device).unwrap();
        assert!(check(&device, &dir)
            .unwrap_err()
            .text
            .contains("not loaded"));
        std::fs::write(&device, b"").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(check(&device, &link)
            .unwrap_err()
            .text
            .contains("not a directory"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_set_up_advice_names_the_patched_module_by_path_and_never_says_a_bare_kldload_vmm() {
        let advice = setup_advice!();
        assert!(advice.contains("kldload PATH/vmm.ko"), "{advice}");
        assert!(advice.contains("patched vmm.ko"), "{advice}");
        assert!(
            advice.contains("FreeBSD's own vmm module does not work"),
            "{advice}"
        );
        assert!(advice.contains("kldunload vmm"), "{advice}");
        assert!(!advice.contains("kldload vmm"), "{advice}");
    }
}
