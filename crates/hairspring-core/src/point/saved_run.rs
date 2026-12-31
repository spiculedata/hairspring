//! Points inside a run whose machine was saved (experimental): an exact count of branches after the run's save.
//!
//! A machine-level run has no trace of steps or choices to cut, so what its point is made of is the input the run
//! executed with, the seeds that led to the place and the branch count of each step on the way. The same input, seeds
//! and counts give the same hash in any run.
use super::encoding::{escape_value, sha256_hex};

/// The identity scheme of a run whose points are branch counts. It is not a [`super::BackendKind`]'s: such a run records
/// no list of inputs, only the one id its backend works out from all of them.
pub const SAVED_RUN_SCHEME: &str = "dhyve/1";
const HASH_HEADER: &str = "hairspring-saved-point v1\n";

/// One stop on the way to a point: the seed the run was given, and the count, in branches after the run's save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedStep {
    pub seed: u64,
    pub branches: u64,
}

/// The identity text of a run of `target` that executed with the input `input_id`.
pub fn saved_run_identity(target: &str, input_id: &str) -> String {
    format!(
        "scheme={SAVED_RUN_SCHEME}\ntarget={}\ninput_id={}\n",
        escape_value(target),
        escape_value(input_id)
    )
}

/// The hash of the point that `steps` lead to, first stop first, as lowercase hex.
pub fn saved_point_hash(identity: &str, steps: &[SavedStep]) -> String {
    let steps: String = steps
        .iter()
        .map(|s| format!("seed={} cut=b{}\n", s.seed, s.branches))
        .collect();
    sha256_hex(format!("{HASH_HEADER}{identity}{steps}").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_its_input_its_seeds_and_its_counts() {
        let id = saved_run_identity("demo", "ab12");
        assert_eq!(id, "scheme=dhyve/1\ntarget=demo\ninput_id=ab12\n");
        let step = |seed, branches| SavedStep { seed, branches };
        let one = saved_point_hash(&id, &[step(7, 100)]);
        assert_eq!(one.len(), 64);
        assert_eq!(one, saved_point_hash(&id, &[step(7, 100)]));
        let other_input = saved_run_identity("demo", "ab13");
        for other in [
            saved_point_hash(&id, &[step(8, 100)]),
            saved_point_hash(&id, &[step(7, 101)]),
            saved_point_hash(&id, &[step(7, 100), step(9, 5)]),
            saved_point_hash(&other_input, &[step(7, 100)]),
        ] {
            assert_ne!(one, other);
        }
    }

    #[test]
    fn a_target_name_cannot_add_a_line_of_its_own() {
        let id = saved_run_identity("a\ninput_id=x", "ab");
        assert_eq!(id.lines().count(), 3, "{id}");
    }
}
