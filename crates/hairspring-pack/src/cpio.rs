//! A `newc` cpio archive, written one entry at a time, and a small reader for tests and the stand-in VM program.
//!
//! The writer is deterministic: inode numbers count up from 1 and every device number is 0. With [`Writer::entry`] every owner
//! and every time is 0 too; [`Writer::entry_as`] takes them from its caller. Nothing is held in memory but one entry's header,
//! so an archive is streamed to its file.
use std::io::{Read, Seek, SeekFrom, Write};

#[path = "cpio_read.rs"]
pub mod read;

const MAGIC: &[u8; 6] = b"070701";
const HEADER_LEN: usize = 110;
const FIELD_LEN: usize = 8;
const FIELDS: usize = 13;
const ALIGN: u64 = 4;
const TRAILER: &[u8] = b"TRAILER!!!";
const COPY_BUFFER: usize = 64 * 1024;

pub const S_IFMT: u32 = 0o170_000;
pub const S_IFDIR: u32 = 0o040_000;
pub const S_IFREG: u32 = 0o100_000;
pub const S_IFLNK: u32 = 0o120_000;
/// The permission and the setuid, setgid and sticky bits.
pub const MODE_BITS: u32 = 0o7777;

const LINKS_FIELD: usize = 4;

/// What an entry says about its file apart from the name, the size and the kind of links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Meta {
    /// The kind of the file and its permission bits.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    /// Seconds since 1970.
    pub mtime: u32,
}

impl Meta {
    /// A file of root's with the time 0.
    pub fn of_root(mode: u32) -> Meta {
        Meta {
            mode,
            ..Meta::default()
        }
    }
}

/// Where an entry is in its archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub inode: u32,
    pub header_at: u64,
    pub data_at: u64,
}

/// Sets how many names a file has, in the header at `header_at` of a finished archive: it is not known when the first name is
/// written. The kernel joins names only when their count is 2 or more.
pub fn set_links<F: Write + Seek>(
    archive: &mut F,
    header_at: u64,
    links: u32,
) -> std::io::Result<()> {
    let field = (MAGIC.len() + LINKS_FIELD * FIELD_LEN) as u64;
    archive.seek(SeekFrom::Start(header_at + field))?;
    archive.write_all(format!("{links:08X}").as_bytes())
}

fn pad_for(position: u64) -> usize {
    ((ALIGN - position % ALIGN) % ALIGN) as usize
}

