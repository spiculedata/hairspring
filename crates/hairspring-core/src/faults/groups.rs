//! The two groups of a partition.
use super::MAX_SERVICES;

/// Two groups of services with nobody in both. The first is the one with the lowest number, so that there is one way to say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Groups {
    first: u32,
    second: u32,
}

impl Groups {
    /// Of two sets of service numbers, one bit for each. `None` when one is empty or a service is in both.
    pub const fn new(a: u32, b: u32) -> Option<Groups> {
        if a == 0 || b == 0 || a & b != 0 {
            return None;
        }
        let (first, second) = if a.trailing_zeros() < b.trailing_zeros() {
            (a, b)
        } else {
            (b, a)
        };
        Some(Groups { first, second })
    }

    /// The same two sets, as bits.
    pub const fn bits(self) -> (u32, u32) {
        (self.first, self.second)
    }

    pub fn first(self) -> impl Iterator<Item = u8> {
        members(self.first)
    }

    pub fn second(self) -> impl Iterator<Item = u8> {
        members(self.second)
    }
}

fn members(bits: u32) -> impl Iterator<Item = u8> {
    (0..MAX_SERVICES as u8).filter(move |n| bits >> n & 1 == 1)
}
