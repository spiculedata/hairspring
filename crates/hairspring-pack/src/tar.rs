//! The part of the tar format that is needed here: a reader for what `docker export` prints (ustar, with PAX or GNU long
//! names), and a writer of plain files for the pack itself. The reader takes one entry after the other from a stream, holds no
//! file in memory, and trusts nothing it reads: a name comes back only when it is a plain path below the root.
use crate::{MAX_COMPONENT_BYTES, MAX_NAME_BYTES};
use std::io::{ErrorKind, Read, Write};

const BLOCK: usize = 512;
/// The most bytes that may describe one entry (its long name, its attributes). An attribute is at most 64 KiB on Linux.
const MAX_EXTRA_BYTES: u64 = 1024 * 1024;
/// The size of the largest file the reader takes: a `newc` archive cannot hold a larger one.
const MAX_FILE_BYTES: u64 = u32::MAX as u64;
/// The most headers in a row that are not a file: descriptions of the next one, notes for all, and the root folder.
const MAX_HEADERS_BETWEEN: usize = 64;
const CAPABILITY: &[u8] = b"SCHILY.xattr.security.capability";
const COPY_BUFFER: usize = 64 * 1024;

// Where the fields of a header are.
const NAME: std::ops::Range<usize> = 0..100;
const MODE: std::ops::Range<usize> = 100..108;
const UID: std::ops::Range<usize> = 108..116;
const GID: std::ops::Range<usize> = 116..124;
const SIZE: std::ops::Range<usize> = 124..136;
const MTIME: std::ops::Range<usize> = 136..148;
const CHECKSUM: std::ops::Range<usize> = 148..156;
const KIND: usize = 156;
const LINK: std::ops::Range<usize> = 157..257;
const MAGIC: std::ops::Range<usize> = 257..265;
const PREFIX: std::ops::Range<usize> = 345..500;
const USTAR: &[u8] = b"ustar\x0000";

/// What an entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    File {
        size: u64,
    },
    Dir,
    /// A symbolic link, with its text as it is.
    Symlink {
        target: Vec<u8>,
    },
    /// Another name of the entry that is called `target`.
    HardLink {
        target: Vec<u8>,
    },
    /// A device or a FIFO.
    Special,
}

/// One entry. The name has no `/` at its start or end, and no `.` or `..` in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub kind: Kind,
    /// The permission bits only.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    /// Seconds since 1970; a time that an archive cannot hold is the nearest one that it can.
    pub mtime: u32,
    /// The file has capabilities.
    pub has_capability: bool,
}

/// What came before an entry to describe it.
#[derive(Default)]
struct Extra {
    path: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    uid: Option<u64>,
    gid: Option<u64>,
    mtime: Option<u64>,
    capability: bool,
}

/// Reads a tar from a stream.
pub struct Reader<R: Read> {
    source: R,
    /// The bytes of the current entry that were not read yet, and the padding after them.
    left: u64,
    padding: u64,
}

fn text(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::UnexpectedEof => "it ends in the middle".into(),
        _ => e.to_string(),
    }
}

/// A path as an archive may have it: no `/` at its start, no empty part, no `.` or `..`, nothing too long. None for the root
/// itself.
pub fn plain_name(name: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let name = name.strip_prefix(b"./").unwrap_or(name);
    let name = name.strip_suffix(b"/").unwrap_or(name);
    if name.is_empty() || name == b"." {
        return Ok(None);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(format!("a name in it is over {MAX_NAME_BYTES} bytes"));
    }
    let bad = |part: &[u8]| part.is_empty() || part == b"." || part == b"..";
    if name.contains(&0) || name.split(|b| *b == b'/').any(bad) {
        return Err("a name in it is not a plain path below the root".into());
    }
    if name
        .split(|b| *b == b'/')
        .any(|p| p.len() > MAX_COMPONENT_BYTES)
    {
        return Err(format!(
            "a file or folder name in it is over {MAX_COMPONENT_BYTES} bytes"
        ));
    }
    Ok(Some(name.to_vec()))
}

/// A field up to its first NUL.
fn string(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    &field[..end]
}

/// A number in a header: octal digits, or for a large one the bytes themselves after a first byte of 0x80.
fn number(field: &[u8]) -> Result<u64, String> {
    let bad = || "a number in it cannot be read".to_string();
    if field[0] == 0x80 {
        return field[1..].iter().try_fold(0u64, |n, b| {
            n.checked_mul(256)
                .map(|n| n + u64::from(*b))
                .ok_or_else(bad)
        });
    }
    let digits = std::str::from_utf8(string(field)).map_err(|_| bad())?;
    match digits.trim_matches(' ') {
        "" => Ok(0),
        digits if digits.bytes().all(|b| b.is_ascii_digit()) => {
            u64::from_str_radix(digits, 8).map_err(|_| bad())
        }
        _ => Err(bad()),
    }
}