/// Writes entries to `out`. The archive starts at the position the writer was made at, which must be four-byte aligned in
/// the file it goes to (the caller pads what comes before).
pub struct Writer<W: Write> {
    out: W,
    written: u64,
    next_inode: u32,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W) -> Writer<W> {
        Writer {
            out,
            written: 0,
            next_inode: 1,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.out.write_all(bytes)?;
        self.written += bytes.len() as u64;
        Ok(())
    }

    fn pad(&mut self) -> std::io::Result<()> {
        let zeros = [0u8; ALIGN as usize];
        self.put(&zeros[..pad_for(self.written)])
    }

    fn header(
        &mut self,
        name: &[u8],
        meta: &Meta,
        size: u64,
        same_as: Option<u32>,
        links: Option<u32>,
    ) -> std::io::Result<Placed> {
        let too_big =
            || std::io::Error::new(std::io::ErrorKind::InvalidInput, "an entry is too large");
        let size = u32::try_from(size).map_err(|_| too_big())?;
        let name_len = u32::try_from(name.len() + 1).map_err(|_| too_big())?;
        let is_dir = meta.mode & S_IFMT == S_IFDIR;
        let nlink = links.unwrap_or(if is_dir || same_as.is_some() { 2 } else { 1 });
        let inode = same_as.unwrap_or(self.next_inode);
        if same_as.is_none() {
            self.next_inode = self.next_inode.wrapping_add(1);
        }
        let Meta {
            mode,
            uid,
            gid,
            mtime,
        } = *meta;
        // ino, mode, uid, gid, nlink, mtime, filesize, devmajor, devminor, rdevmajor, rdevminor, namesize, check
        let fields: [u32; FIELDS] = [
            inode, mode, uid, gid, nlink, mtime, size, 0, 0, 0, 0, name_len, 0,
        ];
        let header_at = self.written;
        let mut head = Vec::with_capacity(HEADER_LEN);
        head.extend_from_slice(MAGIC);
        for value in fields {
            head.extend_from_slice(format!("{value:08X}").as_bytes());
        }
        debug_assert_eq!(head.len(), HEADER_LEN);
        self.put(&head)?;
        self.put(name)?;
        self.put(&[0])?;
        self.pad()?;
        Ok(Placed {
            inode,
            header_at,
            data_at: self.written,
        })
    }

    /// An entry with no data (a directory), or one whose data is `data`. Its owner is root and its time 0.
    pub fn entry(&mut self, name: &[u8], mode: u32, data: &[u8]) -> std::io::Result<()> {
        self.entry_as(name, &Meta::of_root(mode), data).map(|_| ())
    }

    /// As [`Writer::entry`], with an owner and a time.
    pub fn entry_as(&mut self, name: &[u8], meta: &Meta, data: &[u8]) -> std::io::Result<Placed> {
        let placed = self.header(name, meta, data.len() as u64, None, None)?;
        self.put(data)?;
        self.pad()?;
        Ok(placed)
    }

    /// Another name of the file that `first` is. [`set_links`] has to give both the number of names afterwards.
    pub fn another_name(
        &mut self,
        name: &[u8],
        meta: &Meta,
        first: &Placed,
    ) -> std::io::Result<Placed> {
        self.header(name, meta, 0, Some(first.inode), None)
    }

    /// As [`Writer::another_name`], for a file whose number of names is known already.
    pub fn another_of(
        &mut self,
        name: &[u8],
        meta: &Meta,
        inode: u32,
        links: u32,
    ) -> std::io::Result<Placed> {
        self.header(name, meta, 0, Some(inode), Some(links))
    }

    /// An entry whose `size` bytes are read from `source`. A source that holds fewer or more bytes than `size` is an error,
    /// so a file that changed while it was read never gives an archive that does not match its own header.
    pub fn entry_from(
        &mut self,
        name: &[u8],
        mode: u32,
        size: u64,
        source: &mut dyn Read,
    ) -> std::io::Result<()> {
        self.entry_from_as(name, &Meta::of_root(mode), size, source)
            .map(|_| ())
    }

    /// As [`Writer::entry_from`], with an owner and a time.
    pub fn entry_from_as(
        &mut self,
        name: &[u8],
        meta: &Meta,
        size: u64,
        source: &mut dyn Read,
    ) -> std::io::Result<Placed> {
        self.entry_with_links(name, meta, size, 1, source)
    }

    /// As [`Writer::entry_from_as`], for a file that has `links` names. The others follow with [`Writer::another_of`].
    pub fn entry_with_links(
        &mut self,
        name: &[u8],
        meta: &Meta,
        size: u64,
        links: u32,
        source: &mut dyn Read,
    ) -> std::io::Result<Placed> {
        let placed = self.header(name, meta, size, None, Some(links))?;
        let mut left = size;
        let mut buffer = vec![0u8; COPY_BUFFER];
        while left > 0 {
            let want = usize::try_from(left).map_or(COPY_BUFFER, |n| n.min(COPY_BUFFER));
            let got = source.read(&mut buffer[..want])?;
            if got == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "a file is shorter than it was",
                ));
            }
            self.put(&buffer[..got])?;
            left -= got as u64;
        }
        let mut extra = [0u8; 1];
        if source.read(&mut extra)? != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "a file is longer than it was",
            ));
        }
        self.pad()?;
        Ok(placed)
    }

    /// Ends the archive and returns the writer's output.
    pub fn finish(mut self) -> std::io::Result<W> {
        self.entry(TRAILER, 0, &[])?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// An entry as the reader sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub mode: u32,
    pub data: Vec<u8>,
    pub inode: u32,
    pub links: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u32,
}

