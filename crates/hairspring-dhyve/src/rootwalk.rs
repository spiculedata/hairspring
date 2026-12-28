//! Reading a user's root filesystem directory into a list of entries, without following a link.
//!
//! Every entry is looked at with `lstat`. Directories, regular files and symbolic links are kept as they are, links
//! verbatim (absolute and `..` targets included: they are normal in a container root and resolve inside the guest's
//! chroot). A device node, a FIFO or a socket is skipped under `dev/`, where the guest has its own, and refused anywhere
//! else. Nothing is read from a file here; only its size is taken, so the whole tree can be checked before anything is
//! written.
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The size of a page, which is what the guest's memory gives a file, and a link, to hold its contents.
pub const PAGE_BYTES: u64 = 4096;
/// The most bytes a tree may count, in whole pages (see `Tree::totals`). The kernel unpacks the archive into memory and
/// drops, without an error, what does not fit, so a tree over this is refused here and the guest recounts what it got.
pub const MAX_TREE_BYTES: u64 = 48 * 1024 * 1024;
/// The most entries a tree may hold, the directories the host adds included. Each one costs the guest an inode and a name.
pub const MAX_ENTRIES: usize = 15_000;
/// The longest name or link target accepted: the kernel drops a longer one without an error.
pub const MAX_NAME_BYTES: usize = 4095;
/// The directories the guest mounts over. An entry of the user's tree at one of them must be a directory.
const MOUNT_POINTS: [&str; 3] = ["proc", "sys", "dev"];
const MOUNT_MODE: u32 = 0o755;
/// A directory the program may write to, made when the tree has none.
const TMP: &str = "tmp";
const TMP_MODE: u32 = 0o1777;
const DEV_PREFIX: &[u8] = b"dev/";
const SHOWN_PATH_BYTES: usize = 160;

/// What one entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Dir,
    File { size: u64 },
    Link { target: Vec<u8> },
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
    TooManyEntries,
    TooBig(u64),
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
            TreeError::TooManyEntries => write!(f, "the tree holds more than {MAX_ENTRIES} entries"),
            TreeError::TooBig(n) => write!(
                f,
                "the files count {n} bytes, in whole pages; the most allowed is {MAX_TREE_BYTES}"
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

/// Walks `root`, which may itself be a link and is resolved once.
pub fn walk(root: &Path) -> Result<Tree, TreeError> {
    let root = std::fs::canonicalize(root).map_err(|_| TreeError::NotADirectory)?;
    if !std::fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_dir()) {
        return Err(TreeError::NotADirectory);
    }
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
            if nodes.len() > MAX_ENTRIES {
                return Err(TreeError::TooManyEntries);
            }
        }
        pending.extend(subdirs.into_iter().rev());
    }
    let nodes = with_mount_points(nodes)?;
    if nodes.len() > MAX_ENTRIES {
        return Err(TreeError::TooManyEntries);
    }
    // A link in the mount points' place, or a mount point's own page, adds nothing: the added ones are directories.
    if counted > MAX_TREE_BYTES {
        return Err(TreeError::TooBig(counted));
    }
    Ok(Tree { nodes })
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
        assert_eq!(tree.totals().bytes, 2 * PAGE_BYTES);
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
        assert_eq!(
            walk(&root).unwrap_err(),
            TreeError::TooBig(MAX_TREE_BYTES + PAGE_BYTES)
        );
        f.set_len(MAX_TREE_BYTES).unwrap();
        assert!(walk(&root).is_ok());
    }
}
