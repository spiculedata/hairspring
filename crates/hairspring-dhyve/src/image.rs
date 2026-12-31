//! The guest's initial RAM disk for a user's program: the base image, then a second cpio archive, gzip-compressed (see
//! [`crate::gzip`]; the same bytes for the same tree on every host), that holds `hs/argv`, `hs/env`, `hs/cwd`, `hs/tree` (the
//! totals the guest recounts) and the user's tree under `hs/root/`. The kernel unpacks the two in order. The user's files live in
//! a directory of their own and are never merged into `/`, so nothing in the tree can collide with the base image.
//!
//! The archive is made, and its size known, before any VM starts; [`build_image`] then checks the tree and the archive together
//! against the memory (`crate::shape`, which holds the rule) and removes the image when they do not fit.
//! The image is streamed to a new file, 0600, whose name is built from a stamp and nothing else. A file that cannot be
//! created because it exists is an error, and a file this module did create is removed when anything goes wrong.
use crate::cpio::{read_entries, Entry, Writer, MODE_BITS, S_IFDIR, S_IFLNK, S_IFREG};
use crate::error::{InfraError, InfraKind};
use crate::gzip::{find_stream, gunzip, GzipWriter};
use crate::rootwalk::{escape, Node, NodeKind, Tree};
use crate::safe_open::open_regular;
use crate::shape::{Load, TreeLimits};
use crate::userdata::{UserFiles, BRANCH_FILE_TEXT, READY_FILE_TEXT};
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
const READY: &[u8] = b"hs/ready";
const BRANCH: &[u8] = b"hs/branch";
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
    if files.ready {
        w.entry(READY, S_IFREG | DATA_FILE_MODE, READY_FILE_TEXT)
            .map_err(io)?;
    }
    if files.branch {
        w.entry(BRANCH, S_IFREG | DATA_FILE_MODE, BRANCH_FILE_TEXT)
            .map_err(io)?;
    }
    // Before the tree, so an archive the kernel stops unpacking part way has no totals to match.
    let totals = tree.totals();
    let text = format!("entries={} bytes={}\n", totals.entries, totals.bytes);
    w.entry(TREE_TOTALS, S_IFREG | DATA_FILE_MODE, text.as_bytes())
        .map_err(io)?;
    w.entry(ROOT_DIR, S_IFDIR | DIR_MODE, &[]).map_err(io)?;
    tree.nodes.iter().try_for_each(|node| write_node(w, node))
}

/// Copies the base and pads it to the next four-byte place; returns the bytes written.
fn copy_base(base: &Path, out: &mut BufWriter<File>) -> Result<u64, InfraError> {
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
        .map_err(|e| failed("write the image", &e))?;
    Ok(copied + pad as u64)
}

/// Writes the image to `target`, which must not exist: `base`, padding, then the compressed archive. Returns the size of the
/// archive. The image is removed again, with an error that says what memory would do, when the tree and the archive together
/// do not fit `memory_mib`.
pub fn build_image(
    base: &Path,
    target: &Path,
    files: &UserFiles,
    tree: &Tree,
    memory_mib: u32,
) -> Result<u64, InfraError> {
    write_after_base(
        base,
        target,
        |writer: &mut ArchiveWriter| write_all(writer, files, tree),
        |archive_bytes| {
            let load = Load {
                tree_bytes: tree.totals().bytes,
                entries: tree.totals().entries,
                archive_bytes,
            };
            match TreeLimits::refusal(memory_mib, load) {
                Some(words) => Err(InfraError::new(InfraKind::RootFs, words)),
                None => Ok(()),
            }
        },
    )
}

/// How the archive of a Compose project is in the image, for its bundles.
pub(crate) const PLAIN_ENCODING: &str = "none";

/// What the bytes of an archive go through on their way into the image.
pub(crate) trait Packing: Write + Sized {
    fn begin(image: BufWriter<File>) -> Self;
    fn end(self) -> std::io::Result<BufWriter<File>>;
}

impl Packing for GzipWriter<BufWriter<File>> {
    fn begin(image: BufWriter<File>) -> Self {
        GzipWriter::new(image)
    }

    fn end(self) -> std::io::Result<BufWriter<File>> {
        self.finish()
    }
}

