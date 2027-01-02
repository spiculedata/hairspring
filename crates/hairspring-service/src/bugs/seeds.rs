//! Which seeds a run ran, held as ranges: runs take seeds in order, so a run of ten thousand is nearly always one.
use serde::{Deserialize, Serialize};

/// Most ranges that are held.
const MAX_RANGES: usize = 1000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SeedRanges {
    /// First and last seed of each, in the order they came.
    ranges: Vec<(u64, u64)>,
    /// There were more than could be held.
    more: bool,
}

impl SeedRanges {
    pub fn add(&mut self, seed: u64) {
        let held = self.ranges.len();
        match self.ranges.last_mut() {
            Some((_, last)) if last.checked_add(1) == Some(seed) => *last = seed,
            _ if held < MAX_RANGES => self.ranges.push((seed, seed)),
            _ => self.more = true,
        }
    }

    /// `None` when nobody can say: some seeds were not held.
    pub fn has(&self, seed: u64) -> Option<bool> {
        let held = self.ranges.iter().any(|(a, b)| (*a..=*b).contains(&seed));
        match held || !self.more {
            true => Some(held),
            false => None,
        }
    }

    /// Whether both hold the same seeds, in whatever order they ran. `None` when nobody can say.
    pub fn same(&self, other: &SeedRanges) -> Option<bool> {
        let whole = !self.more && !other.more;
        whole.then(|| self.joined() == other.joined())
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    fn joined(&self) -> Vec<(u64, u64)> {
        let mut sorted = self.ranges.clone();
        sorted.sort_unstable();
        let mut out: Vec<(u64, u64)> = Vec::new();
        for (a, b) in sorted {
            match out.last_mut() {
                Some((_, last)) if a <= last.saturating_add(1) => *last = b.max(*last),
                _ => out.push((a, b)),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(seeds: impl IntoIterator<Item = u64>) -> SeedRanges {
        let mut r = SeedRanges::default();
        seeds.into_iter().for_each(|s| r.add(s));
        r
    }

    #[test]
    fn seeds_in_order_are_one_range_and_the_order_does_not_matter() {
        let r = of(5..10_000);
        assert_eq!(r.ranges, [(5, 9_999)]);
        assert_eq!((r.has(5), r.has(4)), (Some(true), Some(false)));
        assert_eq!(of([3, 1, 2, 2]).same(&of(1..4)), Some(true));
        assert_eq!(of(1..4).same(&of(1..5)), Some(false));
        assert_eq!(of([u64::MAX, 0]).ranges.len(), 2);
    }

    #[test]
    fn what_was_not_held_is_not_known() {
        let r = of((0..=MAX_RANGES as u64).map(|i| i * 2));
        assert_eq!((r.has(0), r.has(MAX_RANGES as u64 * 2)), (Some(true), None));
        assert_eq!(r.same(&r), None);
    }
}