fn field(header: &[u8], index: usize) -> Result<u32, String> {
    let at = MAGIC.len() + index * FIELD_LEN;
    let text = std::str::from_utf8(&header[at..at + FIELD_LEN]).map_err(|_| "bad header")?;
    u32::from_str_radix(text, 16).map_err(|_| "bad header number".to_string())
}

fn aligned(n: usize) -> usize {
    n + pad_for(n as u64)
}

/// The entries of the archive that starts at `bytes[0]`, up to its trailer (which is not returned).
pub fn read_entries(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut at = 0;
    let mut out = Vec::new();
    loop {
        let head = bytes
            .get(at..at + HEADER_LEN)
            .filter(|h| h.starts_with(MAGIC))
            .ok_or("no header where one was expected")?;
        let mode = field(head, 1)?;
        let size = field(head, 6)? as usize;
        let name_len = field(head, 11)? as usize;
        let name_at = at + HEADER_LEN;
        let name = bytes
            .get(name_at..name_at + name_len.saturating_sub(1))
            .ok_or("a name runs past the end")?
            .to_vec();
        let data_at = at + aligned(HEADER_LEN + name_len);
        let data = bytes
            .get(data_at..data_at + size)
            .ok_or("data runs past the end")?
            .to_vec();
        at = data_at + aligned(size);
        if name == TRAILER {
            return Ok(out);
        }
        out.push(Entry {
            name,
            mode,
            data,
            inode: field(head, 0)?,
            links: field(head, LINKS_FIELD)?,
            uid: field(head, 2)?,
            gid: field(head, 3)?,
            mtime: field(head, 5)?,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(build: impl FnOnce(&mut Writer<Vec<u8>>)) -> Vec<u8> {
        let mut writer = Writer::new(Vec::new());
        build(&mut writer);
        writer.finish().unwrap()
    }

    #[test]
    fn an_archive_reads_back_as_it_was_written() {
        let bytes = archive(|w| {
            w.entry(b"d", S_IFDIR | 0o755, &[]).unwrap();
            w.entry(b"d/f", S_IFREG | 0o4755, b"hello").unwrap();
            w.entry(b"d/l", S_IFLNK | 0o777, b"/abs/../x").unwrap();
        });
        let entries = read_entries(&bytes).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].mode, S_IFDIR | 0o755);
        assert_eq!(entries[1].data, b"hello");
        assert_eq!(entries[1].mode & MODE_BITS, 0o4755);
        assert_eq!(entries[2].data, b"/abs/../x");
        assert_eq!(bytes.len() % 4, 0);
    }

    #[test]
    fn the_header_is_the_newc_layout_with_fixed_owners_times_and_devices() {
        let bytes = archive(|w| w.entry(b"a", S_IFREG | 0o644, b"xy").unwrap());
        assert_eq!(&bytes[..6], b"070701");
        let text = std::str::from_utf8(&bytes[6..110]).unwrap();
        let fields: Vec<&str> = (0..13).map(|i| &text[i * 8..i * 8 + 8]).collect();
        assert_eq!(fields[0], "00000001", "inode");
        assert_eq!(fields[1], "000081A4", "mode");
        assert_eq!(&fields[2..4], ["00000000", "00000000"], "owner");
        assert_eq!(fields[4], "00000001", "links");
        assert_eq!(fields[5], "00000000", "time");
        assert_eq!(fields[6], "00000002", "size");
        assert_eq!(fields[11], "00000002", "name size with its NUL");
        assert_eq!(fields[12], "00000000", "check");
    }

    #[test]
    fn an_owner_and_a_time_are_kept() {
        let meta = Meta {
            mode: S_IFREG | 0o640,
            uid: 999,
            gid: 70,
            mtime: 1_700_000_000,
        };
        let bytes = archive(|w| {
            w.entry_as(b"a", &meta, b"x").unwrap();
            w.entry_from_as(b"b", &meta, 1, &mut &b"y"[..]).unwrap();
        });
        for entry in read_entries(&bytes).unwrap() {
            let read = Meta {
                mode: entry.mode,
                uid: entry.uid,
                gid: entry.gid,
                mtime: entry.mtime,
            };
            assert_eq!(read, meta);
        }
    }

    #[test]
    fn several_names_of_one_file_share_an_inode_and_the_bytes_are_there_once() {
        let meta = Meta::of_root(S_IFREG | 0o755);
        let mut headers = Vec::new();
        let bytes = archive(|w| {
            let first = w.entry_as(b"a", &meta, b"bytes").unwrap();
            headers.push(first.header_at);
            for name in [b"b", b"c"] {
                headers.push(w.another_name(name, &meta, &first).unwrap().header_at);
            }
            w.entry(b"d", S_IFREG, b"").unwrap();
        });
        let mut file = std::io::Cursor::new(bytes);
        for header in headers {
            set_links(&mut file, header, 3).unwrap();
        }
        let read = read_entries(file.get_ref()).unwrap();
        let seen: Vec<_> = read
            .iter()
            .map(|e| (e.inode, e.links, e.data.len()))
            .collect();
        assert_eq!(seen, [(1, 3, 5), (1, 3, 0), (1, 3, 0), (2, 1, 0)]);
    }

    #[test]
    fn a_place_says_where_the_data_is() {
        let mut placed = None;
        let bytes = archive(|w| {
            w.entry(b"first", S_IFREG, b"123").unwrap();
            let meta = Meta::of_root(S_IFREG);
            placed = Some(w.entry_as(b"a", &meta, b"here").unwrap());
        });
        let at = placed.unwrap().data_at as usize;
        assert_eq!(&bytes[at..at + 4], b"here");
    }

    #[test]
    fn a_directory_has_two_links_and_a_file_one() {
        let bytes = archive(|w| {
            w.entry(b"d", S_IFDIR | 0o755, &[]).unwrap();
            w.entry(b"f", S_IFREG | 0o644, &[]).unwrap();
        });
        let link = |at: usize| &bytes[at + 6 + 4 * 8..at + 6 + 5 * 8];
        assert_eq!(link(0), b"00000002");
        let second = aligned(HEADER_LEN + 2);
        assert_eq!(&bytes[second..second + 6], b"070701");
        assert_eq!(link(second), b"00000001");
    }

    #[test]
    fn names_and_data_are_padded_to_four_bytes() {
        for len in 0..9usize {
            let name = vec![b'n'; len + 1];
            let data = vec![b'd'; len];
            let bytes = archive(|w| w.entry(&name, S_IFREG | 0o644, &data).unwrap());
            assert_eq!(bytes.len() % 4, 0, "{len}");
            let entries = read_entries(&bytes).unwrap();
            assert_eq!(
                (entries[0].name.clone(), entries[0].data.clone()),
                (name, data)
            );
        }
    }

    #[test]
    fn the_same_entries_give_the_same_bytes() {
        let make = || archive(|w| w.entry(b"x", S_IFREG | 0o644, b"1").unwrap());
        assert_eq!(make(), make());
    }

    #[test]
    fn a_source_that_is_shorter_or_longer_than_its_size_is_refused() {
        let mut w = Writer::new(Vec::new());
        let short = w.entry_from(b"a", S_IFREG, 5, &mut &b"abc"[..]);
        assert_eq!(short.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
        let mut w = Writer::new(Vec::new());
        let long = w.entry_from(b"a", S_IFREG, 2, &mut &b"abc"[..]);
        assert_eq!(long.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        let mut w = Writer::new(Vec::new());
        w.entry_from(b"a", S_IFREG, 3, &mut &b"abc"[..]).unwrap();
    }

    #[test]
    fn a_file_called_trailer_does_not_end_the_archive_early_under_a_prefix() {
        let bytes = archive(|w| {
            w.entry(b"hs/root/TRAILER!!!", S_IFREG | 0o644, b"x")
                .unwrap();
            w.entry(b"hs/root/after", S_IFREG | 0o644, b"y").unwrap();
        });
        assert_eq!(read_entries(&bytes).unwrap().len(), 2);
    }
}
