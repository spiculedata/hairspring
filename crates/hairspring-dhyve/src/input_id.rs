//! One id for the parts of a run that decide how it executes and are known before the VM starts: the packed guest image
//! (the program's files, their permissions, command, environment and directory are inside it), the guest kernel, the two VM
//! programs, the library directory, the kernel module file, the VM program's arguments and the guest's kernel command
//! line (with the values that differ from run to run replaced by fixed ones), the VM's shape, its branch limit, and the
//! build of Hairspring. A seed repeats only with the same parts.
//!
//! **An equal id says that those parts are equal. It does not guarantee an equal run.** What it does not cover: the
//! checkpoint files (which can hold device state that differs from one prepare to the next; the checkpoint's branch count
//! is recorded beside the id as information); the host's CPU and release (recorded as information, not in the id); the
//! state of the machine (load, other VMs, free memory); and a build of Hairspring whose id says only `unknown` or a crate
//! version, which cannot tell two builds apart. A part that could not be read is recorded as `unknown`, which equals
//! another `unknown` whatever was behind it, and the run goes on.
//!
//! The id is SHA-256 over a versioned, ordered list of `name=value` lines. The parts are kept too, so that two ids can be
//! compared part by part and the line can say what changed.
use crate::checkpoint::{CheckpointRecord, RestoreKeys};
use crate::ckptmeta::SaveForm;
use crate::fwcfg::Files;
use crate::host::{HostConfig, DEFAULT_CORE};
use crate::layout::StateLayout;
use crate::session::Session;
use crate::shape::LimitFrom;
use crate::vmargs::{prepare_args, restore_args, CPUS};
use crate::vmname::{Stamp, VmName};
use hairspring_core::environment::sha256_file;
use hairspring_core::point::encoding::sha256_hex;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Changes when the list below changes, so an id never equals one made from another list.
const VERSION: &str = "hairspring-dhyve-input v2";
/// What a part is when it could not be read.
pub const UNKNOWN: &str = "unknown";
/// The part that names the version of the module by the size of the saves it writes. It is there for the newer version only: the other
/// is the only one that earlier builds worked with.
pub(crate) const MODULE_VERSION: &str = "vmm_save_bytes";
/// How many hex digits the short form has.
const SHORT_DIGITS: usize = 12;
/// The placeholders that stand for the values that differ from run to run in the arguments.
const PLACEHOLDER_ROOT: &str = "/input/state";
const PLACEHOLDER_KERNEL: &str = "/input/kernel";
const PLACEHOLDER_INITRD: &str = "/input/initrd";
const PLACEHOLDER_STAMP: u64 = 1;
const PLACEHOLDER_RUN: u32 = 2;

/// The id, the parts it was made from in the order they were hashed, and what is recorded beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputId {
    pub id: String,
    pub parts: Vec<(&'static str, String)>,
    /// Not in the id: the CPU model and the release of the host.
    pub info: Vec<(&'static str, String)>,
}

impl InputId {
    /// The first twelve hex digits, which is what is printed at the start of a run.
    pub fn short(&self) -> &str {
        &self.id[..SHORT_DIGITS]
    }

    /// What a person is told at the start of a run.
    pub fn start_line(&self) -> String {
        format!(
            "dhyve input {}: a seed repeats only with the same input (the program's files and their permissions, its command and environment, and the guest image)",
            self.short()
        )
    }
}

/// What the id needs that is not in the host's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// SHA-256 of the kernel module's file, or `unknown`.
    pub module: Option<String>,
    /// The value of the part `vmm_save_bytes`, when the id is to have it.
    pub module_save_bytes: Option<String>,
    /// The build of Hairspring, as `hairspring --version` prints it.
    pub build: String,
    pub cpu_model: Option<String>,
    pub os_release: Option<String>,
    /// SHA-256 of the guest image, when it was read back from its file a moment ago; `None` reads it here. An image can be more
    /// than a gigabyte.
    pub image_sha256: Option<String>,
}

fn file_part(path: &Path) -> String {
    sha256_file(path).unwrap_or_else(|_| UNKNOWN.to_string())
}

