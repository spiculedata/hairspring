//! The archive of a file or folder that a service mounts. No link in it is followed: a link goes into the archive as it is, as
//! it would be in a container.
use crate::report::clean;
use crate::room::Room;
use hairspring_dhyve::safe_open::open_regular;
use hairspring_pack::cpio::{self, Meta, MODE_BITS, S_IFDIR, S_IFLNK, S_IFREG};
use hairspring_pack::{BIND_ENTRY, MAX_NAME_BYTES};
use std::fs::{File, Metadata};
use std::io::BufWriter;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug)]
enum Kind {
    Folder,
    File { size: u64 },
    Link { target: Vec<u8> },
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
    pub(crate) left_out: Vec<String>,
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
            let size = found.len();
            (meta(S_IFREG, &found), Kind::File { size })
        } else if found.is_symlink() {
            let target = path.read_link().map_err(failed)?;
            let target = target.as_os_str().as_bytes().to_vec();
            (meta(S_IFLNK, &found), Kind::Link { target })
        } else {
            room.take(&name, 0)?;
            self.left_out.push(clean(&path.display().to_string()));
            return Ok(false);
        };
        let bytes = match &kind {
            Kind::Folder => 0,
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
        left_out: Vec::new(),
    })
}

/// Writes the archive to `out`. A file that has changed since it was listed is an error.
pub(crate) fn write(listing: &Listing, out: &File, stop: &AtomicBool) -> Result<(), String> {
    let mut writer = cpio::Writer::new(BufWriter::new(out));
    for node in &listing.nodes {
        if stop.load(Ordering::SeqCst) {
            return Err("interrupted".into());
        }
        let (name, meta) = (&node.name, &node.meta);
        match &node.kind {
            Kind::Folder => writer.entry_as(name, meta, &[]),
            Kind::Link { target } => writer.entry_as(name, meta, target),
            Kind::File { size } => open_regular(&node.path)
                .and_then(|mut file| writer.entry_from_as(name, meta, *size, &mut file)),
        }
        .map_err(|e| {
            let path = clean(&node.path.display().to_string());
            format!("{path} could not be copied: {e}")
        })?;
    }
    writer.finish().map(|_| ()).map_err(|e| e.to_string())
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
        assert_eq!(listing.left_out, [dir.join("s").display().to_string()]);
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
