//! Turns what `docker export` prints into the archive of an image. Nothing is unpacked on this computer: a name or a link in an
//! image is only ever text here.
use crate::places::clean_path;
use crate::report::clean;
use crate::room::{pages, Room};
use hairspring_pack::cpio::{self, Meta, Placed, S_IFDIR, S_IFLNK, S_IFREG};
use hairspring_pack::tar::{Entry, Kind, Reader};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom};
use std::path::Path;

const FOLDER_MODE: u32 = 0o755;
const LINK_MODE: u32 = 0o777;
/// The name that ends an archive. A file called that would end it early.
const END: &[u8] = b"TRAILER!!!";
/// Made by `docker create`, not by the image: a mark that says "this is Docker", which the guest is not.
const DOCKERS_MARK: &[u8] = b".dockerenv";
/// Files and folders that `docker create` makes or touches. They get the image's time, so that one image always gives the
/// same archive.
const TOUCHED: [&[u8]; 11] = [
    b"dev",
    b"dev/console",
    b"dev/pts",
    b"dev/shm",
    b"etc",
    b"etc/hostname",
    b"etc/hosts",
    b"etc/mtab",
    b"etc/resolv.conf",
    b"proc",
    b"sys",
];
/// The most that is read of a file with accounts.
const MAX_ACCOUNTS: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
enum Item {
    Dir,
    File { meta: Meta, size: u64, at: Placed },
    Symlink { meta: Meta, target: Vec<u8> },
    LeftOut,
}

/// What is known of an image's archive once it is written.
#[derive(Debug, Default)]
pub(crate) struct Contents {
    items: BTreeMap<Vec<u8>, Item>,
    /// The headers of the files with several names, by inode.
    names: BTreeMap<u32, Vec<u64>>,
    /// Devices and FIFOs, which are not in the archive.
    pub(crate) left_out: Vec<String>,
    /// Files whose capabilities are lost.
    pub(crate) capabilities: Vec<String>,
}

/// A text file of an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Text {
    Missing,
    Here(String),
    /// A link, a folder, or something far too large.
    Other,
}

impl Contents {
    /// The bytes and names below `path`, a path in the image: what a copy of that folder takes, at most.
    pub(crate) fn below(&self, path: &str) -> (u64, u64) {
        let path = path.trim_matches('/').as_bytes();
        let folder = [path, b"/"].concat();
        let inside = self.items.range(folder.clone()..);
        let inside = inside.take_while(|(name, _)| name.starts_with(&folder));
        inside.fold((0, 0), |(bytes, names), (_, item)| {
            let more = match item {
                Item::File { size, .. } => pages(*size),
                Item::Symlink { .. } => pages(1),
                Item::Dir | Item::LeftOut => 0,
            };
            (bytes + more, names + 1)
        })
    }

    /// The text of the file `name`, from the archive at `archive`.
    pub(crate) fn text(&self, archive: &Path, name: &str) -> Result<Text, String> {
        let (size, at) = match self.items.get(name.as_bytes()) {
            None => return Ok(Text::Missing),
            Some(Item::File { size, at, .. }) if *size <= MAX_ACCOUNTS => (*size, at.data_at),
            Some(_) => return Ok(Text::Other),
        };
        let read = || {
            let mut file = File::open(archive)?;
            file.seek(SeekFrom::Start(at))?;
            let mut bytes = Vec::new();
            file.take(size).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        read()
            .map(Text::Here)
            .map_err(|e: std::io::Error| e.to_string())
    }
}

struct Conversion<'a> {
    out: cpio::Writer<BufWriter<&'a File>>,
    room: &'a mut Room,
    contents: Contents,
    /// The time for what `docker create` touched.
    created: u32,
}

fn unwritten(e: std::io::Error) -> String {
    format!("its files could not be copied: {e}")
}

fn shown(name: &[u8]) -> String {
    clean(&String::from_utf8_lossy(name))
}

