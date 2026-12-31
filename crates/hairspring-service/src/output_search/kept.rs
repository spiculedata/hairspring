//! What a trial's kept-output record says it holds, and how sure a search of it can be.
use hairspring_store::KeptState;
use serde_json::Value;

/// The longest end of a stream a worker keeps, in bytes, and how often it halves that to make a record fit. A longer
/// stream loses its beginning, and the record does not say so; its length does.
const KEPT_END_BYTES: usize = 64 * 1024;
const KEPT_END_HALVINGS: u32 = 6;
/// A cut lands on a character boundary, so what is left can be this much shorter than the limit.
const BOUNDARY_SLACK: usize = 3;

/// Why a trial cannot be said to lack the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gap {
    /// The worker kept no output for the trial.
    NotKept,
    /// The run's allowance for kept output was used up.
    OverAllowance,
    /// The stored record is gone or is not a record.
    Unreadable,
    /// A stream that was to be searched is not in the record.
    StreamMissing,
    /// Part of a stream that was searched is missing.
    Cut,
}

impl Gap {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Gap::NotKept => "not_kept",
            Gap::OverAllowance => "over_allowance",
            Gap::Unreadable => "unreadable",
            Gap::StreamMissing => "stream_missing",
            Gap::Cut => "cut",
        }
    }
}

/// Why a trial with no output record has none.
pub(super) fn no_record(kept: KeptState) -> Gap {
    match kept {
        KeptState::DroppedCap => Gap::OverAllowance,
        KeptState::NotKept | KeptState::Kept => Gap::NotKept,
    }
}

/// One stream of a record.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stream {
    pub name: &'static str,
    pub text: String,
}

/// The streams of a record that were asked for, and what is missing from them.
#[derive(Debug)]
pub(super) struct Kept {
    pub streams: Vec<Stream>,
    pub gap: Option<Gap>,
}

/// Whether text of this length may be the end of something longer. A stream that happens to have just this length is
/// taken for a cut one: that costs a "cannot tell", never a wrong "does not have it".
fn may_have_lost_its_beginning(len: usize) -> bool {
    (0..=KEPT_END_HALVINGS)
        .map(|n| KEPT_END_BYTES >> n)
        .any(|limit| (limit - BOUNDARY_SLACK..=limit).contains(&len))
}

fn is_cut(record: &Value, stream: &Stream) -> bool {
    let omitted = record
        .get(format!("{}_omitted_bytes", stream.name))
        .is_some_and(|v| v.as_u64() != Some(0));
    omitted || may_have_lost_its_beginning(stream.text.len())
}

/// Reads the `wanted` streams of a record, in that order. `None` for bytes that are not a record.
pub(super) fn read(bytes: &[u8], wanted: &[&'static str]) -> Option<Kept> {
    let mut record: Value = serde_json::from_slice(bytes).ok()?;
    let fields = record.as_object_mut()?;
    let streams: Vec<Stream> = wanted
        .iter()
        .filter_map(|&name| match fields.remove(name) {
            Some(Value::String(text)) => Some(Stream { name, text }),
            _ => None,
        })
        .collect();
    let gap = if streams.len() < wanted.len() {
        Some(Gap::StreamMissing)
    } else if streams.iter().any(|s| is_cut(&record, s)) {
        Some(Gap::Cut)
    } else {
        None
    };
    Some(Kept { streams, gap })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gap(record: Value, wanted: &[&'static str]) -> Option<Gap> {
        read(record.to_string().as_bytes(), wanted).unwrap().gap
    }

    #[test]
    fn only_the_streams_asked_for_decide_whether_something_is_missing() {
        let record = json!({ "stdout": "a", "stderr": "b", "stderr_omitted_bytes": 5 });
        assert_eq!(gap(record.clone(), &["stdout"]), None);
        assert_eq!(gap(record.clone(), &["stderr"]), Some(Gap::Cut));
        assert_eq!(gap(record, &["stdout", "stderr"]), Some(Gap::Cut));
        let half = json!({ "stdout": "a" });
        assert_eq!(gap(half.clone(), &["stdout"]), None);
        assert_eq!(gap(half, &["stdout", "stderr"]), Some(Gap::StreamMissing));
    }

    #[test]
    fn zero_bytes_left_out_is_nothing_left_out() {
        let record = json!({ "stdout": "a", "stdout_omitted_bytes": 0 });
        assert_eq!(gap(record, &["stdout"]), None);
    }

    #[test]
    fn a_stream_of_exactly_a_keepers_limit_may_be_the_end_of_a_longer_one() {
        for len in [65536, 65533, 32768, 16384, 8191, 1024] {
            assert!(may_have_lost_its_beginning(len), "{len}");
        }
        for len in [0, 1, 1020, 1025, 40_000, 65_532, 65_537] {
            assert!(!may_have_lost_its_beginning(len), "{len}");
        }
    }

    #[test]
    fn what_is_not_a_record_is_not_read_as_an_empty_one() {
        assert!(read(b"not json", &["stdout"]).is_none());
        assert!(read(b"[]", &["stdout"]).is_none());
    }
}
