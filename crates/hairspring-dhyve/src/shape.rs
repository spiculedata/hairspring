//! The shape of the VM a target asks for: its memory and its branch limit, and what follows from the memory (how big a tree
//! the guest can unpack and still have room to write, and how long the waits that depend on the memory's size are).
//!
//! Everything that was fixed at 256 MiB hangs off one value here, so that a different memory is one change in one place.
use hairspring_engine::config::{
    DHYVE_DEFAULT_BRANCH_LIMIT, DHYVE_DEFAULT_MEMORY_MIB, DHYVE_MAX_BRANCH_LIMIT,
    DHYVE_MAX_MEMORY_MIB, DHYVE_MEMORY_STEP_MIB, DHYVE_MIN_BRANCH_LIMIT, DHYVE_MIN_MEMORY_MIB,
};

const MIB: u64 = 1024 * 1024;
/// What the guest keeps for itself after the unpack, in MiB, before the tree's share is counted: the tree may take half of the
/// memory above this, so that the program has room to run and write.
const SHARE_RESERVE_MIB: u64 = 64;
/// Half of the memory after `SHARE_RESERVE_MIB` is the most the unpacked tree may take, however well it compresses (see the
/// docs for how much room that leaves).
const TREE_SHARE_DIVISOR: u64 = 2;
/// The fixed part of what the guest needs while it unpacks, besides the tree and the archive it comes from: the kernel's own
/// memory, the base image, the launcher and the kernel's working room. See [`unpack_reserve_bytes`].
const UNPACK_RESERVE_BASE_MIB: u64 = 88;
/// The part of that reserve that grows with the memory: one MiB for every 20 (the kernel's records of the memory's pages and its
/// free-page watermarks grow with it).
const UNPACK_RESERVE_DIVISOR: u64 = 20;
/// What each entry costs the kernel while it unpacks, besides its data: an inode, a name (up to 255 bytes) and the records the
/// file system keeps for them. It is a bound that held in the measurements, not a measured cost: see the docs.
const UNPACK_BYTES_PER_ENTRY: u64 = 3 * 1024;

/// What the guest needs for itself while it unpacks, with the tree and the archive both in memory: `88 MiB + memory_mib / 20`
/// and 3 KiB for each entry.
///
/// Fitted to what the real guest kernel did under QEMU with a tree of random bytes, which does not compress, so that the
/// archive is as big as the tree (the worst case). The largest such tree, of one file, that unpacked, and the smallest that
/// did not, at each memory (MiB, the archive being the same size):
///
/// | memory | unpacked | did not |
/// |---|---|---|
/// | 256 | 86 | 86.5 |
/// | 512 | 208 | 212 |
/// | 1024 | 457 | 460 |
/// | 2048 | 940 | 945 |
///
/// With one entry the rule accepts a tree and archive that together are 8 to 15 MiB less than the largest pair that was seen
/// to unpack, at those four memories. Trees with many entries cost the kernel more for each entry, which is what the third
/// term is for: a folder of 255-character names, at the most entries the memory takes, panicked the guest when the reserve
/// had no such term (2 KiB an entry was not enough at 1024 and 2048 MiB; 2.5 and 3 KiB were). Between the measured memories
/// the reserve is an estimate. Another guest kernel may differ: see the docs.
pub fn unpack_reserve_bytes(memory_mib: u32, entries: u64) -> u64 {
    let fixed_mib =
        UNPACK_RESERVE_BASE_MIB + u64::from(memory_mib).div_ceil(UNPACK_RESERVE_DIVISOR);
    fixed_mib * MIB + entries.saturating_mul(UNPACK_BYTES_PER_ENTRY)
}

