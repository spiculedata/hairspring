//! Reading a user's root filesystem directory into a list of entries, without following a link.
//!
//! Every entry is looked at with `lstat`. Directories, regular files and symbolic links are kept as they are, links
//! verbatim (absolute and `..` targets included: they are normal in a container root and resolve inside the guest's
//! chroot). A device node, a FIFO or a socket is skipped under `dev/`, where the guest has its own, and refused anywhere
//! else. Nothing is read from a file here; only its size is taken, so the whole tree can be checked before anything is
//! written.
use crate::shape::{Load, TreeLimits};
use hairspring_engine::config::{DHYVE_DEFAULT_MEMORY_MIB, DHYVE_MAX_MEMORY_MIB};
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The size of a page, which is what the guest's memory gives a file, and a link, to hold its contents.
pub const PAGE_BYTES: u64 = 4096;
/// The most bytes a tree may count at the default memory, in whole pages (see `Tree::totals`). The kernel unpacks the archive
/// into memory and drops, without an error, what does not fit, so a tree over its limit is refused here and the guest recounts
/// what it got. A larger `memory_mib` raises the limit (see [`TreeLimits`], which holds the rule).
pub const MAX_TREE_BYTES: u64 = 96 * 1024 * 1024;
/// The most entries a tree may hold at the default memory, the entries the host adds included. Each one costs the guest an
/// inode and a name.
pub const MAX_ENTRIES: usize = 15_000;
/// The longest name or link target accepted: the kernel drops a longer one without an error.
pub const MAX_NAME_BYTES: usize = 4095;
/// The directories the guest mounts over. An entry of the user's tree at one of them must be a directory.
const MOUNT_POINTS: [&str; 3] = ["proc", "sys", "dev"];
const MOUNT_MODE: u32 = 0o755;
/// A directory the program may write to, made when the tree has none.
const TMP: &str = "tmp";
const TMP_MODE: u32 = 0o1777;
const ETC: &str = "etc";
const FILE_MODE: u32 = 0o644;
/// The one file the host fills when the tree has it empty, which is what `docker export` leaves of `etc/hosts`. An empty
/// `etc/passwd` or `etc/group` is the user's own and is left alone.
const FILLED_WHEN_EMPTY: &str = "etc/hosts";
/// What the host gives a tree that has none of these files. A name that resolves to the machine itself, and the one account and group every guest has.
const ETC_FILES: [(&str, &[u8]); 3] = [
    (
        "etc/hosts",
        b"127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n",
    ),
    (
        "etc/passwd",
        b"root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/nonexistent:/bin/false\n",
    ),
    ("etc/group", b"root:x:0:\nnogroup:x:65534:\n"),
];
const DEV_PREFIX: &[u8] = b"dev/";
const SHOWN_PATH_BYTES: usize = 160;

/// What one entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Dir,
    File {
        size: u64,
    },
    Link {
        target: Vec<u8>,
    },
    /// A file the host adds, with its text.
    Text {
        data: &'static [u8],
    },
}

/// One entry of the tree. `rel` is its path below the root, with no leading slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub rel: Vec<u8>,
    /// Where it is on this host; empty for a directory the walk added.
    pub path: PathBuf,
    /// The permission bits and the setuid, setgid and sticky bits.
    pub mode: u32,
    pub kind: NodeKind,
}

/// A tree, parents before their children and the same order every time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub nodes: Vec<Node>,
}

/// What the guest recounts below `hs/root` before it starts the program. Every entry below the root counts: a directory, a
/// regular file, a symbolic link, and each name of a hard link (the archive holds each as a file of its own). The root
/// directory itself, and the archive's own `hs/root` entry, do not. A regular file counts its size rounded up to whole
/// pages, a link one page whatever its target, a directory nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub entries: u64,
    pub bytes: u64,
}