/// Not compressed.
impl Packing for BufWriter<File> {
    fn begin(image: BufWriter<File>) -> Self {
        image
    }

    fn end(self) -> std::io::Result<BufWriter<File>> {
        Ok(self)
    }
}

/// The archive of a user's program, compressed as it is written.
type ArchiveWriter = Writer<GzipWriter<BufWriter<File>>>;

/// Writes `base`, padding and the archive that `write` fills to the new file `target`. Returns the size of the archive, once
/// `check` has agreed to it. The image is removed again when anything goes wrong.
pub(crate) fn write_after_base<P: Packing>(
    base: &Path,
    target: &Path,
    write: impl FnOnce(&mut Writer<P>) -> Result<(), InfraError>,
    check: impl FnOnce(u64) -> Result<(), InfraError>,
) -> Result<u64, InfraError> {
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
    let built = write_image(base, file, write)
        .and_then(|archive_bytes| check(archive_bytes).map(|()| archive_bytes));
    if built.is_err() {
        let _ = std::fs::remove_file(target);
    }
    built
}

/// Writes the base and the archive to `file`; the size of the archive.
fn write_image<P: Packing>(
    base: &Path,
    file: File,
    write: impl FnOnce(&mut Writer<P>) -> Result<(), InfraError>,
) -> Result<u64, InfraError> {
    let io = |e: std::io::Error| failed("write the image", &e);
    let mut out = BufWriter::new(file);
    let before = copy_base(base, &mut out)?;
    let mut writer = Writer::new(P::begin(out));
    write(&mut writer)?;
    let mut out = writer.finish().and_then(P::end).map_err(io)?;
    out.flush().map_err(io)?;
    let total = out.get_ref().metadata().map_err(io)?.len();
    Ok(total - before)
}

/// The entries of the archive in a built image: the compressed archive that follows the base, unpacked and read.
pub fn archive_entries(image: &[u8]) -> Result<Vec<Entry>, String> {
    let at = find_stream(image).ok_or("no archive")?;
    let raw = gunzip(&image[at..]).map_err(|e| e.to_string())?;
    read_entries(&raw)
}

/// The same for the image of a Compose project, whose archive is not compressed. Its first entry is the folder `hs`.
pub fn plain_archive_entries(image: &[u8]) -> Result<Vec<Entry>, String> {
    const MAGIC: &[u8] = b"070701";
    const HEADER_BYTES: usize = 110;
    let is_first = |at: &usize| {
        let header = &image[*at..];
        header.starts_with(MAGIC) && header[HEADER_BYTES..].starts_with(b"hs\0")
    };
    let mut places = (0..image.len().saturating_sub(HEADER_BYTES)).step_by(4);
    let at = places.find(is_first).ok_or("no archive")?;
    read_entries(&image[at..])
}

#[cfg(test)]
mod tests {
    use super::*;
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
        build_image(&dir.join("base"), &target, &files(), &tree, 256).unwrap();
        let bytes = std::fs::read(&target).unwrap();
        assert!(
            bytes.starts_with(b"seven!!\0"),
            "the base, then one zero byte of padding"
        );
        let at = crate::gzip::find_stream(&bytes).unwrap();
        assert_eq!(at, 8);
        let entries = archive_entries(&bytes).unwrap();
        let names: Vec<String> = entries
            .iter()
            .map(|e| String::from_utf8_lossy(&e.name).into_owned())
            .collect();
        assert_eq!(
            &names[..6],
            ["hs", "hs/argv", "hs/env", "hs/cwd", "hs/tree", "hs/root"]
        );
        assert!(names.contains(&"hs/root/bin/app".to_string()));
        assert!(names.contains(&"hs/root/proc".to_string()));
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
    fn a_program_saved_once_it_is_ready_has_a_ready_file_after_the_three_data_files_and_no_other_image_has_one(
    ) {
        let dir = scratch("ready-file");
        std::fs::create_dir_all(dir.join("root")).unwrap();
        std::fs::write(dir.join("base"), b"base").unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        let names_of = |files: &UserFiles, out: &str| {
            let target = dir.join(out);
            build_image(&dir.join("base"), &target, files, &tree, 256).unwrap();
            let bytes = std::fs::read(&target).unwrap();
            archive_entries(&bytes).unwrap()
        };
        let plain = names_of(&files(), "plain.cpio");
        let ready = names_of(&files().with_ready_mode(), "ready.cpio");
        let names = |e: &[Entry]| -> Vec<String> {
            e.iter()
                .map(|e| String::from_utf8_lossy(&e.name).into_owned())
                .collect()
        };
        assert!(!names(&plain).contains(&"hs/ready".to_string()));
        assert_eq!(
            &names(&ready)[..6],
            ["hs", "hs/argv", "hs/env", "hs/cwd", "hs/ready", "hs/tree"]
        );
        assert_eq!(ready[4].data, b"pipe\n");
        let mut without = names(&ready);
        without.remove(4);
        assert_eq!(without, names(&plain), "nothing else differs");
    }

