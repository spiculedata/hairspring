//! How much the files of a pack take in the guest, and what `memory_mib` holds them.
use hairspring_dhyve::shape::{Load, TreeLimits};
use hairspring_engine::config::DHYVE_MAX_MEMORY_MIB;

const PAGE: u64 = 4096;
const MIB: u64 = 1024 * 1024;
/// They are in this command's own memory.
const MAX_NAMES: u64 = hairspring_pack::MAX_ALL_NAMES_BYTES;

/// What was counted: whole pages, because that is what the guest gives a file, and names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub(crate) bytes: u64,
    pub(crate) entries: u64,
}

pub(crate) fn pages(size: u64) -> u64 {
    size.div_ceil(PAGE).saturating_mul(PAGE)
}

/// Counts files, and stops at what the largest guest holds, so that no image can fill the disk.
#[derive(Debug, Default)]
pub(crate) struct Room {
    count: Count,
    names: u64,
    /// An entry had no room.
    is_full: bool,
}

impl Room {
    pub(crate) fn count(&self) -> Count {
        self.count
    }

    /// Takes room for one entry with `bytes` of content.
    pub(crate) fn take(&mut self, name: &[u8], bytes: u64) -> Result<(), String> {
        let most = TreeLimits::for_memory(DHYVE_MAX_MEMORY_MIB);
        self.count.bytes = self.count.bytes.saturating_add(pages(bytes));
        self.count.entries += 1;
        self.names += name.len() as u64;
        if self.count.bytes > most.bytes {
            self.is_full = true;
            return Err(format!(
                "the services' files take more than {} MiB, which is the most that the largest `memory_mib` ({DHYVE_MAX_MEMORY_MIB}) holds",
                most.bytes / MIB
            ));
        }
        if self.count.entries > most.entries as u64 || self.names > MAX_NAMES {
            self.is_full = true;
            return Err(format!(
                "the services have too many files: {} names, or {} MiB of names, is the most that the largest `memory_mib` ({DHYVE_MAX_MEMORY_MIB}) holds",
                most.entries,
                MAX_NAMES / MIB
            ));
        }
        Ok(())
    }
}

/// What an entry takes in the archive besides its name and content: the header, and the folder of ours that it is put in.
const ENTRY_BYTES: u64 = 160;

/// The least `memory_mib` that a run would take for the files. In the guest the archive that they are unpacked from is in memory
/// beside them, and it is not compressed. `volumes` are copies that the guest makes, so they are not in the archive. None: too large.
pub(crate) fn memory(files: &Room, volumes: Count) -> Option<u32> {
    let Count { bytes, entries } = files.count;
    TreeLimits::memory_that_fits(Load {
        tree_bytes: bytes + volumes.bytes,
        entries: entries + volumes.entries,
        archive_bytes: bytes + files.names + entries * ENTRY_BYTES,
    })
}

/// A name for the user, and the bytes that it takes.
pub(crate) type Part = (String, u64);
const SHOWN_PARTS: usize = 3;

fn listed<'a>(parts: impl Iterator<Item = &'a Part>) -> String {
    let parts: Vec<String> = parts
        .map(|(name, bytes)| format!("{name} ({} MiB)", bytes.div_ceil(MIB)))
        .collect();
    parts.join(", ")
}

/// The parts that take the most, for a user who has to make them smaller.
pub(crate) fn largest(parts: &[Part]) -> String {
    let mut parts: Vec<_> = parts.iter().filter(|(_, bytes)| *bytes > 0).collect();
    parts.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    listed(parts.into_iter().take(SHOWN_PARTS))
}

/// An error that came while an image was read. When there was no more room, the user also sees what had taken it: the image that is
/// named in the error was not read to its end, so its size is not known.
pub(crate) fn explained(why: String, room: &Room, before: &[Part]) -> String {
    match listed(before.iter().filter(|(_, bytes)| *bytes > 0)) {
        names if room.is_full && !names.is_empty() => format!("{why}. Read before it: {names}"),
        _ => why,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_counts_whole_pages_and_the_largest_guest_is_the_end() {
        let mut room = Room::default();
        room.take(b"a", 1).unwrap();
        room.take(b"b", 4096).unwrap();
        room.take(b"c", 0).unwrap();
        let count = Count {
            bytes: 8192,
            entries: 3,
        };
        assert_eq!(room.count(), count);
        let said = room.take(b"d", 1504 * MIB).unwrap_err();
        assert!(said.contains("1504 MiB"), "{said}");
        assert!(room.take(b"e", u64::MAX).is_err());
    }

    fn part(name: &str, mib: u64) -> Part {
        (name.to_string(), mib * MIB)
    }

    #[test]
    fn the_largest_parts_are_named_with_what_they_take() {
        let parts = [part("a", 1), part("b", 300), part("c", 20), part("d", 290)];
        assert_eq!(largest(&parts), "b (300 MiB), d (290 MiB), c (20 MiB)");
        assert_eq!(largest(&[part("a", 1), part("none", 0)]), "a (1 MiB)");
        assert_eq!(largest(&[]), "");
    }

    #[test]
    fn only_an_error_for_want_of_room_says_what_was_read_before() {
        let before = [part("mounted folders", 0), part("a", 5), part("b", 1400)];
        let mut room = Room::default();
        room.take(b"x", 1405 * MIB).unwrap();
        let said = explained("interrupted".into(), &room, &before);
        assert_eq!(said, "interrupted");
        let full = room.take(b"y", 200 * MIB).unwrap_err();
        let said = explained(full.clone(), &room, &before);
        assert_eq!(
            said,
            format!("{full}. Read before it: a (5 MiB), b (1400 MiB)")
        );
        assert_eq!(explained(full.clone(), &room, &before[..1]), full);
    }

    #[test]
    fn a_great_many_names_are_too_many() {
        let mut room = Room::default();
        assert!((0..180_000).all(|_| room.take(b"f", 0).is_ok()));
        assert!(room.take(b"f", 0).is_err());
        let mut room = Room::default();
        let long = [b'n'; 4000];
        assert!((0..20_000).any(|_| room.take(&long, 0).is_err()));
    }

    #[test]
    fn the_memory_is_the_least_that_a_run_would_take() {
        let room = |mib: u64| Room {
            count: Count {
                bytes: mib * MIB,
                entries: 10,
            },
            names: 100,
            is_full: false,
        };
        let none = Count::default();
        assert_eq!(memory(&room(60), none), Some(256));
        assert_eq!(memory(&room(96), none), Some(320), "the archive counts");
        let copied = Count {
            bytes: 96 * MIB,
            entries: 0,
        };
        assert_eq!(memory(&room(60), copied), Some(384), "a copy counts once");
        assert_eq!(memory(&room(1505), none), None);
    }
}
