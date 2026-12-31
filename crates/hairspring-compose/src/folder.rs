//! The archive of a file or folder that a service mounts. No link in it is followed: a link goes into the archive as it is, as
//! it would be in a container.
use crate::report::clean;
use crate::room::Room;
use hairspring_dhyve::safe_open::open_regular;
use hairspring_pack::cpio::{self, Meta, Placed, MODE_BITS, S_IFDIR, S_IFLNK, S_IFREG};
use hairspring_pack::{BIND_ENTRY, MAX_NAME_BYTES};
use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::BufWriter;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug)]
enum Kind {
    Folder,
    File {
        size: u64,
    },
    /// Another name of the file that is `first` in the list.
    Name {
        first: usize,
    },
    Link {
        target: Vec<u8>,
    },
}

#[derive(Debug)]
struct Node {
    path: PathBuf,
    name: Vec<u8>,
    meta: Meta,
    kind: Kind,
}

/// What will be in the archive. It is listed before anything is written, so that the pack cannot come to hold itself.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    nodes: Vec<Node>,
    /// Sockets, devices and FIFOs, which are not in the archive.
    pub(crate) left_out: Vec<PathBuf>,
    /// Where the files that have several names are in `nodes`, by device and inode.
    names: BTreeMap<(u64, u64), usize>,
}

fn unreadable(path: &Path, e: &std::io::Error) -> String {
    format!("{} cannot be read: {e}", clean(&path.display().to_string()))
}

fn meta(kind: u32, found: &Metadata) -> Meta {
    Meta {
        mode: kind | (found.mode() & MODE_BITS),
        uid: found.uid(),
        gid: found.gid(),
        mtime: u32::try_from(found.mtime().max(0)).unwrap_or(u32::MAX),
    }
}

impl Listing {
    /// A file, or another name of one that is in the list already.
    fn file(&mut self, found: &Metadata) -> Kind {
        let id = (found.dev(), found.ino());
        self.file_with(id, found.nlink(), found.len())
    }

    /// `id` is the device and the inode: the same inode on another device is another file.
    fn file_with(&mut self, id: (u64, u64), names: u64, size: u64) -> Kind {
        if names > 1 {
            let first = self.names.entry(id);
            let first = *first.or_insert(self.nodes.len());
            if first != self.nodes.len() {
                return Kind::Name { first };
            }
        }
        Kind::File { size }
    }