fn decimal(value: &[u8]) -> Result<u64, String> {
    let bad = || "a number in it cannot be read".to_string();
    let digits = std::str::from_utf8(value).map_err(|_| bad())?;
    digits.parse().map_err(|_| bad())
}

fn checksum(header: &[u8; BLOCK]) -> u64 {
    let sum = |bytes: &[u8]| bytes.iter().map(|b| u64::from(*b)).sum::<u64>();
    let blank = CHECKSUM.len() as u64 * u64::from(b' ');
    sum(&header[..CHECKSUM.start]) + blank + sum(&header[CHECKSUM.end..])
}

/// Reads `LENGTH KEY=VALUE\n` records.
fn pax(mut records: &[u8], extra: &mut Extra) -> Result<(), String> {
    let bad = || "an extended header in it cannot be read".to_string();
    while !records.is_empty() {
        let space = records.iter().position(|b| *b == b' ').ok_or_else(bad)?;
        let length = usize::try_from(decimal(&records[..space])?).map_err(|_| bad())?;
        let record = records
            .get(space + 1..length)
            .and_then(|r| r.strip_suffix(b"\n"))
            .ok_or_else(bad)?;
        let equals = record.iter().position(|b| *b == b'=').ok_or_else(bad)?;
        let (key, value) = (&record[..equals], &record[equals + 1..]);
        match key {
            b"path" => extra.path = Some(value.to_vec()),
            b"linkpath" => extra.link = Some(value.to_vec()),
            b"size" => extra.size = Some(decimal(value)?),
            b"uid" => extra.uid = Some(decimal(value)?),
            b"gid" => extra.gid = Some(decimal(value)?),
            b"mtime" => {
                let whole = value.split(|b| *b == b'.').next().unwrap_or_default();
                let before_1970 = whole.starts_with(b"-");
                extra.mtime = Some(if before_1970 { 0 } else { decimal(whole)? });
            }
            CAPABILITY => extra.capability = true,
            _ if key.starts_with(b"GNU.sparse") => {
                return Err("it holds a file with holes, which this command does not read".into())
            }
            _ => {}
        }
        records = &records[length..];
    }
    Ok(())
}

fn owner(value: u64) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| "an owner in it is not a number Linux has".into())
}

impl<R: Read> Reader<R> {
    pub fn new(source: R) -> Reader<R> {
        Reader {
            source,
            left: 0,
            padding: 0,
        }
    }

    fn skip(&mut self, count: u64) -> Result<(), String> {
        let skipped = std::io::copy(&mut self.source.by_ref().take(count), &mut std::io::sink())
            .map_err(|e| text(&e))?;
        if skipped < count {
            return Err("it ends in the middle".into());
        }
        Ok(())
    }

    fn block(&mut self) -> Result<[u8; BLOCK], String> {
        let mut block = [0u8; BLOCK];
        self.source.read_exact(&mut block).map_err(|e| text(&e))?;
        Ok(block)
    }

    /// The whole of a small entry that describes the next one.
    fn describing(&mut self, size: u64) -> Result<Vec<u8>, String> {
        if size > MAX_EXTRA_BYTES {
            return Err("an entry in it has a description that is too long".into());
        }
        let mut bytes = Vec::new();
        self.source
            .by_ref()
            .take(size)
            .read_to_end(&mut bytes)
            .map_err(|e| text(&e))?;
        if (bytes.len() as u64) < size {
            return Err("it ends in the middle".into());
        }
        self.skip(padding(size))?;
        Ok(bytes)
    }

    /// The next entry, or None at the end of the archive. What was not read of the entry before is passed over.
    pub fn next_entry(&mut self) -> Result<Option<Entry>, String> {
        self.skip(self.left + self.padding)?;
        (self.left, self.padding) = (0, 0);
        let mut extra = Extra::default();
        for _ in 0..=MAX_HEADERS_BETWEEN {
            let header = self.block()?;
            if header == [0u8; BLOCK] {
                return Ok(None);
            }
            if number(&header[CHECKSUM])? != checksum(&header) {
                return Err("a header in it is damaged".into());
            }
            let size = number(&header[SIZE])?;
            match header[KIND] {
                b'x' => {
                    let records = self.describing(size)?;
                    pax(&records, &mut extra)?;
                }
                // For the whole archive. Docker writes none; the notes that others put there say nothing about a file.
                b'g' => {
                    self.describing(size)?;
                }
                b'L' => extra.path = Some(string(&self.describing(size)?).to_vec()),
                b'K' => extra.link = Some(string(&self.describing(size)?).to_vec()),
                _ => {
                    if let Some(entry) = self.entry(&header, size, std::mem::take(&mut extra))? {
                        return Ok(Some(entry));
                    }
                }
            }
        }
        Err("it has too many headers in a row that are not a file".into())
    }