/// The library directory, entry by entry in name order: a regular file by its hash; a link by its target and the hash of the
/// contents it resolves to (the target can be outside the directory); anything else by its kind. An entry that cannot be read,
/// or a link that is dangling or loops, is unknown, and then the part reads `unknown: ` and the names of those entries
/// followed by the hash of all the others, so that it is plainly incomplete and a change in a readable entry still shows. A directory that cannot be listed is `unknown`.
fn lib_part(dir: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return UNKNOWN.to_string();
    };
    let mut lines: Vec<(Vec<u8>, Option<String>)> = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return UNKNOWN.to_string();
        };
        let path = entry.path();
        lines.push((entry.file_name().as_bytes().to_vec(), entry_part(&path)));
    }
    lines.sort();
    let unreadable: Vec<String> = lines
        .iter()
        .filter(|(_, what)| what.is_none())
        .map(|(name, _)| crate::rootwalk::escape(name))
        .collect();
    let mut text = String::new();
    for (name, what) in lines {
        if let Some(what) = what {
            text.push_str(&format!("{} {what}\n", hex_of(&name)));
        }
    }
    let readable = sha256_hex(text.as_bytes());
    if unreadable.is_empty() {
        return readable;
    }
    format!(
        "{UNKNOWN}: {}; the others {readable}",
        unreadable.join(", ")
    )
}

/// What one library entry is, or `None` when it cannot be read.
fn entry_part(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).ok()?;
        let resolved = std::fs::metadata(path).ok()?;
        let contents = if resolved.is_file() {
            sha256_file(path).ok()?
        } else {
            "other".to_string()
        };
        return Some(format!(
            "link {} {contents}",
            hex_of(target.as_os_str().as_bytes())
        ));
    }
    if meta.file_type().is_file() {
        return sha256_file(path).ok();
    }
    Some("other".to_string())
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The VM program's arguments for a prepare and for a restore, with every value that differs from run to run (the VM's name,
/// the control socket and the run paths, the stamp, the files of the run, the kernel and image paths, the checkpoint) replaced
/// by a fixed one. What is left is what the program is told to do.
fn args_text(host: &HostConfig) -> String {
    let mut shaped = host.clone();
    shaped.kernel = PathBuf::from(PLACEHOLDER_KERNEL);
    shaped.initrd = PathBuf::from(PLACEHOLDER_INITRD);
    // The core is where a run happens, not what it is told to do. It is recorded beside the id.
    shaped.core = DEFAULT_CORE;
    let stamp = Stamp::from_counter(PLACEHOLDER_STAMP);
    let name = VmName::new(&stamp, PLACEHOLDER_RUN)
        .unwrap_or_else(|_| unreachable!("a fixed stamp and run number make a valid name"));
    let layout = StateLayout::new(Path::new(PLACEHOLDER_ROOT), false);
    let run = layout.run_paths(&stamp, &name);
    let files = Files::placeholder(&run.fwcfg_dir);
    let record = CheckpointRecord {
        stamp: stamp.clone(),
        dir: PathBuf::from(PLACEHOLDER_ROOT).join("checkpoint"),
        hashes: [String::new(), String::new(), String::new()],
        memory_seal: String::new(),
        keys: RestoreKeys {
            kind: crate::wire::Kind::Ready,
            stop_seq: 0,
            branch_count: 0,
            vtime_ns: 0,
            probe_id: 0,
            probe_arg0: 0,
            vcpu_id: 0,
        },
        rip: 0,
    };
    let mut lines = vec!["prepare".to_string()];
    lines.extend(prepare_args(&shaped, &run, &files, &name));
    lines.push("restore".to_string());
    // A count of zero: from the checkpoint the id must not depend on the prepare, so the restore's text is made with the budget.
    lines.extend(
        restore_args(&shaped, &run, &files, &record, &name).unwrap_or_else(|_| {
            unreachable!("a count of zero and a budget of at most 2^32 always fit in 64 bits")
        }),
    );
    lines.join("\n")
}

/// Computes the id for the files `host` names. Reads files; starts nothing; never fails: a part that cannot be read is
/// `unknown`.
pub fn compute(host: &HostConfig, context: &Context) -> InputId {
    compute_with(host, context, false)
}