/// What the kernel keeps back of the memory, so that the guest sees `memory_mib` less this as `MemTotal`: 44 MiB and one MiB in
/// 55. Measured under QEMU with the real guest kernel: 51, 55, 64 and 81 MiB at 256, 512, 1024 and 2048 (this gives 49, 54, 63 and 82).
const KERNEL_KEEPS_BASE_MIB: u64 = 44;
const KERNEL_KEEPS_DIVISOR: u64 = 55;
/// After the unpack the guest makes its root this share of what it sees (`HS_ROOT_SIZE`, `size=60%`, in the guest kit).
const ROOT_PERCENT: u64 = 60;
/// What the guest's own files take of that root besides the tree, as measured: about 3 MiB.
const GUEST_OWN_FILES_MIB: u64 = 3;
/// Less than this to write, and the refusal and the start of a run say so, and name the next memory that leaves more.
pub const COMFORTABLE_ROOM_MIB: u64 = 64;

/// About how much a program can write in the guest's root once `tree_bytes` of files are unpacked into it: 60% of what the
/// guest sees, less the tree and the guest's own files. An estimate fitted to four measurements under QEMU (the room at the
/// limit was 25, 48, 94 and 185 MiB at 256, 512, 1024 and 2048, and this gives 25, 48, 94 and 185 MiB too); it also has to
/// leave room for the program's own memory, which comes out of the same memory and is not counted here.
pub fn write_room_bytes(memory_mib: u32, tree_bytes: u64) -> u64 {
    let mib = u64::from(memory_mib);
    let seen = mib.saturating_sub(KERNEL_KEEPS_BASE_MIB + mib.div_ceil(KERNEL_KEEPS_DIVISOR)) * MIB;
    (seen * ROOT_PERCENT / 100).saturating_sub(tree_bytes.saturating_add(GUEST_OWN_FILES_MIB * MIB))
}

/// About what the guest's boot and the unpack of the files cost in branches: 0.44 billion and 2.6 million for each MiB of files.
/// Fitted to one machine (0.68, 1.03, 1.68 and 3.02 billion with 96, 224, 480 and 992 MiB of files); more than 992 MiB is an estimate.
const START_BRANCHES_BASE: u64 = 440_000_000;
const START_BRANCHES_PER_MIB: u64 = 2_600_000;

fn start_branches(tree_bytes: u64) -> u64 {
    START_BRANCHES_BASE.saturating_add(tree_bytes.div_ceil(MIB) * START_BRANCHES_PER_MIB)
}

/// The entries a 256 MiB guest takes; the limit grows with the memory by the same ratio.
const ENTRIES_AT_DEFAULT: usize = 15_000;

/// What a program's files ask of the guest, as the host knows it before any VM starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Load {
    /// The files in whole pages, with what the host adds (what the guest recounts).
    pub tree_bytes: u64,
    pub entries: u64,
    /// The archive in the image, compressed for a single program. Zero when it is not known yet.
    pub archive_bytes: u64,
}

/// The most a tree may hold for one memory: bytes (counted in whole pages) and entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeLimits {
    pub bytes: u64,
    pub entries: usize,
}

impl TreeLimits {
    /// `(memory_mib - 64) / 2` MiB and `15,000 x memory_mib / 256` entries. At 256 MiB that is 96 MiB and 15,000.
    pub fn for_memory(memory_mib: u32) -> TreeLimits {
        let mib = u64::from(memory_mib);
        TreeLimits {
            bytes: mib.saturating_sub(SHARE_RESERVE_MIB) / TREE_SHARE_DIVISOR * MIB,
            entries: ENTRIES_AT_DEFAULT * memory_mib as usize / DEFAULT_MEMORY_MIB as usize,
        }
    }

    /// Whether `load` fits `memory_mib`: the tree within its share, the entries within theirs, and the tree and the archive
    /// it comes from, which are both in memory while the kernel unpacks, with the unpack reserve, within the memory.
    pub fn fits(memory_mib: u32, load: Load) -> bool {
        let limits = TreeLimits::for_memory(memory_mib);
        let peak = load
            .tree_bytes
            .saturating_add(load.archive_bytes)
            .saturating_add(unpack_reserve_bytes(memory_mib, load.entries));
        load.tree_bytes <= limits.bytes
            && load.entries <= limits.entries as u64
            && peak <= u64::from(memory_mib) * MIB
    }