    /// The entry a header is for. None for the root folder itself.
    fn entry(
        &mut self,
        header: &[u8; BLOCK],
        size: u64,
        extra: Extra,
    ) -> Result<Option<Entry>, String> {
        let short = string(&header[NAME]);
        let name = extra.path.unwrap_or_else(|| {
            let prefix = string(&header[PREFIX]);
            if &header[MAGIC] != USTAR || prefix.is_empty() {
                short.to_vec()
            } else {
                [prefix, b"/", short].concat()
            }
        });
        let link = extra.link.unwrap_or_else(|| string(&header[LINK]).to_vec());
        let is_file = matches!(header[KIND], b'0' | b'7' | 0);
        // Only a file has bytes after its header.
        self.left = if is_file {
            extra.size.unwrap_or(size)
        } else {
            0
        };
        self.padding = padding(self.left);
        if self.left > MAX_FILE_BYTES {
            return Err("a file in it is over 4 GiB".into());
        }
        let kind = match header[KIND] {
            _ if is_file && name.ends_with(b"/") => Kind::Dir,
            _ if is_file => Kind::File { size: self.left },
            b'1' => Kind::HardLink {
                target: plain_name(&link)?.ok_or("a link in it leads to the root")?,
            },
            b'2' if link.is_empty() || link.len() > MAX_NAME_BYTES || link.contains(&0) => {
                return Err("a link in it leads to something that is not a path".into())
            }
            b'2' => Kind::Symlink { target: link },
            b'3' | b'4' | b'6' => Kind::Special,
            b'5' => Kind::Dir,
            _ => return Err("it holds an entry of a kind that this command does not know".into()),
        };
        let Some(name) = plain_name(&name)? else {
            return Ok(None);
        };
        let mtime = extra.mtime.map_or_else(|| number(&header[MTIME]), Ok)?;
        Ok(Some(Entry {
            name,
            kind,
            mode: (number(&header[MODE])? & u64::from(crate::cpio::MODE_BITS)) as u32,
            uid: owner(extra.uid.map_or_else(|| number(&header[UID]), Ok)?)?,
            gid: owner(extra.gid.map_or_else(|| number(&header[GID]), Ok)?)?,
            mtime: u32::try_from(mtime).unwrap_or(u32::MAX),
            has_capability: extra.capability,
        }))
    }
}

/// The bytes of the current entry.
impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let most = usize::try_from(self.left).map_or(buffer.len(), |n| n.min(buffer.len()));
        let got = self.source.read(&mut buffer[..most])?;
        if got == 0 && most > 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= got as u64;
        Ok(got)
    }
}

fn padding(size: u64) -> u64 {
    size.wrapping_neg() % BLOCK as u64
}

fn put(header: &mut [u8; BLOCK], at: std::ops::Range<usize>, value: &[u8]) {
    header[at.start..at.start + value.len()].copy_from_slice(value);
}

fn invalid(why: &str) -> std::io::Error {
    std::io::Error::new(ErrorKind::InvalidInput, why)
}

/// Writes plain files, each owned by root with mode 0600 and the time 0, so that the same files give the same archive.
pub struct Writer<W: Write> {
    out: W,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W) -> Writer<W> {
        Writer { out }
    }

    /// A file whose `size` bytes come from `source`, which must hold exactly that many.
    pub fn file(&mut self, name: &str, size: u64, source: &mut dyn Read) -> std::io::Result<()> {
        if name.len() >= NAME.len() || size >= 1 << 33 {
            return Err(invalid("a name or a file is too long for the pack"));
        }
        let mut header = [0u8; BLOCK];
        put(&mut header, NAME, name.as_bytes());
        put(&mut header, MODE, b"0000600");
        put(&mut header, UID, b"0000000");
        put(&mut header, GID, b"0000000");
        put(&mut header, SIZE, format!("{size:011o}").as_bytes());
        put(&mut header, MTIME, b"00000000000");
        header[KIND] = b'0';
        put(&mut header, MAGIC, USTAR);
        let sum = checksum(&header);
        put(&mut header, CHECKSUM, format!("{sum:06o}\0 ").as_bytes());
        self.out.write_all(&header)?;
        let mut left = size;
        let mut buffer = vec![0u8; COPY_BUFFER];
        while left > 0 {
            let want = usize::try_from(left).map_or(COPY_BUFFER, |n| n.min(COPY_BUFFER));
            let got = source.read(&mut buffer[..want])?;
            if got == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.out.write_all(&buffer[..got])?;
            left -= got as u64;
        }
        if source.read(&mut buffer[..1])? != 0 {
            return Err(invalid("a file is longer than it was"));
        }
        self.out.write_all(&[0u8; BLOCK][..padding(size) as usize])
    }

    /// Ends the archive and gives back what it was written to.
    pub fn finish(mut self) -> std::io::Result<W> {
        self.out.write_all(&[0u8; 2 * BLOCK])?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
#[path = "tar_tests.rs"]
mod tests;
