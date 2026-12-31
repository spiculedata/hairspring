//! Reads an archive one entry at a time from a stream. It takes only what the packer writes: folders, files and symbolic links
//! with plain names, each once, each in a folder that came before it. So nothing that is unpacked from it can end up outside
//! its own folder.
use super::{pad_for, Meta, HEADER_LEN, MAGIC, S_IFDIR, S_IFLNK, S_IFMT, S_IFREG, TRAILER};
use crate::{tar::plain_name, MAX_NAME_BYTES};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};

/// The packer ends an archive with its trailer. A block's worth of zeros after it is harmless.
const MAX_AFTER_END: u64 = 512;
const DAMAGED: &str = "an archive in it is damaged";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Dir,
    Symlink {
        target: Vec<u8>,
    },
    /// A file, with its bytes. `links` is how many names it has; `inode` tells its other names.
    File {
        size: u64,
        links: u32,
        inode: u32,
    },
    /// Another name of a file that came before.
    Again {
        inode: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub name: Vec<u8>,
    pub meta: Meta,
    pub what: What,
}

/// A file with several names: its metadata, how many names it said it has, and how many came.
struct Shared {
    meta: Meta,
    links: u32,
    seen: u32,
}

pub struct Reader<R: Read> {
    source: R,
    at: u64,
    /// The bytes of the current file that were not read yet.
    left: u64,
    /// Every name so far, and whether it is a folder.
    names: BTreeMap<Vec<u8>, bool>,
    shared: BTreeMap<u32, Shared>,
}

fn unread(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::UnexpectedEof => "an archive in it ends in the middle".into(),
        _ => e.to_string(),
    }
}

impl<R: Read> Reader<R> {
    pub fn new(source: R) -> Reader<R> {
        Reader {
            source,
            at: 0,
            left: 0,
            names: BTreeMap::new(),
            shared: BTreeMap::new(),
        }
    }

    fn take(&mut self, count: usize) -> Result<Vec<u8>, String> {
        let mut bytes = vec![0; count];
        self.source.read_exact(&mut bytes).map_err(|e| unread(&e))?;
        self.at += count as u64;
        Ok(bytes)
    }

    fn padding(&mut self) -> Result<(), String> {
        let zeros = self.take(pad_for(self.at))?;
        zeros
            .iter()
            .all(|b| *b == 0)
            .then_some(())
            .ok_or(DAMAGED.into())
    }

    /// The next entry, or None at the end. What was not read of the file before is passed over.
    pub fn next_entry(&mut self) -> Result<Option<Head>, String> {
        std::io::copy(self, &mut std::io::sink()).map_err(|e| unread(&e))?;
        self.padding()?;
        let head = self.take(HEADER_LEN)?;
        if !head.starts_with(MAGIC) || head.iter().any(u8::is_ascii_lowercase) {
            return Err(DAMAGED.into());
        }
        let field = |index| super::field(&head, index);
        let (inode, links, size) = (field(0)?, field(4)?, field(6)?);
        let meta = Meta {
            mode: field(1)?,
            uid: field(2)?,
            gid: field(3)?,
            mtime: field(5)?,
        };
        if (7..11).chain([12]).any(|index| field(index) != Ok(0)) {
            return Err(DAMAGED.into());
        }
        let name_bytes = field(11)? as usize;
        if !(2..=MAX_NAME_BYTES + 1).contains(&name_bytes) {
            return Err(DAMAGED.into());
        }
        let mut name = self.take(name_bytes)?;
        if name.pop() != Some(0) {
            return Err(DAMAGED.into());
        }
        self.padding()?;
        if name == TRAILER {
            return self.end().map(|()| None);
        }
        self.add_name(&name, meta.mode & S_IFMT == S_IFDIR)?;
        let what = self.what(&meta, inode, links, size)?;
        Ok(Some(Head { name, meta, what }))
    }

    fn add_name(&mut self, name: &[u8], is_dir: bool) -> Result<(), String> {
        if plain_name(name)?.as_deref() != Some(name) {
            return Err("an archive in it has a name that is not a plain path".into());
        }
        let above = name
            .iter()
            .rposition(|b| *b == b'/')
            .map(|end| &name[..end]);
        if above.is_some_and(|folder| self.names.get(folder) != Some(&true)) {
            return Err("an archive in it has a file that is not in a folder".into());
        }
        if self.names.insert(name.to_vec(), is_dir).is_some() {
            return Err("an archive in it has a name twice".into());
        }
        Ok(())
    }

    fn what(&mut self, meta: &Meta, inode: u32, links: u32, size: u32) -> Result<What, String> {
        match (meta.mode & S_IFMT, size) {
            (S_IFDIR, 0) => Ok(What::Dir),
            (S_IFLNK, 1..) if size as usize <= MAX_NAME_BYTES => {
                let target = self.take(size as usize)?;
                if target.contains(&0) {
                    return Err(DAMAGED.into());
                }
                Ok(What::Symlink { target })
            }
            (S_IFREG, _) if links < 2 => Ok(self.file(inode, links, size)),
            (S_IFREG, _) => {
                let new = Shared {
                    meta: *meta,
                    links,
                    seen: 0,
                };
                let shared = self.shared.entry(inode).or_insert(new);
                shared.seen += 1;
                if shared.links != links || shared.meta != *meta {
                    return Err(DAMAGED.into());
                }
                match (shared.seen, size) {
                    (1, _) => Ok(self.file(inode, links, size)),
                    (_, 0) => Ok(What::Again { inode }),
                    _ => Err(DAMAGED.into()),
                }
            }
            _ => Err("an archive in it has something other than files, folders and links".into()),
        }
    }

    fn file(&mut self, inode: u32, links: u32, size: u32) -> What {
        self.left = size.into();
        What::File {
            size: size.into(),
            links: links.max(1),
            inode,
        }
    }

    /// After the trailer: every file had all its names, and nothing follows.
    fn end(&mut self) -> Result<(), String> {
        let mut rest = Vec::new();
        let mut source = self.source.by_ref().take(MAX_AFTER_END + 1);
        source.read_to_end(&mut rest).map_err(|e| unread(&e))?;
        let is_whole = self.shared.values().all(|s| s.seen == s.links);
        if !is_whole || rest.len() as u64 > MAX_AFTER_END || rest.iter().any(|b| *b != 0) {
            return Err(DAMAGED.into());
        }
        Ok(())
    }
}

/// The bytes of the current file.
impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let most = usize::try_from(self.left).map_or(buffer.len(), |n| n.min(buffer.len()));
        let got = self.source.read(&mut buffer[..most])?;
        if got == 0 && most > 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= got as u64;
        self.at += got as u64;
        Ok(got)
    }
}

#[cfg(test)]
#[path = "cpio_read_tests.rs"]
mod tests;