    /// The smallest memory the config allows that `load` fits, or `None` when even the largest is too small.
    pub fn memory_that_fits(load: Load) -> Option<u32> {
        let steps =
            (DHYVE_MIN_MEMORY_MIB..=DHYVE_MAX_MEMORY_MIB).step_by(DHYVE_MEMORY_STEP_MIB as usize);
        steps.into_iter().find(|mib| TreeLimits::fits(*mib, load))
    }

    /// What a run is told at its start about the room left to write, in words: how much is left at `memory_mib` for `load`, what
    /// a full disk does to the program, and, when less than [`COMFORTABLE_ROOM_MIB`] is left, the next memory that leaves more.
    pub fn room_note(memory_mib: u32, load: Load) -> String {
        let room = write_room_bytes(memory_mib, load.tree_bytes);
        let mut note = format!(
            "dhyve room: about {} MiB are left to write in the guest once the files are unpacked (an estimate; the program's own memory comes out of the same memory); a program that writes more fails with \"no space left on device\", which can count as a finding",
            room / MIB
        );
        if room < COMFORTABLE_ROOM_MIB * MIB {
            let more = (memory_mib + DHYVE_MEMORY_STEP_MIB..=DHYVE_MAX_MEMORY_MIB)
                .step_by(DHYVE_MEMORY_STEP_MIB as usize)
                .find(|m| {
                    TreeLimits::fits(*m, load)
                        && write_room_bytes(*m, load.tree_bytes) >= COMFORTABLE_ROOM_MIB * MIB
                });
            match more {
                Some(m) => note.push_str(&format!(
                    "; `memory_mib` = {m} would leave about {} MiB",
                    write_room_bytes(m, load.tree_bytes) / MIB
                )),
                None => note.push_str("; no larger `memory_mib` would leave 64 MiB"),
            }
        }
        note
    }

    /// The refusal for `load` at `memory_mib`, in words, naming the smallest memory that would do (or saying that none does);
    /// `None` when it fits. For a load whose archive has been made. The tree's own limits are checked first, when the tree is
    /// walked, with the same rule and without the archive.
    pub fn refusal(memory_mib: u32, load: Load) -> Option<String> {
        if TreeLimits::fits(memory_mib, load) {
            return None;
        }
        let advice = match TreeLimits::memory_that_fits(load) {
            Some(mib) => format!(
                "`memory_mib` = {mib} would do, and leave about {} MiB to write",
                write_room_bytes(mib, load.tree_bytes) / MIB
            ),
            None => format!("no `memory_mib` up to {DHYVE_MAX_MEMORY_MIB} would do"),
        };
        Some(format!(
            "the program's files take {} MiB in the guest and {} MiB packed, and the guest holds both while it unpacks them, and needs {} MiB for itself and its {} entries at that memory; that does not fit `memory_mib` = {memory_mib}; {advice}",
            load.tree_bytes.div_ceil(MIB),
            load.archive_bytes.div_ceil(MIB),
            unpack_reserve_bytes(memory_mib, load.entries).div_ceil(MIB),
            load.entries,
        ))
    }
}

/// Where a VM's branch count starts from when the limit is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitFrom {
    /// The limit is a count from power-on, for the prepare and for every trial. What every target has.
    PowerOn,
    /// The limit is the budget of a trial: the prepare has none, and a trial's limit is the count the checkpoint was taken
    /// at plus the budget, so that a long start of the program does not use up the budget.
    Checkpoint,
}

/// The memory and the branch limit of one target's VM. The default is the shape every target had before they could be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmShape {
    memory_mib: u32,
    branch_limit: u64,
    limit_from: LimitFrom,
}

impl Default for VmShape {
    fn default() -> VmShape {
        VmShape {
            memory_mib: DEFAULT_MEMORY_MIB,
            branch_limit: DHYVE_DEFAULT_BRANCH_LIMIT,
            limit_from: LimitFrom::PowerOn,
        }
    }
}

