//! In which order the output of a guest with several services reached the machine's one console (experimental): `order` in the trial's
//! kept output. The streams of a record have no order between them, so without this key nobody can set one service's lines beside another's.
//!
//! The value is a flat list of pairs, `[what, how many, what, how many, ...]`. `what` is a stream, twice the service's number (0 is the test
//! service) and 1 more for `stderr`, and then that many lines of its kept text follow; or it is [`EVENTS`], and then that many of the
//! record's `events` follow. Every line of every kept text is counted once, also the notes of the recorder about what is missing,
//! so the n-th line counted for a stream is the n-th line of its text.
//!
//! What it says: a stream's lines are in the order they were written, and a line had been written before the guest noted any event that follows it. It
//! notes the end of a service only once it has collected it, so a line before an end can be a result of that end. It collects the output of its services
//! when it can, and a line once its line end came, so of two lines of different streams the later one in this list may have been written first, and a
//! line can be older, also much older, than events that the list has before it.
use crate::kept_faults::EVENTS_KEY;
use crate::kept_output::{MAX_OUTPUT_JSON_BYTES, MAX_SERVICES};
use crate::output_record::{parts, STREAMS};
use serde_json::Value;

/// The key in a trial's kept output. Absent in older records, and when there was no room for it: output is never cut for its sake.
pub const ORDER_KEY: &str = "order";
/// In the place of a stream: events.
pub const EVENTS: i64 = -1;

/// The next things on the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Came {
    /// That many lines of a stream's whole text.
    Lines {
        stream: usize,
        count: u64,
    },
    Event,
}

/// The number of a stream: `service` is its place in the record, 0 for the test service.
pub fn stream_number(service: usize, is_stderr: bool) -> usize {
    service * STREAMS.len() + usize::from(is_stderr)
}

/// A stream before and after it was made to fit: which of its lines are in the kept text, and with how many notes beside them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KeptLines {
    whole: u64,
    /// With a cut: how many lines the kept beginning has, the last of them in part, and how many the kept end has.
    cut: Option<(u64, u64)>,
    has_last_note: bool,
}

fn line_ends(bytes: &[u8]) -> u64 {
    bytes.iter().filter(|b| **b == b'\n').count() as u64
}

impl KeptLines {
    /// `printed` ends with a line end, or is empty. `limit` is what its `HeadTail` was given.
    pub(crate) fn new(printed: &[u8], limit: usize, has_last_note: bool) -> KeptLines {
        let cut = (printed.len() > limit).then(|| {
            let (head, tail) = (limit - limit / 2, limit / 2);
            let tail = &printed[printed.len() - tail..];
            (line_ends(&printed[..head]) + 1, line_ends(tail))
        });
        KeptLines {
            whole: line_ends(printed),
            cut,
            has_last_note,
        }
    }

    /// How many lines of the kept text stand for the line at `index` of the whole.
    fn at(&self, index: u64) -> u64 {
        let of_text = self.cut.map_or(1, |(head, tail)| {
            let note = u64::from(index + 1 == head);
            u64::from(index < head) + note + u64::from(index + tail >= self.whole)
        });
        of_text + u64::from(self.has_last_note && index + 1 == self.whole)
    }
}

/// The list for the kept texts of `streams`, by their number. `None` when `came` does not have each of their lines once.
pub(crate) fn order_json(came: &[Came], streams: &[KeptLines], events: usize) -> Option<Value> {
    let mut pairs: Vec<(i64, u64)> = Vec::new();
    let mut add = |what: i64, count: u64| match pairs.last_mut() {
        _ if count == 0 => {}
        Some((last, n)) if *last == what => *n += count,
        _ => pairs.push((what, count)),
    };
    let mut seen = vec![0u64; streams.len()];
    let mut events_left = events;
    for one in came {
        match *one {
            Came::Event if events_left > 0 => {
                events_left -= 1;
                add(EVENTS, 1);
            }
            Came::Event => {}
            Came::Lines { stream, count } => {
                let kept = streams.get(stream)?;
                let from = seen[stream];
                let to = from.checked_add(count).filter(|to| *to <= kept.whole)?;
                seen[stream] = to;
                add(
                    i64::try_from(stream).ok()?,
                    (from..to).map(|i| kept.at(i)).sum(),
                );
            }
        }
    }
    for (stream, kept) in streams.iter().enumerate() {
        if seen[stream] != kept.whole {
            return None;
        }
        // A stream without a line of its own has nothing but the note.
        let has_only_a_note = kept.whole == 0 && kept.has_last_note;
        add(i64::try_from(stream).ok()?, u64::from(has_only_a_note));
    }
    Some(
        pairs
            .iter()
            .flat_map(|(w, n)| [Value::from(*w), Value::from(*n)])
            .collect(),
    )
}

/// The pairs of a list that can be one: it comes from a worker, so nothing about it is a given.
fn pairs(value: &Value) -> Option<Vec<(i64, u64)>> {
    let list = value.as_array().filter(|l| l.len().is_multiple_of(2))?;
    let streams = stream_number(MAX_SERVICES, true) as i64;
    list.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let what = pair[0]
                .as_i64()
                .filter(|w| (EVENTS..=streams).contains(w))?;
            let most = MAX_OUTPUT_JSON_BYTES as u64;
            let count = pair[1].as_u64().filter(|n| (1..=most).contains(n))?;
            Some((what, count))
        })
        .collect()
}

/// Whether it can be stored. Whether it is of the record it stands in is looked at when it is read.
pub fn is_sound(order: &Value) -> bool {
    pairs(order).is_some()
}

/// The order in a record, when it counts each line of each kept text once and no more events than there are; `None` otherwise.
pub fn of_record(record: &Value) -> Option<Vec<i64>> {
    let pairs = pairs(record.get(ORDER_KEY)?)?;
    let (parts, is_whole) = parts(record)?;
    let mut left = vec![0u64; (MAX_SERVICES + 1) * STREAMS.len()];
    for part in &parts {
        for (place, name) in STREAMS.into_iter().enumerate() {
            let lines = part.stream(name).map_or(0, |s| s.lines().len());
            left[part.number() * STREAMS.len() + place] = lines as u64;
        }
    }
    let events = record.get(EVENTS_KEY).and_then(|e| e.get("list"));
    let mut events_left = events.and_then(Value::as_array).map_or(0, Vec::len) as u64;
    for (what, count) in &pairs {
        let left = match usize::try_from(*what) {
            Ok(stream) => left.get_mut(stream)?,
            Err(_) => &mut events_left,
        };
        *left = left.checked_sub(*count)?;
    }
    let flat = || pairs.iter().flat_map(|(w, n)| [*w, *n as i64]).collect();
    (is_whole && left.iter().all(|n| *n == 0)).then(flat)
}

#[cfg(test)]
#[path = "kept_order_tests.rs"]
mod tests;