impl Node {
    /// The bytes this entry counts.
    pub fn counted_bytes(&self) -> u64 {
        match &self.kind {
            NodeKind::Dir => 0,
            NodeKind::File { size } => size.div_ceil(PAGE_BYTES).saturating_mul(PAGE_BYTES),
            NodeKind::Text { data } => (data.len() as u64)
                .div_ceil(PAGE_BYTES)
                .saturating_mul(PAGE_BYTES),
            NodeKind::Link { .. } => PAGE_BYTES,
        }
    }
}

impl Tree {
    pub fn totals(&self) -> Totals {
        Totals {
            entries: self.nodes.len() as u64,
            bytes: self
                .nodes
                .iter()
                .fold(0u64, |sum, n| sum.saturating_add(n.counted_bytes())),
        }
    }
}

/// Why a tree cannot be used. Every path in a message is escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeError {
    NotADirectory,
    Unreadable(String),
    Special(String),
    NameTooLong(String),
    MountPoint(String),
    /// More entries than the guest memory takes. `fit` is at least the smallest `memory_mib` that would take them, if any.
    TooManyEntries {
        count: u64,
        limit: u64,
        memory_mib: u32,
        fit: Option<u32>,
        /// The same when the files do not compress at all, so that the archive is as big as they are.
        worst: Option<u32>,
    },
    /// More bytes (in whole pages) than the guest memory takes, with the same `fit`.
    TooBig {
        counted: u64,
        limit: u64,
        memory_mib: u32,
        fit: Option<u32>,
        /// The same when the files do not compress at all, so that the archive is as big as they are.
        worst: Option<u32>,
    },
}

/// The archive is not made yet when a tree is walked, so what is named is the least that the files themselves need; the packed
/// archive is checked once it exists, and may ask for more.
fn fit_hint(fit: Option<u32>, worst: Option<u32>) -> String {
    let Some(least) = fit else {
        return format!("; no `memory_mib` up to {DHYVE_MAX_MEMORY_MIB} would fit them");
    };
    let if_they_do_not_pack = match worst {
        Some(mib) if mib == least => String::new(),
        Some(mib) => format!("; if they do not compress, up to {mib}"),
        None => format!(
            "; if they do not compress, no `memory_mib` up to {DHYVE_MAX_MEMORY_MIB} may do"
        ),
    };
    format!("; the files need a `memory_mib` of at least {least}{if_they_do_not_pack}, and the packed archive is checked next")
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TreeError::NotADirectory => f.write_str("`rootfs` is not a directory"),
            TreeError::Unreadable(p) => write!(f, "`{p}` cannot be read"),
            TreeError::Special(p) => write!(
                f,
                "`{p}` is a device, FIFO or socket, which a root filesystem cannot hold outside dev/"
            ),
            TreeError::NameTooLong(p) => {
                write!(f, "`{p}` has a name or link target over {MAX_NAME_BYTES} bytes")
            }
            TreeError::MountPoint(p) => write!(f, "`{p}` must be a directory"),
            TreeError::TooManyEntries {
                count,
                limit,
                memory_mib,
                fit,
                worst,
            } => write!(
                f,
                "the tree holds {count} entries, more than the {limit} that `memory_mib` = {memory_mib} allows{}",
                fit_hint(*fit, *worst)
            ),
            TreeError::TooBig {
                counted,
                limit,
                memory_mib,
                fit,
                worst,
            } => write!(
                f,
                "the files count {counted} bytes, in whole pages; the most allowed with `memory_mib` = {memory_mib} is {limit}{}",
                fit_hint(*fit, *worst)
            ),
        }
    }
}

impl std::error::Error for TreeError {}

/// `bytes` as text safe to show: printable ASCII as it is, a backslash doubled, everything else as `\xNN`, and cut short.
pub fn escape(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(char::from(*b)),
            other => out.push_str(&format!("\\x{other:02x}")),
        }
        if out.len() >= SHOWN_PATH_BYTES {
            out.push_str("...");
            break;
        }
    }
    out
}