const DEFAULT_MEMORY_MIB: u32 = DHYVE_DEFAULT_MEMORY_MIB;

impl VmShape {
    /// A shape the config would have accepted. The same bounds as the config's, checked again here so that a caller that
    /// did not go through the config cannot start a VM the guest image was not built for.
    pub fn new(memory_mib: u32, branch_limit: u64) -> Result<VmShape, String> {
        let memory_ok = (DHYVE_MIN_MEMORY_MIB..=DHYVE_MAX_MEMORY_MIB).contains(&memory_mib)
            && memory_mib.is_multiple_of(DHYVE_MEMORY_STEP_MIB);
        if !memory_ok {
            return Err(format!(
                "memory_mib must be a multiple of {DHYVE_MEMORY_STEP_MIB} from {DHYVE_MIN_MEMORY_MIB} to {DHYVE_MAX_MEMORY_MIB}"
            ));
        }
        if !(DHYVE_MIN_BRANCH_LIMIT..=DHYVE_MAX_BRANCH_LIMIT).contains(&branch_limit) {
            return Err(format!(
                "branch_limit must be from {DHYVE_MIN_BRANCH_LIMIT} to {DHYVE_MAX_BRANCH_LIMIT}"
            ));
        }
        Ok(VmShape {
            memory_mib,
            branch_limit,
            limit_from: LimitFrom::PowerOn,
        })
    }

    /// The shape a target asks for; a key it leaves out is the default.
    pub fn of_target(
        memory_mib: Option<u32>,
        branch_limit: Option<u64>,
    ) -> Result<VmShape, String> {
        VmShape::new(
            memory_mib.unwrap_or(DEFAULT_MEMORY_MIB),
            branch_limit.unwrap_or(DHYVE_DEFAULT_BRANCH_LIMIT),
        )
    }

    pub fn memory_mib(&self) -> u32 {
        self.memory_mib
    }

    /// The branch limit the target asked for: from power-on the limit itself, from the checkpoint the budget of a trial.
    /// The VM is never given this number directly in the second case; see [`VmShape::trial_limit`].
    pub fn branch_limit(&self) -> u64 {
        self.branch_limit
    }

    pub fn limit_from(&self) -> LimitFrom {
        self.limit_from
    }

    /// The same shape with its limit counted from the checkpoint (see [`LimitFrom::Checkpoint`]).
    pub fn limited_from_checkpoint(self) -> VmShape {
        VmShape {
            limit_from: LimitFrom::Checkpoint,
            ..self
        }
    }

    /// The limit the prepare's VM is given: `None` for no limit (it is then bounded by its time limit and the log's size).
    /// This and [`VmShape::trial_limit`] are the only places that know how the limit is counted.
    pub fn prepare_limit(&self) -> Option<u64> {
        match self.limit_from {
            LimitFrom::PowerOn => Some(self.branch_limit),
            LimitFrom::Checkpoint => None,
        }
    }

    /// The limit a trial's VM is given, an absolute count of branches since power-on, for a checkpoint taken at
    /// `checkpoint_count`. An error, never a wrap, when the sum does not fit in 64 bits.
    pub fn trial_limit(&self, checkpoint_count: u64) -> Result<u64, String> {
        match self.limit_from {
            LimitFrom::PowerOn => Ok(self.branch_limit),
            LimitFrom::Checkpoint => checkpoint_count
                .checked_add(self.branch_limit)
                .ok_or_else(|| {
                    format!(
                        "the checkpoint was taken at {checkpoint_count} branches, and a budget of {} on top of that does not fit in 64 bits",
                        self.branch_limit
                    )
                }),
        }
    }

    /// What a run of the files in `load` says at its start: the room left to write, and the branches when they may run short.
    pub fn start_notes(&self, load: Load) -> Vec<String> {
        let room = TreeLimits::room_note(self.memory_mib, load);
        std::iter::once(room)
            .chain(self.unpack_note(load.tree_bytes))
            .collect()
    }

