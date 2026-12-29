//! The shape of the VM a target asks for: its memory and its branch limit, and what follows from the memory (how big a tree
//! the guest can unpack and still have room to write, and how long the waits that depend on the memory's size are).
//!
//! Everything that was fixed at 256 MiB hangs off one value here, so that a different memory is one change in one place.
use hairspring_engine::config::{
    DHYVE_DEFAULT_BRANCH_LIMIT, DHYVE_DEFAULT_MEMORY_MIB, DHYVE_MAX_BRANCH_LIMIT,
    DHYVE_MAX_MEMORY_MIB, DHYVE_MEMORY_STEP_MIB, DHYVE_MIN_BRANCH_LIMIT, DHYVE_MIN_MEMORY_MIB,
};

const MIB: u64 = 1024 * 1024;
/// What the guest keeps for itself before the tree and the program, in MiB. The tree limit counts only what is left, so a
/// bigger memory gives a bigger tree and the 256 MiB guest keeps the 48 MiB it always had.
const GUEST_RESERVE_MIB: u64 = 64;
/// A quarter of the rest is the most the tree may take. The unpacked tree and the archive it came from are both in memory
/// while the kernel unpacks it, so the peak is twice the tree plus what the guest keeps: at the limit that is half the memory
/// and a bit, and after the unpack the program has three quarters of the rest (see `docs/experimental-dhyve-backend.md`).
const TREE_SHARE_DIVISOR: u64 = 4;
/// The entries a 256 MiB guest takes; the limit grows with the memory by the same ratio.
const ENTRIES_AT_DEFAULT: usize = 15_000;

/// The most a tree may hold for one memory: bytes (counted in whole pages) and entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeLimits {
    pub bytes: u64,
    pub entries: usize,
}

impl TreeLimits {
    /// `(memory_mib - 64) / 4` MiB and `15,000 x memory_mib / 256` entries. At 256 MiB that is 48 MiB and 15,000.
    pub fn for_memory(memory_mib: u32) -> TreeLimits {
        let mib = u64::from(memory_mib);
        TreeLimits {
            bytes: mib.saturating_sub(GUEST_RESERVE_MIB) / TREE_SHARE_DIVISOR * MIB,
            entries: ENTRIES_AT_DEFAULT * memory_mib as usize / DEFAULT_MEMORY_MIB as usize,
        }
    }

    /// The smallest memory the config allows whose limits hold `bytes` and `entries`, or `None` when even the largest does not.
    pub fn memory_that_fits(bytes: u64, entries: u64) -> Option<u32> {
        let steps =
            (DHYVE_MIN_MEMORY_MIB..=DHYVE_MAX_MEMORY_MIB).step_by(DHYVE_MEMORY_STEP_MIB as usize);
        steps.into_iter().find(|mib| {
            let limits = TreeLimits::for_memory(*mib);
            bytes <= limits.bytes && entries <= limits.entries as u64
        })
    }
}

/// The memory and the branch limit of one target's VM. The default is the shape every target had before they could be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmShape {
    memory_mib: u32,
    branch_limit: u64,
}

impl Default for VmShape {
    fn default() -> VmShape {
        VmShape {
            memory_mib: DEFAULT_MEMORY_MIB,
            branch_limit: DHYVE_DEFAULT_BRANCH_LIMIT,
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

    pub fn branch_limit(&self) -> u64 {
        self.branch_limit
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
    /// (saving, loading and checking memory take time in proportion to it). 1 at 256 MiB, 8 at 2048.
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

    #[test]
    fn the_tree_limit_is_a_quarter_of_the_memory_after_64_mib_and_the_old_limit_at_256() {
        let limits = |mib| TreeLimits::for_memory(mib);
        assert_eq!(limits(256).bytes, 48 * MIB);
        assert_eq!(limits(256).entries, 15_000);
        assert_eq!(limits(512).bytes, 112 * MIB);
        assert_eq!(limits(1024).bytes, 240 * MIB);
        assert_eq!(limits(2048).bytes, 496 * MIB);
        assert_eq!(limits(1024).entries, 60_000);
        assert_eq!(limits(2048).entries, 120_000);
    }

    #[test]
    fn at_every_allowed_memory_twice_the_tree_and_the_reserve_leave_half_the_memory_free() {
        // The peak while the kernel unpacks: the tree, the archive it comes from, and what the guest keeps.
        for mib in (256..=2048).step_by(64) {
            let tree = TreeLimits::for_memory(mib).bytes / MIB;
            let peak = 2 * tree + GUEST_RESERVE_MIB;
            assert!(
                peak * 2 <= u64::from(mib) + GUEST_RESERVE_MIB,
                "{mib}: peak {peak}"
            );
        }
    }

    #[test]
    fn the_memory_that_fits_is_the_smallest_step_whose_limits_hold_the_tree() {
        assert_eq!(TreeLimits::memory_that_fits(0, 0), Some(256));
        assert_eq!(TreeLimits::memory_that_fits(48 * MIB, 15_000), Some(256));
        assert_eq!(TreeLimits::memory_that_fits(48 * MIB + 1, 1), Some(320));
        assert_eq!(TreeLimits::memory_that_fits(123 * MIB, 12_000), Some(576));
        assert_eq!(TreeLimits::memory_that_fits(217 * MIB, 4_000), Some(960));
        assert_eq!(TreeLimits::memory_that_fits(1, 15_001), Some(320));
        assert_eq!(TreeLimits::memory_that_fits(496 * MIB, 120_000), Some(2048));
        assert_eq!(TreeLimits::memory_that_fits(496 * MIB + 1, 1), None);
        assert_eq!(TreeLimits::memory_that_fits(1, 120_001), None);
    }

    #[test]
    fn a_shape_outside_the_config_bounds_is_refused() {
        assert!(VmShape::new(512, 3_000_000_000).is_ok());
        assert!(VmShape::new(512, 4_294_967_296).is_ok());
        assert!(VmShape::new(512, 4_294_967_297).is_err());
        assert!(VmShape::new(255, 4_000_000_000).is_err());
        assert!(VmShape::new(320 + 1, 4_000_000_000).is_err());
        assert!(VmShape::new(4096, 4_000_000_000).is_err());
        assert!(VmShape::new(256, 1).is_err());
        assert!(VmShape::new(256, u64::MAX).is_err());
        let big = VmShape::new(2048, 4_000_000_000).unwrap();
        assert_eq!((big.memory_arg().as_str(), big.wait_factor()), ("2048M", 8));
        assert_eq!(big.memory_bytes(), 2 * 1024 * MIB);
        assert_eq!(VmShape::new(320, 4_000_000_000).unwrap().wait_factor(), 2);
    }
}
