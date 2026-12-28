//! The contract a system under test implements to be explored.
use std::fmt::Debug;

/// Stable identifier for an action. MUST NOT depend on positions in `enabled()`,
/// otherwise deleting one step during shrinking would re-label every later step.
pub type ActionId = u64;

pub trait Sim: Clone {
    type Action: Copy + Debug;

    /// Actions possible now, in a deterministic order.
    fn enabled(&self) -> Vec<Self::Action>;
    fn action_id(action: &Self::Action) -> ActionId;
    /// Pure transition: returns the next state, never mutates `self`.
    fn apply(&self, action: Self::Action) -> Self;
    /// Abstract state used as exploration "coverage".
    fn signature(&self) -> u64;
    fn violated(&self) -> bool;
    /// An exact identity for this state, used only by the exhaustive check (`check::check`). `None`, the default,
    /// means "not provided": the check then refuses the target.
    ///
    /// Unlike `signature`, which steers the search and may leave things out (the lock-lease demo keeps only the time
    /// left on a lease, not the time), the key must contain everything the future depends on: two states with equal
    /// keys must have the same `enabled()` actions, the same results from `apply` and the same `violated()`. Time and
    /// every counter belong in it. It must be the bytes themselves, never a hash, because the check compares whole
    /// keys. A key that leaves something out can make the check say "no violation" wrongly.
    fn state_key(&self) -> Option<Vec<u8>> {
        None
    }
    /// Optional readable text of the whole state, used by the exhaustive check to catch a `state_key` that leaves a
    /// field out: when two states have the same key but different text, the check stops with an error. `None`, the
    /// default, means "not provided"; the check then compares only the enabled actions and says the key was only
    /// partly checked. A hand-written `Debug` that skips a field hides that field here too.
    fn state_text(&self) -> Option<String> {
        None
    }
}

/// FNV-1a over u64 parts: a stable, dependency-free way to build `ActionId`s.
pub fn stable_id(parts: &[u64]) -> ActionId {
    parts
        .iter()
        .flat_map(|p| p.to_le_bytes())
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
}