    /// What a run is told at its start when unpacking `tree_bytes` of files is likely to use up nearly all of a branch limit that
    /// counts from power-on (less than an eighth left, by the estimate above). A limit counted from the checkpoint is not touched.
    fn unpack_note(&self, tree_bytes: u64) -> Option<String> {
        let used = start_branches(tree_bytes);
        let left = self.branch_limit.saturating_sub(used);
        if self.limit_from == LimitFrom::Checkpoint || left >= self.branch_limit / 8 {
            return None;
        }
        Some(format!(
            "dhyve branches: starting the guest and unpacking {} MiB of files may use about {}.{:02} billion of the {} branches of `branch_limit`, so there may be too few left for a seed, or for the start itself; use fewer files, or `checkpoint_at = \"ready\"`, where the limit counts from the save (an estimate from one machine)",
            tree_bytes.div_ceil(MIB),
            used / 1_000_000_000,
            used % 1_000_000_000 / 10_000_000,
            self.branch_limit
        ))
    }

    pub fn is_default(&self) -> bool {
        *self == VmShape::default()
    }

    /// The VM program's `-m` value: `256M`.
    pub fn memory_arg(&self) -> String {
        format!("{}M", self.memory_mib)
    }

    /// The bytes of the checkpoint's memory file, and so of the free space a prepare needs for it.
    pub fn memory_bytes(&self) -> u64 {
        u64::from(self.memory_mib) * MIB
    }

    pub fn tree_limits(&self) -> TreeLimits {
        TreeLimits::for_memory(self.memory_mib)
    }

