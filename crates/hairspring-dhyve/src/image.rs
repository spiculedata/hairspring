//! The guest's initial RAM disk for a user's program: the base image, then a second cpio archive that holds `hs/argv`,
//! `hs/env`, `hs/cwd`, `hs/tree` (the totals the guest recounts) and the user's tree under `hs/root/`. The kernel unpacks the two in order. The user's files live in
//! a directory of their own and are never merged into `/`, so nothing in the tree can collide with the base image.
//!
//! The image is streamed to a new file, 0600, whose name is built from a stamp and nothing else. A file that cannot be
//! created because it exists is an error, and a file this module did create is removed when anything goes wrong.
use crate::cpio::{Writer, MODE_BITS, S_IFDIR, S_IFLNK, S_IFREG};
use crate::error::{InfraError, InfraKind};
use crate::rootwalk::{escape, Node, NodeKind, Tree};
use crate::safe_open::open_regular;
use crate::userdata::UserFiles;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Where the user's tree is in the archive. The guest changes its root to this directory.
pub const ROOT_PREFIX: &[u8] = b"hs/root/";
const DATA_DIR: &[u8] = b"hs";
const ROOT_DIR: &[u8] = b"hs/root";
const ARGV: &[u8] = b"hs/argv";
const ENV: &[u8] = b"hs/env";
const CWD: &[u8] = b"hs/cwd";
const TREE_TOTALS: &[u8] = b"hs/tree";
const DIR_MODE: u32 = 0o755;
const DATA_FILE_MODE: u32 = 0o644;
const IMAGE_MODE: u32 = 0o600;
const ALIGN: u64 = 4;

fn failed(what: &str, e: &std::io::Error) -> InfraError {
    InfraError::io(what, e)
}

fn write_node<W: Write>(w: &mut Writer<W>, node: &Node) -> Result<(), InfraError> {
    let name = [ROOT_PREFIX, &node.rel].concat();
    let shown = escape(&node.rel);
    let io = |e: std::io::Error| {
        InfraError::new(
            InfraKind::RootFs,
            format!("`{shown}` could not be put in the image ({})", e.kind()),
        )
    };
    match &node.kind {
        NodeKind::Dir => w.entry(&name, S_IFDIR | (node.mode & MODE_BITS), &[]),
        NodeKind::Link { target } => w.entry(&name, S_IFLNK | 0o777, target),
        NodeKind::Text { data } => w.entry(&name, S_IFREG | (node.mode & MODE_BITS), data),
        NodeKind::File { size } => {
            let mut file = open_regular(&node.path).map_err(io)?;
            w.entry_from(&name, S_IFREG | (node.mode & MODE_BITS), *size, &mut file)
        }
    }
    .map_err(io)
}

fn write_all<W: Write>(
    w: &mut Writer<W>,
    files: &UserFiles,
    tree: &Tree,
) -> Result<(), InfraError> {
    let io = |e: std::io::Error| failed("write the image", &e);
    w.entry(DATA_DIR, S_IFDIR | DIR_MODE, &[]).map_err(io)?;
    for (name, data) in [(ARGV, &files.argv), (ENV, &files.env), (CWD, &files.cwd)] {
        w.entry(name, S_IFREG | DATA_FILE_MODE, data).map_err(io)?;
    }
    // Before the tree, so an archive the kernel stops unpacking part way has no totals to match.
    let totals = tree.totals();
    let text = format!("entries={} bytes={}\n", totals.entries, totals.bytes);
    w.entry(TREE_TOTALS, S_IFREG | DATA_FILE_MODE, text.as_bytes())
        .map_err(io)?;
    w.entry(ROOT_DIR, S_IFDIR | DIR_MODE, &[]).map_err(io)?;
    tree.nodes.iter().try_for_each(|node| write_node(w, node))
}

fn copy_base(base: &Path, out: &mut BufWriter<File>) -> Result<(), InfraError> {
    let mut source = File::open(base).map_err(|e| failed("open the base image", &e))?;
    if !source.metadata().is_ok_and(|m| m.is_file()) {
        return Err(InfraError::new(
            InfraKind::Settings,
            "the base image is not a regular file",
        ));
    }
    let copied = std::io::copy(&mut source, out).map_err(|e| failed("copy the base image", &e))?;
    // The kernel reads a second archive only at a four-byte aligned place, and skips zero bytes to reach it.
    let pad = ((ALIGN - copied % ALIGN) % ALIGN) as usize;
    out.write_all(&[0u8; ALIGN as usize][..pad])
        .map_err(|e| failed("write the image", &e))
}