    /// Gives what belongs to `user`, and a folder that Docker would make, to another owner.
    pub(crate) fn give(&mut self, user: u32, uid: u32, gid: u32) {
        for node in &mut self.nodes {
            // Only a folder that is not there has no path.
            if node.meta.uid == user || node.path.as_os_str().is_empty() {
                (node.meta.uid, node.meta.gid) = (uid, gid);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn owners(&self) -> Vec<(u32, u32)> {
        self.nodes
            .iter()
            .map(|n| (n.meta.uid, n.meta.gid))
            .collect()
    }

    fn add(&mut self, path: PathBuf, name: Vec<u8>, room: &mut Room) -> Result<bool, String> {
        let failed = |e| unreadable(&path, &e);
        if name.len() > MAX_NAME_BYTES {
            let shown = clean(&path.display().to_string());
            return Err(format!("{shown} has a name over {MAX_NAME_BYTES} bytes"));
        }
        let found = path.symlink_metadata().map_err(failed)?;
        let (meta, kind) = if found.is_dir() {
            (meta(S_IFDIR, &found), Kind::Folder)
        } else if found.is_file() {
            (meta(S_IFREG, &found), self.file(&found))
        } else if found.is_symlink() {
            let target = path.read_link().map_err(failed)?;
            let target = target.as_os_str().as_bytes().to_vec();
            (meta(S_IFLNK, &found), Kind::Link { target })
        } else {
            room.take(&name, 0)?;
            self.left_out.push(path);
            return Ok(false);
        };
        let bytes = match &kind {
            Kind::Folder | Kind::Name { .. } => 0,
            Kind::File { size } => *size,
            Kind::Link { target } => target.len() as u64,
        };
        room.take(&name, bytes)?;
        let is_folder = matches!(kind, Kind::Folder);
        self.nodes.push(Node {
            path,
            name,
            meta,
            kind,
        });
        Ok(is_folder)
    }
}

/// Lists the file or folder at `path`, which is a real path with no link in it. The order is the same every time.
pub(crate) fn list(path: &Path, room: &mut Room, stop: &AtomicBool) -> Result<Listing, String> {
    let mut listing = Listing::default();
    let mut pending = vec![(path.to_path_buf(), BIND_ENTRY.as_bytes().to_vec())];
    while let Some((path, name)) = pending.pop() {
        if stop.load(Ordering::SeqCst) {
            return Err("interrupted".into());
        }
        if !listing.add(path.clone(), name.clone(), room)? {
            continue;
        }
        let failed = |e| unreadable(&path, &e);
        let mut inside = Vec::new();
        for entry in path.read_dir().map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = [&name, &b"/"[..], entry.file_name().as_bytes()].concat();
            inside.push((entry.path(), name));
        }
        inside.sort_by(|a, b| b.1.cmp(&a.1));
        pending.extend(inside);
    }
    Ok(listing)
}

/// An empty folder, for a mounted folder that does not exist and that Docker would make.
pub(crate) fn empty(room: &mut Room) -> Result<Listing, String> {
    room.take(BIND_ENTRY.as_bytes(), 0)?;
    let node = Node {
        path: PathBuf::new(),
        name: BIND_ENTRY.into(),
        meta: Meta::of_root(S_IFDIR | 0o755),
        kind: Kind::Folder,
    };
    Ok(Listing {
        nodes: vec![node],
        ..Listing::default()
    })
}

/// Writes the archive to `out`. A file that has changed since it was listed is an error.
pub(crate) fn write(listing: &Listing, out: &File, stop: &AtomicBool) -> Result<(), String> {
    let mut writer = cpio::Writer::new(BufWriter::new(out));
    // The files written so far, and where the headers of all names of each are.
    let mut files: BTreeMap<usize, (Placed, Vec<u64>)> = BTreeMap::new();
    for (place, node) in listing.nodes.iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            return Err("interrupted".into());
        }
        let (name, meta) = (&node.name, &node.meta);
        match &node.kind {
            Kind::Folder => writer.entry_as(name, meta, &[]).map(|_| ()),
            Kind::Link { target } => writer.entry_as(name, meta, target).map(|_| ()),
            Kind::File { size } => open_regular(&node.path)
                .and_then(|mut file| writer.entry_from_as(name, meta, *size, &mut file))
                .map(|placed| {
                    files.insert(place, (placed, vec![placed.header_at]));
                }),
            Kind::Name { first } => match files.get_mut(first) {
                Some((placed, headers)) => writer
                    .another_name(name, meta, placed)
                    .map(|own| headers.push(own.header_at)),
                None => Err(std::io::Error::other("its first name is not there")),
            },
        }
        .map_err(|e| {
            let path = clean(&node.path.display().to_string());
            format!("{path} could not be copied: {e}")
        })?;
    }
    writer.finish().map_err(|e| e.to_string())?;
    let mut out = out;
    for (_, headers) in files.values().filter(|(_, headers)| headers.len() > 1) {
        for header in headers {
            cpio::set_links(&mut out, *header, headers.len() as u32).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::Work;
    use hairspring_pack::cpio::{read_entries, Entry};
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn go() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn archived(work: &Work, listing: &Listing) -> Result<Vec<Entry>, String> {
        let path = work.path("out");
        let _ = std::fs::remove_file(&path);
        write(listing, &File::create_new(&path).unwrap(), &go())?;
        read_entries(&std::fs::read(&path).unwrap())
    }

    fn names(entries: &[Entry]) -> Vec<String> {
        let text = |e: &Entry| String::from_utf8(e.name.clone()).unwrap();
        entries.iter().map(text).collect()
    }

    #[test]
    fn a_folder_is_copied_with_its_links_as_they_are() {
        let work = Work::new(&std::env::temp_dir()).unwrap();
        let dir = work.path("in");
        std::fs::create_dir_all(dir.join("b/c")).unwrap();
        std::fs::write(dir.join("b/c/f"), "text").unwrap();
        std::fs::write(dir.join("b.txt"), "").unwrap();
        symlink("/etc/passwd", dir.join("out")).unwrap();
        symlink("b", dir.join("l")).unwrap();
        let mode = std::fs::Permissions::from_mode(0o640);
        std::fs::set_permissions(dir.join("b/c/f"), mode).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.join("s")).unwrap();
        let listing = list(&dir, &mut Room::default(), &go()).unwrap();
        assert_eq!(listing.left_out, [dir.join("s")]);
        let entries = archived(&work, &listing).unwrap();
        assert_eq!(
            names(&entries),
            [
                "data",
                "data/b",
                "data/b/c",
                "data/b/c/f",
                "data/b.txt",
                "data/l",
                "data/out"
            ]
        );
        let file = &entries[3];
        assert_eq!(
            (file.data.as_slice(), file.mode),
            (&b"text"[..], S_IFREG | 0o640)
        );
        let found = std::fs::metadata(dir.join("b/c/f")).unwrap();
        assert_eq!(
            (file.uid, i64::from(file.mtime)),
            (found.uid(), found.mtime())
        );
        assert_eq!(entries[6].data, b"/etc/passwd");
    }

    #[test]
    fn a_single_file_is_the_first_entry_and_a_missing_folder_is_an_empty_one() {
        let work = Work::new(&std::env::temp_dir()).unwrap();
        std::fs::write(work.path("f"), "x").unwrap();
        let mut room = Room::default();
        let listing = list(&work.path("f"), &mut room, &go()).unwrap();
        let entries = archived(&work, &listing).unwrap();
        assert_eq!(names(&entries), ["data"]);
        assert_eq!(entries[0].data, b"x");
        let entries = archived(&work, &empty(&mut room).unwrap()).unwrap();
        assert_eq!(
            (names(&entries), entries[0].mode),
            (vec!["data".into()], S_IFDIR | 0o755)
        );
    }

    #[test]
    fn a_file_with_several_names_is_one_file_and_takes_room_once() {
        let work = Work::new(&std::env::temp_dir()).unwrap();
        let dir = work.path("in");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a"), "x").unwrap();
        std::fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
        // A name that is not in the folder does not count.
        std::fs::write(work.path("c"), "y").unwrap();
        std::fs::hard_link(work.path("c"), dir.join("c")).unwrap();
        let mut room = Room::default();
        let listing = list(&dir, &mut room, &go()).unwrap();
        let entries = archived(&work, &listing).unwrap();
        let seen: Vec<_> = entries[1..]
            .iter()
            .map(|e| (e.inode, e.links, e.data.as_slice()))
            .collect();
        assert_eq!(seen, [(2, 2, &b"x"[..]), (2, 2, b""), (3, 1, b"y")]);
        assert_eq!((room.count().bytes, room.count().entries), (8192, 4));
    }

    #[test]
    fn two_names_are_one_file_only_with_the_same_device_and_inode() {
        let mut listing = Listing::default();
        let mut add = |id| {
            let kind = listing.file_with(id, 2, 1);
            let first = match kind {
                Kind::Name { first } => Some(first),
                _ => None,
            };
            listing.nodes.push(Node {
                path: PathBuf::new(),
                name: Vec::new(),
                meta: Meta {
                    mode: S_IFREG,
                    uid: 0,
                    gid: 0,
                    mtime: 0,
                },
                kind,
            });
            first
        };
        let seen = [(1, 5), (2, 5), (1, 6), (1, 5), (2, 5), (1, 6)].map(&mut add);
        assert_eq!(seen, [None, None, None, Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn a_file_that_became_a_link_or_changed_is_not_copied() {
        let work = Work::new(&std::env::temp_dir()).unwrap();
        let dir = work.path("in");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("f"), "x").unwrap();
        let listing = list(&dir, &mut Room::default(), &go()).unwrap();
        std::fs::write(dir.join("f"), "longer").unwrap();
        assert!(archived(&work, &listing).is_err());
        std::fs::remove_file(dir.join("f")).unwrap();
        symlink("/etc/hosts", dir.join("f")).unwrap();
        assert!(archived(&work, &listing).is_err());
    }
}