    /// How many times the default memory the guest has, rounded up: what the waits that depend on the memory's size grow by
    /// (saving, loading and checking memory take time in proportion to it). 1 at 256 MiB, 12 at 3072.
    pub fn wait_factor(&self) -> u32 {
        self.memory_mib.div_ceil(DEFAULT_MEMORY_MIB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_shape_is_the_one_every_target_had() {
        let shape = VmShape::default();
        assert_eq!(
            (shape.memory_mib(), shape.branch_limit()),
            (256, 4_000_000_000)
        );
        assert_eq!(shape.memory_arg(), "256M");
        assert_eq!(shape.memory_bytes(), 268_435_456);
        assert_eq!(shape.wait_factor(), 1);
        assert!(shape.is_default());
        assert_eq!(VmShape::of_target(None, None), Ok(shape));
    }

    fn load(tree_mib: u64, entries: u64, archive_mib: u64) -> Load {
        Load {
            tree_bytes: tree_mib * MIB,
            entries,
            archive_bytes: archive_mib * MIB,
        }
    }

    #[test]
    fn the_tree_limit_is_half_the_memory_after_64_mib_and_entries_grow_with_the_memory() {
        let limits = |mib| TreeLimits::for_memory(mib);
        assert_eq!(limits(256).bytes, 96 * MIB);
        assert_eq!(limits(256).entries, 15_000);
        assert_eq!(limits(512).bytes, 224 * MIB);
        assert_eq!(limits(1024).bytes, 480 * MIB);
        assert_eq!(limits(2048).bytes, 992 * MIB);
        assert_eq!(limits(3072).bytes, 1504 * MIB);
        assert_eq!(limits(3072).entries, 180_000);
        assert_eq!(limits(1024).entries, 60_000);
        assert_eq!(limits(2048).entries, 120_000);
    }

    /// The largest tree and archive pair that unpacked in the measurements, and the smallest that did not (MiB each; the tree and
    /// its archive were the same size).
    const MEASURED: [(u32, f64, f64); 4] = [
        (256, 86.0, 86.5),
        (512, 208.0, 212.0),
        (1024, 457.0, 460.0),
        (2048, 940.0, 945.0),
    ];

    #[test]
    fn the_rule_stays_clear_of_the_largest_pair_that_unpacked_and_refuses_the_ones_that_did_not() {
        let bytes = |mib: f64| (mib * MIB as f64) as u64;
        let pair = |memory: u32, size: f64| {
            let load = Load {
                tree_bytes: bytes(size),
                entries: 1,
                archive_bytes: bytes(size),
            };
            TreeLimits::fits(memory, load)
        };
        for (memory, unpacked, failed) in MEASURED {
            // The largest tree, with an archive of its own size, that the rule takes.
            let accepted =
                (f64::from(memory) - unpack_reserve_bytes(memory, 1) as f64 / MIB as f64) / 2.0;
            assert!(pair(memory, accepted), "{memory}");
            assert!(!pair(memory, accepted + 0.01), "{memory}");
            assert!(
                accepted <= unpacked - 4.0,
                "{memory}: {accepted} against {unpacked}"
            );
            assert!(!pair(memory, failed), "{memory}");
        }
    }

    #[test]
    fn the_unpack_reserve_is_88_mib_a_twentieth_of_the_memory_and_3_kib_an_entry() {
        let mib = |memory, entries| unpack_reserve_bytes(memory, entries) as f64 / MIB as f64;
        assert_eq!(mib(256, 0), 101.0);
        assert_eq!(mib(512, 0), 114.0);
        assert_eq!(mib(1024, 0), 140.0);
        assert_eq!(mib(2048, 0), 191.0);
        assert_eq!(mib(320, 0), 104.0);
        assert_eq!(
            unpack_reserve_bytes(256, 1) - unpack_reserve_bytes(256, 0),
            3072
        );
        // The most entries at 2048 MiB cost 351.5625 MiB of it.
        assert_eq!(mib(2048, 120_000), 191.0 + 120_000.0 * 3.0 / 1024.0);
    }

    #[test]
    fn a_tree_that_does_not_compress_is_held_to_the_unpack_peak_not_only_to_its_share() {
        for mib in (256..=DHYVE_MAX_MEMORY_MIB).step_by(64) {
            let share = TreeLimits::for_memory(mib).bytes;
            // Files that pack well are held to the share alone; the same files that do not pack to their archive as well.
            assert!(
                TreeLimits::fits(
                    mib,
                    Load {
                        tree_bytes: share,
                        entries: 1,
                        archive_bytes: 0
                    }
                ),
                "{mib}"
            );
            assert!(
                !TreeLimits::fits(
                    mib,
                    Load {
                        tree_bytes: share,
                        entries: 1,
                        archive_bytes: share
                    }
                ),
                "{mib}"
            );
            let room = u64::from(mib) * MIB - unpack_reserve_bytes(mib, 1) - share;
            assert!(
                TreeLimits::fits(
                    mib,
                    Load {
                        tree_bytes: share,
                        entries: 1,
                        archive_bytes: room
                    }
                ),
                "{mib}"
            );
        }
    }

    #[test]
    fn one_byte_or_one_entry_over_the_limit_does_not_fit_and_the_limit_itself_does() {
        let at = TreeLimits::for_memory(512);
        let room = 512 * MIB - unpack_reserve_bytes(512, at.entries as u64) - at.bytes;
        let exactly = Load {
            tree_bytes: at.bytes,
            entries: at.entries as u64,
            archive_bytes: room,
        };
        assert!(TreeLimits::fits(512, exactly));
        let over = |change: fn(Load) -> Load| TreeLimits::fits(512, change(exactly));
        assert!(!over(|l| Load {
            tree_bytes: l.tree_bytes + 1,
            ..l
        }));
        assert!(!over(|l| Load {
            entries: l.entries + 1,
            ..l
        }));
        assert!(!over(|l| Load {
            archive_bytes: l.archive_bytes + 1,
            ..l
        }));
    }

    #[test]
    fn the_memory_that_fits_is_the_smallest_step_that_holds_the_tree_the_entries_and_the_archive() {
        let fit = |tree_mib, entries, archive_mib| {
            TreeLimits::memory_that_fits(load(tree_mib, entries, archive_mib))
        };
        assert_eq!(fit(0, 0, 0), Some(256));
        assert_eq!(fit(96, 15_000, 0), Some(256));
        assert_eq!(
            TreeLimits::memory_that_fits(Load {
                tree_bytes: 96 * MIB + 1,
                entries: 1,
                archive_bytes: 0
            }),
            Some(320)
        );
        assert_eq!(fit(1, 15_001, 0), Some(320));
        // 320 MiB of files that pack to 100 MiB: it is the share, (memory - 64) / 2 >= 320, that asks for 704.
        assert_eq!(fit(320, 10_000, 100), Some(704));
        // The same files when they do not pack: the archive decides, not the share.
        assert_eq!(fit(320, 10_000, 320), Some(832));
        assert_eq!(fit(100, 10, 200), Some(448));
        assert_eq!(fit(992, 120_000, 0), Some(2048));
        assert_eq!(fit(992, 120_000, 1000), Some(2560));
        assert_eq!(fit(1504, 180_000, 0), Some(3072));
        assert_eq!(fit(1504, 180_000, 1000), None);
        assert_eq!(fit(1505, 1, 0), None);
        assert_eq!(fit(1, 180_001, 0), None);
    }

    #[test]
    fn the_refusal_names_the_memory_that_would_do_or_says_that_none_does() {
        let tight = load(100, 10, 200);
        let words = TreeLimits::refusal(256, tight).unwrap();
        assert!(words.contains("`memory_mib` = 256"), "{words}");
        assert!(words.contains("`memory_mib` = 448 would do"), "{words}");
        assert!(
            words.contains("100 MiB") && words.contains("200 MiB packed"),
            "{words}"
        );
        let none = TreeLimits::refusal(3072, load(1504, 10, 1500)).unwrap();
        assert!(
            none.contains("no `memory_mib` up to 3072 would do"),
            "{none}"
        );
        assert_eq!(TreeLimits::refusal(448, tight), None);
    }

    #[test]
    fn a_shape_outside_the_config_bounds_is_refused() {
        assert!(VmShape::new(512, 3_000_000_000).is_ok());
        assert!(VmShape::new(512, 4_294_967_296).is_ok());
        assert!(VmShape::new(512, 4_294_967_297).is_err());
        assert!(VmShape::new(255, 4_000_000_000).is_err());
        assert!(VmShape::new(320 + 1, 4_000_000_000).is_err());
        assert!(VmShape::new(3072, 4_000_000_000).is_ok());
        assert!(VmShape::new(3136, 4_000_000_000).is_err());
        assert!(VmShape::new(256, 1).is_err());
        assert!(VmShape::new(256, u64::MAX).is_err());
        let big = VmShape::new(2048, 4_000_000_000).unwrap();
        assert_eq!((big.memory_arg().as_str(), big.wait_factor()), ("2048M", 8));
        assert_eq!(big.memory_bytes(), 2 * 1024 * MIB);
        assert_eq!(VmShape::new(320, 4_000_000_000).unwrap().wait_factor(), 2);
    }

    #[test]
    fn the_room_to_write_matches_what_was_measured_at_the_limits() {
        // Measured under QEMU, with the files at the share: 25.1, 48.1, 94.0 and 185.9 MiB.
        for (memory, measured) in [(256u32, 25.1f64), (512, 48.1), (1024, 94.0), (2048, 185.9)] {
            let share = TreeLimits::for_memory(memory).bytes;
            let room = write_room_bytes(memory, share) as f64 / MIB as f64;
            assert!(
                (room - measured).abs() < 2.0,
                "{memory}: {room} against {measured}"
            );
        }
        assert_eq!(write_room_bytes(256, u64::MAX), 0);
    }

    #[test]
    fn the_room_note_says_what_is_left_and_names_the_next_memory_when_it_is_under_64_mib() {
        let at_the_limit = load(96, 100, 0);
        let note = TreeLimits::room_note(256, at_the_limit);
        assert!(note.contains("about 25 MiB"), "{note}");
        assert!(note.contains("no space left on device"), "{note}");
        assert!(
            note.contains("`memory_mib` = 384 would leave about"),
            "{note}"
        );
        let small = TreeLimits::room_note(512, load(10, 100, 0));
        assert!(!small.contains("would leave"), "{small}");
    }

    #[test]
    fn the_cost_of_the_unpack_matches_what_was_measured_and_is_told_when_little_of_the_limit_is_left(
    ) {
        for (files, billions) in [(96, 0.68), (224, 1.03), (480, 1.68), (992, 3.02)] {
            let used = start_branches(files * MIB) as f64 / 1e9;
            assert!((used - billions).abs() < 0.03, "{files}: {used}");
        }
        let shape = VmShape::new(3072, LIMIT).unwrap();
        assert_eq!(shape.unpack_note(992 * MIB), None);
        let note = shape.unpack_note(1504 * MIB).unwrap();
        assert!(
            note.contains("1504 MiB") && note.contains("about 4.35 billion"),
            "{note}"
        );
        assert!(note.contains("`checkpoint_at = \"ready\"`"), "{note}");
        assert_eq!(
            shape.limited_from_checkpoint().unpack_note(1504 * MIB),
            None
        );
        assert_eq!(VmShape::default().unpack_note(96 * MIB), None);
        let said = shape.start_notes(load(1504, 10, 100));
        assert!(said[0].starts_with("dhyve room: "), "{said:?}");
        assert_eq!(said[1..], [note]);
        assert_eq!(shape.start_notes(load(992, 10, 100)).len(), 1);
    }

    const LIMIT: u64 = 4_000_000_000;
    const AT_20_BILLION: u64 = 20_000_000_000;

    #[test]
    fn from_power_on_the_limit_is_the_target_s_own_for_the_prepare_and_for_every_trial() {
        let shape = VmShape::default();
        assert_eq!(shape.limit_from(), LimitFrom::PowerOn);
        assert_eq!(shape.prepare_limit(), Some(LIMIT));
        for count in [0, 430_000_000, AT_20_BILLION, u64::MAX] {
            assert_eq!(shape.trial_limit(count), Ok(LIMIT), "{count}");
        }
    }

    #[test]
    fn from_the_checkpoint_the_prepare_has_no_limit_and_a_trial_has_the_count_plus_the_budget() {
        let shape = VmShape::default().limited_from_checkpoint();
        assert_eq!(shape.limit_from(), LimitFrom::Checkpoint);
        assert_eq!(shape.prepare_limit(), None);
        assert_eq!(shape.trial_limit(0), Ok(LIMIT));
        assert_eq!(shape.trial_limit(430_000_000), Ok(4_430_000_000));
        // Past 2^32 the sum must not wrap, and the count is not cut to 32 bits.
        assert_eq!(shape.trial_limit(AT_20_BILLION), Ok(24_000_000_000));
        assert_eq!(shape.trial_limit(1 << 32), Ok((1 << 32) + LIMIT));
        assert_eq!(shape.trial_limit(934_969_594), Ok(4_934_969_594));
    }

    #[test]
    fn a_count_that_would_not_fit_in_64_bits_is_an_error_and_never_a_wrap() {
        let shape = VmShape::default().limited_from_checkpoint();
        assert_eq!(shape.trial_limit(u64::MAX - LIMIT), Ok(u64::MAX));
        assert!(shape.trial_limit(u64::MAX - LIMIT + 1).is_err());
        assert!(shape.trial_limit(u64::MAX).is_err());
    }

    #[test]
    fn the_limit_rule_keeps_the_memory_and_the_budget_and_makes_the_shape_not_the_default() {
        let shape = VmShape::new(1024, 3_000_000_000).unwrap();
        let from = shape.limited_from_checkpoint();
        assert_eq!(from.memory_mib(), 1024);
        assert_eq!(from.branch_limit(), 3_000_000_000);
        assert!(!from.is_default());
        assert!(!VmShape::default().limited_from_checkpoint().is_default());
        assert_eq!(from.trial_limit(AT_20_BILLION), Ok(23_000_000_000));
    }
}