/// Writes the image to `target`, which must not exist: `base`, padding, then the archive.
pub fn build_image(
    base: &Path,
    target: &Path,
    files: &UserFiles,
    tree: &Tree,
) -> Result<(), InfraError> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| failed("create the image directory", &e))?;
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(IMAGE_MODE)
        .open(target)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => InfraError::new(
                InfraKind::FileOperation,
                "an image from an earlier run is still there",
            ),
            _ => failed("create the image", &e),
        })?;
    let built = write_image(base, file, files, tree);
    if built.is_err() {
        let _ = std::fs::remove_file(target);
    }
    built
}

fn write_image(base: &Path, file: File, files: &UserFiles, tree: &Tree) -> Result<(), InfraError> {
    let mut out = BufWriter::new(file);
    copy_base(base, &mut out)?;
    let mut writer = Writer::new(out);
    write_all(&mut writer, files, tree)?;
    writer
        .finish()
        .and_then(|mut out| out.flush())
        .map_err(|e| failed("write the image", &e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpio::{first_archive, read_entries};
    use crate::rootwalk::walk;
    use crate::userdata::user_files;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hs-dhyve-image-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files() -> UserFiles {
        user_files(
            &["/bin/app".to_string(), "x".to_string()],
            &BTreeMap::new(),
            Some("/work"),
        )
        .unwrap()
    }

    #[test]
    fn the_archive_follows_the_base_at_an_aligned_place_and_holds_the_data_files_first() {
        let dir = scratch("layout");
        std::fs::create_dir_all(dir.join("root/bin")).unwrap();
        std::fs::write(dir.join("root/bin/app"), b"ELF").unwrap();
        std::fs::write(dir.join("base"), b"seven!!").unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        let target = dir.join("out/image.cpio");
        build_image(&dir.join("base"), &target, &files(), &tree).unwrap();
        let bytes = std::fs::read(&target).unwrap();
        assert!(
            bytes.starts_with(b"seven!!\0"),
            "the base, then one zero byte of padding"
        );
        let at = first_archive(&bytes).unwrap();
        assert_eq!(at, 8);
        let names: Vec<String> = read_entries(&bytes[at..])
            .unwrap()
            .iter()
            .map(|e| String::from_utf8_lossy(&e.name).into_owned())
            .collect();
        assert_eq!(
            &names[..6],
            ["hs", "hs/argv", "hs/env", "hs/cwd", "hs/tree", "hs/root"]
        );
        assert!(names.contains(&"hs/root/bin/app".to_string()));
        assert!(names.contains(&"hs/root/proc".to_string()));
        let entries = read_entries(&bytes[at..]).unwrap();
        assert_eq!(entries[1].data, b"/bin/app\0x\0");
        assert_eq!(entries[3].data, b"/work\0");
        let totals = tree.totals();
        assert_eq!(
            entries[4].data,
            format!("entries={} bytes={}\n", totals.entries, totals.bytes).into_bytes(),
            "the totals the guest recounts before it starts anything"
        );
    }

    #[test]
    fn the_image_is_0600_and_an_existing_file_is_refused_and_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("exists");
        std::fs::write(dir.join("base"), b"b").unwrap();
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        let target = dir.join("image.cpio");
        build_image(&dir.join("base"), &target, &files(), &tree).unwrap();
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let before = std::fs::read(&target).unwrap();
        let err = build_image(&dir.join("base"), &target, &files(), &tree).unwrap_err();
        assert_eq!(err.kind, InfraKind::FileOperation);
        assert_eq!(std::fs::read(&target).unwrap(), before);
    }

    #[test]
    fn a_file_that_goes_away_or_changes_after_the_walk_fails_the_build_and_removes_the_image() {
        let dir = scratch("changed");
        std::fs::write(dir.join("base"), b"base").unwrap();
        std::fs::create_dir_all(dir.join("root")).unwrap();
        std::fs::write(dir.join("root/f"), b"12345").unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        std::fs::write(dir.join("root/f"), b"123456789").unwrap();
        let target = dir.join("image.cpio");
        let err = build_image(&dir.join("base"), &target, &files(), &tree).unwrap_err();
        assert_eq!(err.kind, InfraKind::RootFs);
        assert!(err.detail.contains("`f`"), "{err}");
        assert!(!target.exists());
        std::fs::remove_file(dir.join("root/f")).unwrap();
        assert_eq!(
            build_image(&dir.join("base"), &target, &files(), &tree)
                .unwrap_err()
                .kind,
            InfraKind::RootFs
        );
        assert!(!target.exists());
    }

    #[test]
    fn a_base_that_is_missing_or_not_a_file_is_an_error_and_leaves_no_image() {
        let dir = scratch("nobase");
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        let target = dir.join("image.cpio");
        assert!(build_image(&dir.join("none"), &target, &files(), &tree).is_err());
        assert!(!target.exists());
        assert!(build_image(&dir, &target, &files(), &tree).is_err());
        assert!(!target.exists());
    }
}