    #[test]
    fn the_image_is_0600_and_an_existing_file_is_refused_and_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("exists");
        std::fs::write(dir.join("base"), b"b").unwrap();
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let tree = walk(&dir.join("root")).unwrap();
        let target = dir.join("image.cpio");
        build_image(&dir.join("base"), &target, &files(), &tree, 256).unwrap();
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let before = std::fs::read(&target).unwrap();
        let err = build_image(&dir.join("base"), &target, &files(), &tree, 256).unwrap_err();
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
        let err = build_image(&dir.join("base"), &target, &files(), &tree, 256).unwrap_err();
        assert_eq!(err.kind, InfraKind::RootFs);
        assert!(err.detail.contains("`f`"), "{err}");
        assert!(!target.exists());
        std::fs::remove_file(dir.join("root/f")).unwrap();
        assert_eq!(
            build_image(&dir.join("base"), &target, &files(), &tree, 256)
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
        assert!(build_image(&dir.join("none"), &target, &files(), &tree, 256).is_err());
        assert!(!target.exists());
        assert!(build_image(&dir, &target, &files(), &tree, 256).is_err());
        assert!(!target.exists());
    }

    /// Bytes that do not compress (splitmix64, so the test needs no source of randomness).
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        (0..len.div_ceil(8))
            .flat_map(|_| next().to_le_bytes())
            .take(len)
            .collect()
    }

    fn tree_of(dir: &std::path::Path, files: &[(&str, Vec<u8>)]) -> Tree {
        std::fs::create_dir_all(dir.join("root")).unwrap();
        for (name, data) in files {
            std::fs::write(dir.join("root").join(name), data).unwrap();
        }
        walk(&dir.join("root")).unwrap()
    }

    #[test]
    fn the_same_tree_gives_the_same_image_bytes_from_two_places() {
        let (a, b) = (scratch("same-a"), scratch("same-b"));
        std::fs::write(a.join("base"), b"base").unwrap();
        std::fs::write(b.join("base"), b"base").unwrap();
        let data = [("f", noise(300_000)), ("g", vec![7u8; 200_000])];
        let (tree_a, tree_b) = (tree_of(&a, &data), tree_of(&b, &data));
        build_image(&a.join("base"), &a.join("img"), &files(), &tree_a, 256).unwrap();
        build_image(&b.join("base"), &b.join("img"), &files(), &tree_b, 256).unwrap();
        assert_eq!(
            std::fs::read(a.join("img")).unwrap(),
            std::fs::read(b.join("img")).unwrap()
        );
    }

    /// The image of a tree with files of several sizes, a link, an empty file and an empty directory. A change of these bytes
    /// changes every input id.
    #[test]
    fn the_bytes_of_an_image_are_pinned() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = scratch("pinned");
        std::fs::write(dir.join("base"), b"seven!!").unwrap();
        let mixed: Vec<u8> = noise(700_001)
            .chunks(10_000)
            .flat_map(|c| [c.to_vec(), b"some text that comes again. ".repeat(400)].concat())
            .collect();
        std::fs::create_dir_all(dir.join("root/empty")).unwrap();
        symlink("mixed", dir.join("root/link")).unwrap();
        let data = [
            ("mixed", mixed),
            ("noise", noise(3_000_000)),
            ("none", Vec::new()),
            ("one", vec![1]),
            ("block", vec![9; 64 * 1024]),
        ];
        tree_of(&dir, &data);
        for (name, mode) in [
            ("mixed", 0o755),
            ("noise", 0o644),
            ("none", 0o600),
            ("one", 0o644),
            ("block", 0o644),
            ("empty", 0o755),
            (".", 0o755),
        ] {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(dir.join("root").join(name), mode).unwrap();
        }
        let tree = walk(&dir.join("root")).unwrap();
        build_image(&dir.join("base"), &dir.join("img"), &files(), &tree, 256).unwrap();
        let sha = hairspring_core::environment::sha256_file(&dir.join("img")).unwrap();
        assert_eq!(
            sha,
            "504b66296d1ba95d088460ab3682e5443a6ca53387b14a0a159c2ea963d5cfd4"
        );
    }

    #[test]
    fn the_archive_is_compressed_and_its_size_is_what_the_image_holds_after_the_base() {
        let dir = scratch("packed");
        std::fs::write(dir.join("base"), b"seven!!").unwrap();
        let tree = tree_of(&dir, &[("zeros", vec![0u8; 4_000_000])]);
        let archive =
            build_image(&dir.join("base"), &dir.join("img"), &files(), &tree, 256).unwrap();
        let image = std::fs::read(dir.join("img")).unwrap();
        assert_eq!(
            archive as usize,
            image.len() - 8,
            "the base and its one byte of padding"
        );
        assert!(archive < 100_000, "four million zeros pack to {archive}");
    }

    #[test]
    fn an_empty_tree_and_a_tree_of_many_tiny_files_come_back_whole() {
        let dir = scratch("shapes");
        std::fs::write(dir.join("base"), b"base").unwrap();
        let empty = tree_of(&dir, &[]);
        build_image(&dir.join("base"), &dir.join("empty"), &files(), &empty, 256).unwrap();
        let all = archive_entries(&std::fs::read(dir.join("empty")).unwrap()).unwrap();
        assert_eq!(
            all.len(),
            6 + empty.nodes.len(),
            "the data files, the root and the host's own"
        );
        let tiny: Vec<(String, Vec<u8>)> =
            (0..2_000).map(|i| (format!("f{i}"), vec![b'x'])).collect();
        let borrowed: Vec<(&str, Vec<u8>)> =
            tiny.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
        let dir2 = scratch("tiny");
        std::fs::write(dir2.join("base"), b"base").unwrap();
        let tree = tree_of(&dir2, &borrowed);
        build_image(&dir2.join("base"), &dir2.join("img"), &files(), &tree, 256).unwrap();
        let all = archive_entries(&std::fs::read(dir2.join("img")).unwrap()).unwrap();
        assert_eq!(all.len(), 6 + tree.nodes.len());
    }

    #[test]
    fn a_tree_that_does_not_pack_is_refused_after_the_archive_is_made_and_the_image_is_removed() {
        // 256 MiB of memory takes a 96 MiB tree by the share, but a tree of 90 MiB that does not pack needs 90 + 90 + 101 MiB
        // while it unpacks. The three pages of `etc` the host would add are given as files of whole pages.
        const TREE_PAGES: usize = 90 * 256;
        let at_the_share = |zeros: bool| {
            let all = if zeros {
                vec![0u8; TREE_PAGES * 4096]
            } else {
                noise(TREE_PAGES * 4096)
            };
            let (page, big) = all.split_at(3 * 4096);
            let dir = scratch(if zeros { "pack" } else { "nopack" });
            std::fs::create_dir_all(dir.join("root/etc")).unwrap();
            for (i, name) in ["hosts", "passwd", "group"].iter().enumerate() {
                std::fs::write(
                    dir.join("root/etc").join(name),
                    &page[i * 4096..(i + 1) * 4096],
                )
                .unwrap();
            }
            std::fs::write(dir.join("base"), b"base").unwrap();
            let tree = tree_of(&dir, &[("big", big.to_vec())]);
            assert_eq!(tree.totals().bytes, 90 * 1024 * 1024);
            let built = build_image(&dir.join("base"), &dir.join("img"), &files(), &tree, 256);
            (dir, built)
        };
        let (dir, built) = at_the_share(false);
        let err = built.unwrap_err();
        assert_eq!(err.kind, InfraKind::RootFs);
        assert!(err.detail.contains("`memory_mib` = 320 would do"), "{err}");
        assert!(
            !dir.join("img").exists(),
            "an image that was refused is removed"
        );
        assert!(
            at_the_share(true).1.is_ok(),
            "the same size of zeros packs and fits"
        );
    }
}