impl Conversion<'_> {
    /// Makes sure that every folder above `name` is there, and is a folder.
    fn folders_above(&mut self, name: &[u8]) -> Result<(), String> {
        let slashes = name.iter().enumerate().filter(|(_, b)| **b == b'/');
        for (end, _) in slashes {
            let folder = &name[..end];
            match self.contents.items.get(folder) {
                Some(Item::Dir) => {}
                Some(_) => return Err("it has a file inside something that is not a folder".into()),
                None => self.folder(folder, &Meta::of_root(S_IFDIR | FOLDER_MODE))?,
            }
        }
        Ok(())
    }

    /// Makes the folder that the image starts its program in, and those above it, where the image does not have them.
    fn start_folder(&mut self, path: &str) -> Result<(), String> {
        let Some(path) = clean_path(path) else {
            return Ok(()); // it is refused where it is used
        };
        let name = path.trim_start_matches('/').as_bytes();
        let slashes = name.iter().enumerate().filter(|(_, b)| **b == b'/');
        let ends = slashes.map(|(at, _)| at).chain([name.len()]);
        for folder in ends.map(|end| &name[..end]).filter(|n| !n.is_empty()) {
            match self.contents.items.get(folder) {
                Some(Item::Dir) => {}
                // A link may lead to it: the guest follows it.
                Some(_) => return Ok(()),
                None => {
                    let meta = Meta {
                        mtime: self.created,
                        ..Meta::of_root(S_IFDIR | FOLDER_MODE)
                    };
                    self.folder(folder, &meta)?;
                }
            }
        }
        Ok(())
    }

    fn folder(&mut self, name: &[u8], meta: &Meta) -> Result<(), String> {
        self.room.take(name, 0)?;
        self.out.entry_as(name, meta, &[]).map_err(unwritten)?;
        self.contents.items.insert(name.to_vec(), Item::Dir);
        Ok(())
    }

    fn symlink(&mut self, name: &[u8], meta: Meta, target: &[u8]) -> Result<Item, String> {
        self.room.take(name, target.len() as u64)?;
        self.out.entry_as(name, &meta, target).map_err(unwritten)?;
        Ok(Item::Symlink {
            meta,
            target: target.to_vec(),
        })
    }

    fn left_out(&mut self, name: &[u8]) -> Result<Item, String> {
        self.room.take(name, 0)?;
        self.contents.left_out.push(shown(name));
        Ok(Item::LeftOut)
    }

    /// Another name of a file. The bytes are in the archive once, as they are in the image: one program can have 400 names.
    fn another_name(&mut self, name: &[u8], target: &[u8]) -> Result<Item, String> {
        match self.contents.items.get(target).cloned() {
            Some(Item::File { meta, size, at }) => {
                self.room.take(name, 0)?;
                let placed = self.out.another_name(name, &meta, &at).map_err(unwritten)?;
                let headers = self.contents.names.entry(at.inode);
                headers
                    .or_insert_with(|| vec![at.header_at])
                    .push(placed.header_at);
                Ok(Item::File { meta, size, at })
            }
            Some(Item::Symlink { meta, target }) => self.symlink(name, meta, &target),
            Some(Item::LeftOut) => self.left_out(name),
            Some(Item::Dir) | None => Err("it has a link to a file that is not there".into()),
        }
    }

    fn entry(&mut self, entry: &Entry, data: &mut dyn Read) -> Result<(), String> {
        let name = entry.name.as_slice();
        if name == DOCKERS_MARK {
            return Ok(());
        }
        if name == END {
            return Err("it has a file with the name that ends an archive (`TRAILER!!!`)".into());
        }
        if self.contents.items.contains_key(name) {
            return Err("it has two files with one name".into());
        }
        self.folders_above(name)?;
        let touched = TOUCHED.contains(&name);
        let meta = |kind: u32| Meta {
            mode: kind | entry.mode,
            uid: entry.uid,
            gid: entry.gid,
            mtime: if touched { self.created } else { entry.mtime },
        };
        let item = match &entry.kind {
            Kind::Dir => return self.folder(name, &meta(S_IFDIR)),
            Kind::File { size } => {
                let meta = meta(S_IFREG);
                self.room.take(name, *size)?;
                let written = self.out.entry_from_as(name, &meta, *size, data);
                Item::File {
                    meta,
                    size: *size,
                    at: written.map_err(unwritten)?,
                }
            }
            Kind::Symlink { target } => {
                let meta = Meta {
                    mode: S_IFLNK | LINK_MODE,
                    ..meta(0)
                };
                self.symlink(name, meta, target)?
            }
            Kind::HardLink { target } => self.another_name(name, target)?,
            Kind::Special => self.left_out(name)?,
        };
        if entry.has_capability {
            self.contents.capabilities.push(shown(name));
        }
        self.contents.items.insert(name.to_vec(), item);
        Ok(())
    }
}

/// Reads an exported image from `source` and writes its archive to `out`, a new file. `created` is the image's time, and
/// `start_folder` the folder that it starts its program in.
pub(crate) fn convert(
    source: impl Read,
    mut out: &File,
    created: u32,
    start_folder: &str,
    room: &mut Room,
) -> Result<Contents, String> {
    let mut tar = Reader::new(BufReader::new(source));
    let mut conversion = Conversion {
        out: cpio::Writer::new(BufWriter::new(out)),
        room,
        contents: Contents::default(),
        created,
    };
    while let Some(entry) = tar.next_entry()? {
        conversion.entry(&entry, &mut tar)?;
    }
    conversion.start_folder(start_folder)?;
    let Conversion {
        out: done,
        contents,
        ..
    } = conversion;
    done.finish().map_err(unwritten)?;
    for headers in contents.names.values() {
        for header in headers {
            cpio::set_links(&mut out, *header, headers.len() as u32).map_err(unwritten)?;
        }
    }
    Ok(contents)
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
