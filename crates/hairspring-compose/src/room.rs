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
            return Err(format!(
                "the services' files take more than {} MiB, which is the most that the largest `memory_mib` ({DHYVE_MAX_MEMORY_MIB}) holds",
                most.bytes / MIB
            ));
        }
        if self.count.entries > most.entries as u64 || self.names > MAX_NAMES {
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
