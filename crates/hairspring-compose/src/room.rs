//! How much the files of a pack take in the guest, and what `memory_mib` holds them.
use hairspring_dhyve::shape::{Load, TreeLimits};
use hairspring_engine::config::DHYVE_MAX_MEMORY_MIB;

const PAGE: u64 = 4096;
const MIB: u64 = 1024 * 1024;
/// The most that the names of all files may take in this command's own memory.
const MAX_NAMES: u64 = 64 * MIB;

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

/// The least `memory_mib` for the files: when they compress to nothing, and when they do not compress at all. None: too large.
pub(crate) fn memory(count: Count) -> (Option<u32>, Option<u32>) {
    let with = |archive_bytes| {
        TreeLimits::memory_that_fits(Load {
            tree_bytes: count.bytes,
            entries: count.entries,
            archive_bytes,
        })
    };
    (with(0), with(count.bytes))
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
        let count = |mib| Count {
            bytes: mib * MIB,
            entries: 10,
        };
        assert_eq!(memory(count(96)), (Some(256), Some(320)));
        assert_eq!(memory(count(1505)), (None, None));
    }
}
