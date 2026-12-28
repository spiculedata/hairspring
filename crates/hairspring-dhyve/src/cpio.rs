//! A `newc` cpio archive, written one entry at a time, and a small reader for tests and the stand-in VM program.
//!
//! The writer is deterministic: inode numbers count up from 1, every owner is 0, every time is 0 and every device number
//! is 0. Nothing is held in memory but one entry's header, so an archive is streamed to its file.
use std::io::{Read, Write};

const MAGIC: &[u8; 6] = b"070701";
const HEADER_LEN: usize = 110;
const FIELD_LEN: usize = 8;
const FIELDS: usize = 13;
const ALIGN: u64 = 4;
const TRAILER: &[u8] = b"TRAILER!!!";
const COPY_BUFFER: usize = 64 * 1024;

const S_IFMT: u32 = 0o170_000;
pub const S_IFDIR: u32 = 0o040_000;
pub const S_IFREG: u32 = 0o100_000;
pub const S_IFLNK: u32 = 0o120_000;
/// The permission and the setuid, setgid and sticky bits.
pub const MODE_BITS: u32 = 0o7777;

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

    fn header(&mut self, name: &[u8], mode: u32, size: u64) -> std::io::Result<()> {
        let too_big =
            || std::io::Error::new(std::io::ErrorKind::InvalidInput, "an entry is too large");
        let size = u32::try_from(size).map_err(|_| too_big())?;
        let name_len = u32::try_from(name.len() + 1).map_err(|_| too_big())?;
        let nlink = if mode & S_IFMT == S_IFDIR { 2 } else { 1 };
        let inode = self.next_inode;
        self.next_inode = self.next_inode.wrapping_add(1);
        // ino, mode, uid, gid, nlink, mtime, filesize, devmajor, devminor, rdevmajor, rdevminor, namesize, check
        let fields: [u32; FIELDS] = [inode, mode, 0, 0, nlink, 0, size, 0, 0, 0, 0, name_len, 0];
        let mut head = Vec::with_capacity(HEADER_LEN);
        head.extend_from_slice(MAGIC);
        for value in fields {
            head.extend_from_slice(format!("{value:08X}").as_bytes());
        }
        debug_assert_eq!(head.len(), HEADER_LEN);
        self.put(&head)?;
        self.put(name)?;
        self.put(&[0])?;
        self.pad()
    }

    /// An entry with no data (a directory), or one whose data is `data`.
    pub fn entry(&mut self, name: &[u8], mode: u32, data: &[u8]) -> std::io::Result<()> {
        self.header(name, mode, data.len() as u64)?;
        self.put(data)?;
        self.pad()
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
        self.header(name, mode, size)?;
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
        self.pad()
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
        out.push(Entry { name, mode, data });
    }
}

/// The offset of the first four-byte aligned place in `bytes` that holds a header.
pub fn first_archive(bytes: &[u8]) -> Option<usize> {
    (0..bytes.len().saturating_sub(MAGIC.len()))
        .step_by(ALIGN as usize)
        .find(|at| bytes[*at..].starts_with(MAGIC))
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

    #[test]
    fn the_first_archive_is_found_after_a_base_that_is_not_one() {
        let mut bytes = b"initrd\0\0".to_vec();
        let at = bytes.len();
        bytes.extend(archive(|w| w.entry(b"a", S_IFREG, b"").unwrap()));
        assert_eq!(first_archive(&bytes), Some(at));
        assert_eq!(first_archive(b"nothing here"), None);
    }
}