/// As [`compute`], for a program that is saved once it says `ready` when `ready` is set: the id then has a part for it. Without
/// it the parts and the id are those of every earlier build.
pub fn compute_with(host: &HostConfig, context: &Context, ready: bool) -> InputId {
    compute_all(host, context, ready, Vec::new())
}

/// As [`compute_with`], with `more` parts after the others: for a Compose project the pack and the guest image that its files
/// were added to.
pub(crate) fn compute_all(
    host: &HostConfig,
    context: &Context,
    ready: bool,
    more: Vec<(&'static str, String)>,
) -> InputId {
    let mut parts: Vec<(&'static str, String)> = vec![
        (
            "image_sha256",
            context
                .image_sha256
                .clone()
                .unwrap_or_else(|| file_part(&host.initrd)),
        ),
        ("kernel_sha256", file_part(&host.kernel)),
        ("bhyve_sha256", file_part(&host.bhyve)),
        ("bhyvectl_sha256", file_part(&host.bhyvectl)),
        ("lib_manifest_sha256", lib_part(&host.lib_dir)),
        (
            "vmm_module_sha256",
            context
                .module
                .clone()
                .unwrap_or_else(|| UNKNOWN.to_string()),
        ),
        ("vm_args_sha256", sha256_hex(args_text(host).as_bytes())),
        ("vm_cpus", CPUS.to_string()),
        ("vm_memory", host.shape.memory_arg()),
        ("branch_limit", host.shape.branch_limit().to_string()),
        ("hairspring_build", context.build.clone()),
    ];
    // Only when the limit is counted from the checkpoint, so that no earlier id changes.
    if host.shape.limit_from() == LimitFrom::Checkpoint {
        let at = parts
            .iter()
            .position(|(name, _)| *name == "branch_limit")
            .map_or(parts.len(), |i| i + 1);
        parts.insert(at, ("branch_limit_from", "checkpoint".to_string()));
    }
    if ready {
        let at = parts
            .iter()
            .position(|(name, _)| *name == "branch_limit")
            .map_or(parts.len(), |i| {
                i + 1 + usize::from(host.shape.limit_from() == LimitFrom::Checkpoint)
            });
        parts.insert(at, ("checkpoint_at", "ready".to_string()));
    }
    // Only for the newer version, so that no id made with the other changes.
    if let Some(bytes) = &context.module_save_bytes {
        parts.push((MODULE_VERSION, bytes.clone()));
    }
    // Last, and only for a target that has them, so that no other id changes.
    parts.extend(more);
    let info = [
        ("cpu_model", context.cpu_model.clone()),
        ("os_release", context.os_release.clone()),
        ("host_core", Some(host.core.to_string())),
    ]
    .into_iter()
    .map(|(name, value)| (name, value.unwrap_or_else(|| UNKNOWN.to_string())))
    .collect();
    InputId {
        id: id_of(&parts),
        parts,
        info,
    }
}

/// Where the run that made `bundle` saved the program: `ready` when its bundle says so, and the start when it has no such field,
/// which is every bundle made before the mode existed. A value this build does not know is an error, not the start.
pub fn bundle_checkpoint_at(
    bundle: &hairspring_core::bundle::Bundle,
) -> Result<hairspring_engine::config::CheckpointAt, String> {
    use hairspring_engine::config::CheckpointAt;
    match bundle.params.get("checkpoint_at").map(String::as_str) {
        None | Some("start") => Ok(CheckpointAt::Start),
        Some("ready") => Ok(CheckpointAt::Ready),
        Some(_) => Err(
            "the bundle names a point the program was saved at that this build does not know"
                .to_string(),
        ),
    }
}

/// The part of the context that needs the machine: the module's file, the CPU and the release. Read-only questions.
pub(crate) fn gather_context(session: &Session) -> Context {
    let spawner = session.spawner(&Stamp::from_counter(PLACEHOLDER_STAMP));
    let module = spawner
        .module_listing()
        .and_then(|listing| module_file_hash(&listing));
    Context {
        module,
        module_save_bytes: match spawner.module_version() {
            Some(SaveForm::Bytes1155) => None,
            Some(form) => Some(form.vmcx_bytes().to_string()),
            None => Some(UNKNOWN.to_string()),
        },
        build: session.build.clone(),
        cpu_model: spawner.sysctl_line("hw.model"),
        os_release: spawner.sysctl_line("kern.osrelease"),
        image_sha256: None,
    }
}

/// The path `kldstat -v` gives for the `vmm` module's file: the line for the file reads
/// ` 2    1 0xffffffff82151000   621568 vmm.ko (/boot/kernel/vmm.ko)`, and the path may hold spaces. The lines of the modules
/// the file contains have no path. `None` for no such line, or a path that is not absolute.
pub(crate) fn loaded_module_path(listing: &str) -> Option<PathBuf> {
    listing.lines().find_map(|line| {
        let (_, rest) = line.split_once(" vmm.ko (")?;
        let path = rest.trim_end().strip_suffix(')')?;
        path.starts_with('/').then(|| PathBuf::from(path))
    })
}

/// The hash of the file the loaded `vmm` module came from, by the path in the listing. The file could have been replaced
/// after the module was loaded: this is what is on the disk now. `None` when the listing has no path or the file cannot be
/// read.
pub(crate) fn module_file_hash(listing: &str) -> Option<String> {
    let path = loaded_module_path(listing)?;
    std::fs::metadata(&path)
        .is_ok_and(|m| m.is_file())
        .then(|| sha256_file(&path).ok())
        .flatten()
}

fn id_of(parts: &[(&'static str, String)]) -> String {
    let mut text = format!("{VERSION}\n");
    for (name, value) in parts {
        text.push_str(name);
        text.push('=');
        text.push_str(value);
        text.push('\n');
    }
    sha256_hex(text.as_bytes())
}

/// The parts of the id that belong to the host and to Hairspring. Every other part is the program or the machine it is given.
pub(crate) const HOST_PARTS: [&str; 6] = [
    "bhyve_sha256",
    "bhyvectl_sha256",
    "lib_manifest_sha256",
    "vmm_module_sha256",
    MODULE_VERSION,
    "hairspring_build",
];

/// What changed between two sets of parts, in words, for a line a user is shown. Empty when nothing did.
pub fn what_changed(before: &[(String, String)], now: &InputId) -> Vec<&'static str> {
    changed_parts(before, now)
        .into_iter()
        .map(|(_, words)| words)
        .collect()
}

/// [`what_changed`], with the name of each part.
pub(crate) fn changed_parts(
    before: &[(String, String)],
    now: &InputId,
) -> Vec<(&'static str, &'static str)> {
    let differs = |name: &str| {
        let old = before.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let new = now.parts.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
        old != new
    };
    let mut said = Vec::new();
    for (name, words) in [
        (
            "image_sha256",
            "the program's files or their permissions, its command or environment, or the guest image changed",
        ),
        ("pack_sha256", "the Compose project's pack changed"),
        (
            "compose_image_sha256",
            "the guest image for Compose projects changed",
        ),
        (
            "faults",
            "the faults that the target asks for are not the same",
        ),
        (
            "checks_off",
            "the checks that the target switches off are not the same",
        ),
        ("kernel_sha256", "the guest kernel changed"),
        ("bhyve_sha256", "bhyve changed"),
        ("bhyvectl_sha256", "bhyvectl changed"),
        ("lib_manifest_sha256", "the VM library directory changed"),
        ("vmm_module_sha256", "the kernel module changed"),
        (MODULE_VERSION, "the version of the vmm module changed"),
        ("vm_args_sha256", "the VM's arguments changed"),
        ("vm_cpus", "the VM's CPU count changed"),
        ("vm_memory", "the VM's memory changed"),
        ("branch_limit", "the branch limit changed"),
        (
            "branch_limit_from",
            "the point the branch limit is counted from changed",
        ),
        (
            "checkpoint_at",
            "the point the program is saved at (when it starts, or once it says ready) changed",
        ),
        ("hairspring_build", "the build of Hairspring changed"),
    ] {
        if differs(name) {
            said.push((name, words));
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::VmShape;
    use crate::vmargs::CMDLINE;
    use std::os::unix::fs::symlink;

    fn host(tag: &str) -> (HostConfig, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-input-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        for (name, body) in [
            ("image", "i"),
            ("kernel", "k"),
            ("bhyve", "b"),
            ("bhyvectl", "c"),
        ] {
            std::fs::write(dir.join(name), body).unwrap();
        }
        std::fs::write(dir.join("lib/libx.so"), "x").unwrap();
        let h = HostConfig::new(
            dir.join("bhyve"),
            dir.join("bhyvectl"),
            dir.join("lib"),
            dir.join("state"),
            dir.join("kernel"),
            dir.join("image"),
        );
        (h, dir)
    }

    fn context() -> Context {
        Context {
            module: Some("m".repeat(64)),
            module_save_bytes: None,
            build: "abc1234 2026-12-28".into(),
            cpu_model: Some("Some CPU".into()),
            os_release: Some("15.0-RELEASE".into()),
            image_sha256: None,
        }
    }

    fn parts_of(id: &InputId) -> Vec<(String, String)> {
        id.parts
            .iter()
            .map(|(n, v)| ((*n).to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn a_bundle_says_where_the_program_was_saved_and_one_without_the_field_means_the_start() {
        use hairspring_core::bundle::Bundle;
        use hairspring_engine::config::CheckpointAt;
        let plain = Bundle::new(1, "b", Vec::new());
        assert_eq!(bundle_checkpoint_at(&plain), Ok(CheckpointAt::Start));
        let start = plain.clone().with_param("checkpoint_at", "start");
        assert_eq!(bundle_checkpoint_at(&start), Ok(CheckpointAt::Start));
        let ready = plain.clone().with_param("checkpoint_at", "ready");
        assert_eq!(bundle_checkpoint_at(&ready), Ok(CheckpointAt::Ready));
        let odd = plain.with_param("checkpoint_at", "later");
        assert!(bundle_checkpoint_at(&odd)
            .unwrap_err()
            .contains("does not know"));
    }

    #[test]
    fn an_image_hash_from_a_moment_ago_gives_the_id_that_reading_the_image_gives() {
        let (host, _dir) = host("image-hash");
        let read = compute(&host, &context());
        let given = |sha: String| Context {
            image_sha256: Some(sha),
            ..context()
        };
        let sha = sha256_file(&host.initrd).unwrap();
        assert_eq!(compute(&host, &given(sha)), read);
        assert_ne!(compute(&host, &given("another".into())).id, read.id);
    }

    #[test]
    fn the_newer_version_of_the_module_adds_one_part_of_the_host_and_no_other_id_changes() {
        let (host, dir) = host("module-version");
        let plain = compute(&host, &context());
        assert!(plain.parts.iter().all(|(n, _)| *n != MODULE_VERSION));
        let newer = Context {
            module_save_bytes: Some("1171".into()),
            ..context()
        };
        let newer = compute(&host, &newer);
        assert_ne!(newer.id, plain.id);
        assert_eq!(newer.parts.len(), plain.parts.len() + 1);
        for (before, now) in [(&plain, &newer), (&newer, &plain)] {
            assert_eq!(
                changed_parts(&parts_of(before), now),
                [(MODULE_VERSION, "the version of the vmm module changed")]
            );
        }
        assert!(HOST_PARTS.contains(&MODULE_VERSION));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_id_of_a_target_that_is_not_in_ready_mode_is_the_one_every_earlier_build_made_and_ready_mode_adds_one_part(
    ) {
        let (host, dir) = host("ready-part");
        let plain = compute(&host, &context());
        assert_eq!(compute_with(&host, &context(), false), plain);
        assert!(plain.parts.iter().all(|(n, _)| *n != "checkpoint_at"));
        let ready = compute_with(&host, &context(), true);
        assert_ne!(ready.id, plain.id);
        assert!(ready
            .parts
            .contains(&("checkpoint_at", "ready".to_string())));
        assert_eq!(ready.parts.len(), plain.parts.len() + 1);
        let before: Vec<(String, String)> = plain
            .parts
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect();
        assert_eq!(
            what_changed(&before, &ready),
            vec![
                "the point the program is saved at (when it starts, or once it says ready) changed"
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_same_files_give_the_same_id_and_the_id_is_sixty_four_hex_digits() {
        let (h, _dir) = host("same");
        let a = compute(&h, &context());
        assert_eq!(a, compute(&h, &context()));
        assert_eq!(a.id.len(), 64);
        assert!(a.id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(a.short(), &a.id[..12]);
    }

    #[test]
    fn each_part_changes_the_id_and_is_named_when_it_does() {
        let (h, dir) = host("each");
        let base = compute(&h, &context());
        let before = parts_of(&base);
        for (file, words) in [
            ("image", "permissions"),
            ("kernel", "kernel"),
            ("bhyve", "bhyve changed"),
            ("bhyvectl", "bhyvectl"),
            ("lib/libx.so", "library"),
        ] {
            let path = dir.join(file);
            let old = std::fs::read(&path).unwrap();
            std::fs::write(&path, b"changed").unwrap();
            let now = compute(&h, &context());
            assert_ne!(now.id, base.id, "{file}");
            let said = what_changed(&before, &now);
            assert_eq!(said.len(), 1, "{file}: {said:?}");
            assert!(said[0].contains(words), "{file}: {said:?}");
            std::fs::write(&path, old).unwrap();
        }
        for (change, words) in [
            (
                Context {
                    module: Some("n".repeat(64)),
                    ..context()
                },
                "kernel module",
            ),
            (
                Context {
                    build: "other".into(),
                    ..context()
                },
                "build of Hairspring",
            ),
        ] {
            let now = compute(&h, &change);
            assert_ne!(now.id, base.id);
            let said = what_changed(&before, &now);
            assert!(said.len() == 1 && said[0].contains(words), "{said:?}");
        }
        assert!(what_changed(&before, &compute(&h, &context())).is_empty());
    }

    #[test]
    fn the_cpu_and_the_release_are_recorded_beside_the_id_and_are_not_in_it() {
        let (h, _dir) = host("info");
        let a = compute(&h, &context());
        let b = compute(
            &h,
            &Context {
                cpu_model: Some("Another CPU".into()),
                os_release: Some("15.1-RELEASE".into()),
                ..context()
            },
        );
        assert_eq!(a.id, b.id);
        assert_ne!(a.info, b.info);
        assert!(a.info.contains(&("cpu_model", "Some CPU".to_string())));
        assert!(a.info.contains(&("os_release", "15.0-RELEASE".to_string())));
    }

    #[test]
    fn the_host_core_is_recorded_beside_the_id_and_is_not_in_it() {
        let (h, _dir) = host("core");
        let mut other = h.clone();
        other.core = 3;
        let (a, b) = (compute(&h, &context()), compute(&other, &context()));
        assert_eq!(a.id, b.id, "a seed is the same input on every core");
        assert!(a.info.contains(&("host_core", "1".to_string())));
        assert!(b.info.contains(&("host_core", "3".to_string())));
        assert!(
            args_text(&other).contains("-p\n0:"),
            "that there is a core is in it"
        );
    }

    #[test]
    fn a_link_in_the_library_directory_is_recorded_as_a_link_and_does_not_fail_the_id() {
        let (h, dir) = host("links");
        let plain = compute(&h, &context());
        symlink("libx.so", dir.join("lib/libx.so.1")).unwrap();
        let with_link = compute(&h, &context());
        assert_ne!(plain.id, with_link.id);
        let part = |id: &InputId| {
            id.parts
                .iter()
                .find(|(n, _)| *n == "lib_manifest_sha256")
                .unwrap()
                .1
                .clone()
        };
        assert_ne!(part(&with_link), UNKNOWN);
        // Another target is another directory.
        std::fs::remove_file(dir.join("lib/libx.so.1")).unwrap();
        symlink("elsewhere", dir.join("lib/libx.so.1")).unwrap();
        assert_ne!(part(&compute(&h, &context())), part(&with_link));
    }

    #[test]
    fn what_cannot_be_read_is_unknown_and_never_an_error() {
        let (mut h, dir) = host("unknown");
        std::fs::remove_file(dir.join("bhyve")).unwrap();
        h.lib_dir = dir.join("no-such-dir");
        let id = compute(
            &h,
            &Context {
                module: None,
                ..context()
            },
        );
        for name in ["bhyve_sha256", "lib_manifest_sha256", "vmm_module_sha256"] {
            let value = &id.parts.iter().find(|(n, _)| *n == name).unwrap().1;
            assert_eq!(value, UNKNOWN, "{name}");
        }
        assert_eq!(id.id.len(), 64);
    }

    #[test]
    fn the_arguments_are_in_the_id_and_the_values_of_a_run_are_not() {
        let (h, _dir) = host("args");
        let (mut other, _dir2) = host("args2");
        // Other state folder and other file names for the kernel and the image: what the run does is the same.
        other.state_dir = PathBuf::from("/somewhere/else/state");
        other.session_stamp = Some(Stamp::from_counter(77));
        let (a, b) = (compute(&h, &context()), compute(&other, &context()));
        let args = |id: &InputId| {
            id.parts
                .iter()
                .find(|(n, _)| *n == "vm_args_sha256")
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(args(&a), args(&b), "stamp and state folder are not in it");
        let text = args_text(&h);
        assert!(text.contains(CMDLINE), "the guest command line is in it");
        assert!(text.contains("4000000000"));
        assert!(text.contains("prepare") && text.contains("restore"));
        assert!(
            !text.contains("hs-dhyve-input"),
            "no path of this host is in it"
        );
        // A changed argument is another digest.
        let changed = text.replace("nokaslr", "kaslr");
        assert_ne!(sha256_hex(changed.as_bytes()), args(&a));
    }

    const LISTING: &str = "Id Refs Address                Size Name\n 7    1 0xffffffff82151000   621568 vmm.ko (/loaded dir/vmm.ko)\n\t\tContains modules:\n\t\t Id Name\n\t\t 12 vmm\n";

    #[test]
    fn the_path_is_taken_only_from_the_line_for_the_file_and_may_hold_spaces() {
        assert_eq!(
            loaded_module_path(LISTING),
            Some(PathBuf::from("/loaded dir/vmm.ko"))
        );
        // Another file's line, the contained-modules lines, a relative path and no path are no match.
        assert_eq!(
            loaded_module_path(" 2    1 0xffff   621568 zfs.ko (/boot/kernel/zfs.ko)\n"),
            None
        );
        assert_eq!(loaded_module_path("\t\t 12 vmm\n"), None);
        assert_eq!(loaded_module_path(" 7 1 0xffff 5 vmm.ko (vmm.ko)\n"), None);
        assert_eq!(loaded_module_path(" 7 1 0xffff 5 vmm.ko\n"), None);
        assert_eq!(loaded_module_path(""), None);
    }

    #[test]
    fn the_hash_is_of_the_loaded_file_and_not_of_a_stock_one_in_a_module_folder() {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-modfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stock")).unwrap();
        std::fs::create_dir_all(dir.join("ours")).unwrap();
        std::fs::write(dir.join("stock/vmm.ko"), "stock").unwrap();
        std::fs::write(dir.join("ours/vmm.ko"), "ours").unwrap();
        let listing = format!(
            " 7 1 0xffff 5 vmm.ko ({})\n",
            dir.join("ours/vmm.ko").display()
        );
        assert_eq!(module_file_hash(&listing), Some(sha256_hex(b"ours")));
        // An unreadable file is no hash.
        std::fs::remove_file(dir.join("ours/vmm.ko")).unwrap();
        assert_eq!(module_file_hash(&listing), None);
    }

    #[test]
    fn the_id_is_made_from_a_versioned_ordered_list() {
        let parts = vec![("a", "1".to_string()), ("b", "2".to_string())];
        assert_eq!(
            id_of(&parts),
            sha256_hex(b"hairspring-dhyve-input v2\na=1\nb=2\n")
        );
        let swapped = vec![("b", "2".to_string()), ("a", "1".to_string())];
        assert_ne!(id_of(&parts), id_of(&swapped));
    }

    #[test]
    fn the_start_line_gives_twelve_digits_and_says_what_a_seed_needs() {
        let (h, _dir) = host("line");
        let id = compute(&h, &context());
        let line = id.start_line();
        assert!(
            line.starts_with(&format!("dhyve input {}:", &id.id[..12])),
            "{line}"
        );
        assert!(
            line.contains("a seed repeats only with the same input"),
            "{line}"
        );
        assert!(!line.contains(&id.id));
    }

    #[test]
    fn a_link_to_a_file_outside_the_directory_is_recorded_with_the_contents_it_resolves_to() {
        let (h, dir) = host("outside");
        std::fs::write(dir.join("outside.so"), "one").unwrap();
        symlink(dir.join("outside.so"), dir.join("lib/libout.so")).unwrap();
        let first = compute(&h, &context());
        std::fs::write(dir.join("outside.so"), "two").unwrap();
        let second = compute(&h, &context());
        assert_ne!(
            first.id, second.id,
            "the same link and target, other contents"
        );
    }

    #[test]
    fn a_library_entry_that_cannot_be_read_makes_the_part_read_as_incomplete_with_its_name() {
        let (h, dir) = host("dangling");
        symlink(dir.join("missing.so"), dir.join("lib/libgone.so")).unwrap();
        symlink("loop-b", dir.join("lib/loop-a")).unwrap();
        symlink("loop-a", dir.join("lib/loop-b")).unwrap();
        let id = compute(&h, &context());
        let part = &id
            .parts
            .iter()
            .find(|(n, _)| *n == "lib_manifest_sha256")
            .unwrap()
            .1;
        assert!(
            part.starts_with("unknown: libgone.so, loop-a, loop-b; the others "),
            "{part}"
        );
        assert_eq!(id.id.len(), 64);
        // A change in a readable entry still changes the id.
        std::fs::write(dir.join("lib/libx.so"), "changed").unwrap();
        assert_ne!(compute(&h, &context()).id, id.id);
    }

    #[test]
    fn the_restore_arguments_are_in_the_id() {
        let (h, _dir) = host("restore");
        let text = args_text(&h);
        let (_, restore) = text.split_once("\nrestore\n").unwrap();
        assert!(
            restore.contains("dhyve.director.restore.stop_seq=0"),
            "{restore}"
        );
        assert!(
            restore.contains("-r\n/input/state/checkpoint/boot"),
            "{restore}"
        );
        assert!(!restore.starts_with("prepare"));
    }

    #[test]
    fn from_power_on_the_id_is_the_pinned_one_and_has_no_new_part() {
        let (h, _dir) = host("pinned");
        let id = compute(&h, &context());
        // Changed once, when the start began to say which core the guest's processor is on (`-p`).
        assert_eq!(
            id.id,
            "ef0dfa02152d34437c441350e32d4cab4af4a8687d3bb30d4f5ebd2bbf7fdfee"
        );
        assert!(id.parts.iter().all(|(n, _)| *n != "branch_limit_from"));
    }

    #[test]
    fn counting_the_limit_from_the_checkpoint_is_part_of_the_id_and_is_named_when_it_changes() {
        let (h, _dir) = host("from");
        let power_on = compute(&h, &context());
        let shaped = h.clone().with_shape(h.shape.limited_from_checkpoint());
        let from = compute(&shaped, &context());
        assert_ne!(from.id, power_on.id);
        assert!(from
            .parts
            .contains(&("branch_limit_from", "checkpoint".to_string())));
        // The budget is the same number in both; only the way it is counted differs.
        let said = what_changed(&parts_of(&power_on), &from);
        assert!(said.iter().any(|w| w.contains("counted")), "{said:?}");
        assert!(said.iter().any(|w| w.contains("arguments")), "{said:?}");
        // It does not depend on a prepare: nothing but the host and the context goes into it.
        assert_eq!(from, compute(&shaped, &context()));
    }

    #[test]
    fn from_the_checkpoint_the_restore_text_in_the_id_is_made_with_a_count_of_zero() {
        let (h, _dir) = host("zero");
        let shaped = h.with_shape(VmShape::default().limited_from_checkpoint());
        let text = args_text(&shaped);
        let (prepare, restore) = text.split_once("\nrestore\n").unwrap();
        assert!(!prepare.contains("deterministic.max_branches"));
        assert!(restore.contains("deterministic.max_branches=4000000000"));
        assert!(restore.contains("dhyve.director.restore.branch_count=0"));
    }
}