fn join(rel: &[u8], name: &[u8]) -> Vec<u8> {
    if rel.is_empty() {
        name.to_vec()
    } else {
        [rel, b"/", name].concat()
    }
}

fn permissions(meta: &std::fs::Metadata) -> u32 {
    meta.mode() & crate::cpio::MODE_BITS
}

fn check_target(rel: &[u8], target: &[u8]) -> Result<(), TreeError> {
    if target.len() > MAX_NAME_BYTES {
        return Err(TreeError::NameTooLong(escape(rel)));
    }
    Ok(())
}

fn node_of(
    path: PathBuf,
    rel: Vec<u8>,
    meta: &std::fs::Metadata,
) -> Result<Option<Node>, TreeError> {
    let file_type = meta.file_type();
    let (mode, kind) = if file_type.is_dir() {
        (permissions(meta), NodeKind::Dir)
    } else if file_type.is_file() {
        (permissions(meta), NodeKind::File { size: meta.len() })
    } else if file_type.is_symlink() {
        let target = std::fs::read_link(&path)
            .map_err(|_| TreeError::Unreadable(escape(&rel)))?
            .into_os_string()
            .as_bytes()
            .to_vec();
        check_target(&rel, &target)?;
        (0o777, NodeKind::Link { target })
    } else if rel.starts_with(DEV_PREFIX) {
        return Ok(None);
    } else {
        return Err(TreeError::Special(escape(&rel)));
    };
    Ok(Some(Node {
        rel,
        path,
        mode,
        kind,
    }))
}

fn children(dir: &Path, rel: &[u8]) -> Result<Vec<OsString>, TreeError> {
    let unreadable = |_| TreeError::Unreadable(escape(rel));
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(unreadable)? {
        names.push(entry.map_err(unreadable)?.file_name());
    }
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    Ok(names)
}

/// Whether the archive's name for `rel`, which is below `hs/root/`, is one the kernel keeps.
fn name_fits(rel: &[u8]) -> bool {
    crate::image::ROOT_PREFIX.len() + rel.len() <= MAX_NAME_BYTES
}

fn check_name(rel: &[u8]) -> Result<(), TreeError> {
    if name_fits(rel) {
        return Ok(());
    }
    Err(TreeError::NameTooLong(escape(rel)))
}

fn find<'a>(nodes: &'a [Node], rel: &str) -> Option<&'a Node> {
    nodes.iter().find(|n| n.rel == rel.as_bytes())
}

/// A file of the host's own text, in place of an empty one.
fn text_node(rel: &str, data: &'static [u8], mode: u32) -> Node {
    Node {
        rel: rel.as_bytes().to_vec(),
        path: PathBuf::new(),
        mode,
        kind: NodeKind::Text { data },
    }
}

/// The node itself, except that an empty `etc/hosts` gets the text, in its own place and with its own mode.
fn filled(node: Node) -> Node {
    let text = ETC_FILES.iter().find(|(rel, _)| {
        *rel == FILLED_WHEN_EMPTY
            && node.rel == rel.as_bytes()
            && node.kind == NodeKind::File { size: 0 }
    });
    match text {
        Some((rel, data)) => text_node(rel, data, node.mode),
        None => node,
    }
}

/// Gives a tree the `etc` files it lacks, never changing one it has, except an empty `etc/hosts` (what `docker export` leaves), which gets
/// the text: a missing file is added right after its parent. Nothing is added when `etc` is not a
/// directory.
fn with_etc_files(nodes: Vec<Node>) -> Vec<Node> {
    let etc = find(&nodes, ETC).map(|n| n.kind.clone());
    if etc.as_ref().is_some_and(|kind| *kind != NodeKind::Dir) {
        return nodes;
    }
    let missing: Vec<Node> = ETC_FILES
        .iter()
        .filter(|(rel, _)| find(&nodes, rel).is_none())
        .map(|(rel, data)| text_node(rel, data, FILE_MODE))
        .collect();
    let mut out = Vec::with_capacity(nodes.len() + missing.len() + 1);
    if etc.is_none() {
        out.push(Node {
            rel: ETC.as_bytes().to_vec(),
            path: PathBuf::new(),
            mode: MOUNT_MODE,
            kind: NodeKind::Dir,
        });
        out.extend(missing);
        out.extend(nodes);
        return out;
    }
    for node in nodes {
        let is_etc = node.rel == ETC.as_bytes();
        out.push(filled(node));
        if is_etc {
            out.extend(missing.iter().cloned());
        }
    }
    out
}

/// Adds the directories the guest mounts over, and `tmp`, where the tree has none, and checks the mount points are
/// directories where it has them.
fn with_mount_points(mut nodes: Vec<Node>) -> Result<Vec<Node>, TreeError> {
    let mut added = Vec::new();
    for (name, mode, must_be_dir) in MOUNT_POINTS
        .iter()
        .map(|n| (*n, MOUNT_MODE, true))
        .chain([(TMP, TMP_MODE, false)])
    {
        match nodes.iter().find(|n| n.rel == name.as_bytes()) {
            Some(node) if must_be_dir && node.kind != NodeKind::Dir => {
                return Err(TreeError::MountPoint(name.to_string()))
            }
            Some(_) => {}
            None => added.push(Node {
                rel: name.as_bytes().to_vec(),
                path: PathBuf::new(),
                mode,
                kind: NodeKind::Dir,
            }),
        }
    }
    added.append(&mut nodes);
    Ok(added)
}

/// Walks `root`, which may itself be a link and is resolved once, for a guest of the default memory.
pub fn walk(root: &Path) -> Result<Tree, TreeError> {
    walk_for(root, DHYVE_DEFAULT_MEMORY_MIB)
}

/// Walks `root` for a guest of `memory_mib`: the same, with the limits that memory allows. A tree over them is refused with
/// the `memory_mib` that would take it, when there is one.
pub fn walk_for(root: &Path, memory_mib: u32) -> Result<Tree, TreeError> {
    let limits = TreeLimits::for_memory(memory_mib);
    // Past the largest memory's limits nothing would fit, so the walk stops there and the size is not counted any further.
    let ceiling = TreeLimits::for_memory(DHYVE_MAX_MEMORY_MIB);
    let root = std::fs::canonicalize(root).map_err(|_| TreeError::NotADirectory)?;
    if !std::fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_dir()) {
        return Err(TreeError::NotADirectory);
    }
    let too_many = |count: u64, (fit, worst)| TreeError::TooManyEntries {
        count,
        limit: limits.entries as u64,
        memory_mib,
        fit,
        worst,
    };
    let too_big = |counted: u64, (fit, worst)| TreeError::TooBig {
        counted,
        limit: limits.bytes,
        memory_mib,
        fit,
        worst,
    };
    let mut nodes = Vec::new();
    let mut counted = 0u64;
    let mut pending = vec![(root, Vec::new())];
    while let Some((dir, rel)) = pending.pop() {
        let mut subdirs = Vec::new();
        for name in children(&dir, &rel)? {
            let child_rel = join(&rel, name.as_bytes());
            check_name(&child_rel)?;
            let path = dir.join(&name);
            let meta = std::fs::symlink_metadata(&path)
                .map_err(|_| TreeError::Unreadable(escape(&child_rel)))?;
            let Some(node) = node_of(path.clone(), child_rel.clone(), &meta)? else {
                continue;
            };
            counted = counted.saturating_add(node.counted_bytes());
            if node.kind == NodeKind::Dir {
                subdirs.push((path, child_rel));
            }
            nodes.push(node);
            if nodes.len() > ceiling.entries {
                return Err(too_many(nodes.len() as u64, (None, None)));
            }
            if counted > ceiling.bytes {
                return Err(too_big(counted, (None, None)));
            }
        }
        pending.extend(subdirs.into_iter().rev());
    }
    let nodes = with_etc_files(with_mount_points(nodes)?);
    let tree = Tree { nodes };
    let totals = tree.totals();
    let load = Load {
        tree_bytes: totals.bytes,
        entries: totals.entries,
        archive_bytes: 0,
    };
    let fit = || {
        let packed_to_nothing = TreeLimits::memory_that_fits(load);
        let not_packed = Load {
            archive_bytes: load.tree_bytes,
            ..load
        };
        (packed_to_nothing, TreeLimits::memory_that_fits(not_packed))
    };
    // What the host adds counts like what the user has: a tree that only just fits without it is refused with it.
    if totals.bytes > limits.bytes {
        return Err(too_big(totals.bytes, fit()));
    }
    if totals.entries > limits.entries as u64 {
        return Err(too_many(totals.entries, fit()));
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-walk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rels(tree: &Tree) -> Vec<String> {
        tree.nodes
            .iter()
            .map(|n| String::from_utf8_lossy(&n.rel).into_owned())
            .collect()
    }

    #[test]
    fn parents_come_before_children_in_a_fixed_order() {
        let root = scratch("order");
        std::fs::create_dir_all(root.join("b/c")).unwrap();
        std::fs::write(root.join("b/c/f"), b"x").unwrap();
        std::fs::write(root.join("a"), b"yy").unwrap();
        let tree = walk(&root).unwrap();
        let names = rels(&tree);
        let at = |n: &str| names.iter().position(|x| x == n).unwrap();
        assert!(at("b") < at("b/c") && at("b/c") < at("b/c/f"));
        assert!(at("a") < at("b"));
        assert_eq!(
            tree.totals().bytes,
            5 * PAGE_BYTES,
            "two files and the three the host adds"
        );
        assert_eq!(walk(&root).unwrap(), tree);
    }

    #[test]
    fn links_are_kept_as_they_are_and_never_followed() {
        let root = scratch("links");
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::os::unix::fs::symlink("usr/bin", root.join("bin")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("abs")).unwrap();
        std::os::unix::fs::symlink("../../outside", root.join("usr/up")).unwrap();
        std::os::unix::fs::symlink("/nowhere", root.join("dangling")).unwrap();
        let tree = walk(&root).unwrap();
        let link = |rel: &str| {
            tree.nodes
                .iter()
                .find(|n| n.rel == rel.as_bytes())
                .map(|n| n.kind.clone())
        };
        assert_eq!(
            link("bin"),
            Some(NodeKind::Link {
                target: b"usr/bin".to_vec()
            })
        );
        assert_eq!(
            link("abs"),
            Some(NodeKind::Link {
                target: b"/etc/passwd".to_vec()
            })
        );
        assert_eq!(
            link("usr/up"),
            Some(NodeKind::Link {
                target: b"../../outside".to_vec()
            })
        );
        assert!(link("dangling").is_some());
        assert!(!rels(&tree).iter().any(|n| n.starts_with("bin/")));
    }

    #[test]
    fn the_root_itself_may_be_a_link() {
        let base = scratch("rootlink");
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::fs::write(base.join("real/f"), b"1").unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("via")).unwrap();
        assert!(rels(&walk(&base.join("via")).unwrap()).contains(&"f".to_string()));
    }

    #[test]
    fn a_file_or_a_missing_path_is_not_a_root() {
        let base = scratch("notdir");
        std::fs::write(base.join("f"), b"1").unwrap();
        assert_eq!(walk(&base.join("f")).unwrap_err(), TreeError::NotADirectory);
        assert_eq!(
            walk(&base.join("none")).unwrap_err(),
            TreeError::NotADirectory
        );
    }

    extern "C" {
        fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
    }

    fn fifo(path: &Path) {
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o600) }, 0);
    }

    #[test]
    fn a_fifo_is_refused_by_name_and_skipped_under_dev() {
        let root = scratch("fifo");
        std::fs::create_dir_all(root.join("dev")).unwrap();
        fifo(&root.join("dev/log"));
        assert!(!rels(&walk(&root).unwrap()).contains(&"dev/log".to_string()));
        fifo(&root.join("pipe"));
        assert_eq!(walk(&root).unwrap_err(), TreeError::Special("pipe".into()));
    }

    #[test]
    fn setuid_and_the_permission_bits_are_kept() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("modes");
        std::fs::write(root.join("su"), b"x").unwrap();
        std::fs::set_permissions(root.join("su"), std::fs::Permissions::from_mode(0o4755)).unwrap();
        let tree = walk(&root).unwrap();
        let node = tree.nodes.iter().find(|n| n.rel == b"su").unwrap();
        assert_eq!(node.mode, 0o4755);
    }

    #[test]
    fn the_mount_points_and_tmp_are_added_when_missing_and_left_alone_when_there() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("mounts");
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::set_permissions(root.join("tmp"), std::fs::Permissions::from_mode(0o750)).unwrap();
        let tree = walk(&root).unwrap();
        let names = rels(&tree);
        for n in ["proc", "sys", "dev", "tmp"] {
            assert_eq!(names.iter().filter(|x| *x == n).count(), 1, "{n}");
        }
        let tmp = tree.nodes.iter().find(|n| n.rel == b"tmp").unwrap();
        assert_eq!(tmp.mode, 0o750, "the user's own tmp is kept");
        let bare = scratch("mounts-bare");
        let tree = walk(&bare).unwrap();
        let tmp = tree.nodes.iter().find(|n| n.rel == b"tmp").unwrap();
        assert_eq!(tmp.mode, 0o1777);
    }

    #[test]
    fn a_mount_point_that_is_a_file_or_a_link_is_refused() {
        let root = scratch("badmount");
        std::fs::write(root.join("proc"), b"x").unwrap();
        assert_eq!(
            walk(&root).unwrap_err(),
            TreeError::MountPoint("proc".into())
        );
        let root = scratch("badmount2");
        std::os::unix::fs::symlink("/elsewhere", root.join("sys")).unwrap();
        assert_eq!(
            walk(&root).unwrap_err(),
            TreeError::MountPoint("sys".into())
        );
    }

    #[test]
    fn a_name_that_is_too_long_is_refused_and_a_hostile_one_is_escaped() {
        let limit = MAX_NAME_BYTES - crate::image::ROOT_PREFIX.len();
        assert!(name_fits(&vec![b'a'; limit]));
        assert!(!name_fits(&vec![b'a'; limit + 1]));
        assert!(matches!(
            check_name(&vec![b'a'; limit + 1]).unwrap_err(),
            TreeError::NameTooLong(_)
        ));
        assert_eq!(escape(b"a\x1b[0m\\\xff"), "a\\x1b[0m\\\\\\xff");
        assert!(escape(&[b'a'; 1000]).len() < 200);
    }

    #[test]
    fn a_link_target_over_the_limit_is_refused() {
        assert!(check_target(b"l", &vec![b't'; MAX_NAME_BYTES]).is_ok());
        assert!(matches!(
            check_target(b"l", &vec![b't'; MAX_NAME_BYTES + 1]).unwrap_err(),
            TreeError::NameTooLong(_)
        ));
    }

    #[test]
    fn the_sum_of_file_sizes_is_checked_before_anything_is_read() {
        let root = scratch("big");
        let f = std::fs::File::create(root.join("sparse")).unwrap();
        f.set_len(MAX_TREE_BYTES + 1).unwrap();
        let refused = walk(&root).unwrap_err();
        assert!(
            matches!(refused, TreeError::TooBig { counted, limit, memory_mib: 256, fit: Some(320), .. }
                if counted > MAX_TREE_BYTES && limit == MAX_TREE_BYTES),
            "{refused:?}"
        );
        f.set_len(MAX_TREE_BYTES - 4 * PAGE_BYTES).unwrap();
        assert!(walk(&root).is_ok());
    }
}
