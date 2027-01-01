//! Reading the record a run keeps of a trial's output: its streams, the lines of them that are whole, and why the record
//! may lack something. Everything that looks through kept output reads it here, so that a new key is learnt once.
//!
//! The record is JSON a worker sent, so nothing in it is trusted:
//! - `stdout`, `stderr`: text; `stdout_omitted_bytes`, `stderr_omitted_bytes`: how much was cut from the middle of one,
//!   with a line `[... N bytes omitted ...]` at the cut;
//! - `incomplete`: true when output was lost before the host had it, nobody knows how much; each stream then ends with
//!   [`LOST_NOTE`];
//! - `cut_at_ns`: beside `incomplete`, from when on nothing but reports was kept, when that is known;
//! - `services`: in a guest with several services, the others, each with a `name` and the keys above. The keys at the top
//!   are then those of the test service.
//!
//! A stream can also have lost its beginning with no key that says so; its length shows it.
use serde_json::{Map, Value};

/// The streams of one program, in the order they are read. The records give no order between the two.
pub const STREAMS: [&str; 2] = ["stdout", "stderr"];
/// Most services read from a record. One with more is taken for one that lacks something.
pub const MAX_SERVICES: usize = 32;
/// The last line of each stream when output was lost before the host had it. Not a line of the program.
pub const LOST_NOTE: &str = crate::kept_output::INCOMPLETE_NOTE;
/// The longest end of a stream a worker keeps, in bytes, and how often it halves that to make a record fit. A longer
/// stream loses its beginning, and the record does not say so; its length does.
pub const KEPT_END_BYTES: usize = 64 * 1024;
const KEPT_END_HALVINGS: u32 = 6;
/// A cut lands on a character boundary, so what is left can be this much shorter than the limit.
const BOUNDARY_SLACK: usize = 3;

/// Why nobody can say that a trial did not print something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gap {
    /// The worker kept no output for the trial.
    NotKept,
    /// The run's allowance for kept output was used up.
    OverAllowance,
    /// The stored record is gone or is not a record.
    Unreadable,
    /// A stream that was asked for is not in the record.
    StreamMissing,
    /// Part of a stream was cut to make the record fit.
    Cut,
    /// Output was lost before the host had it, nobody knows how much.
    Lost,
}

impl Gap {
    pub fn as_str(self) -> &'static str {
        match self {
            Gap::NotKept => "not_kept",
            Gap::OverAllowance => "over_allowance",
            Gap::Unreadable => "unreadable",
            Gap::StreamMissing => "stream_missing",
            Gap::Cut => "cut",
            Gap::Lost => "lost",
        }
    }
}

/// One of the other services of a guest that runs several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceId {
    /// Its place in the record, from 1. The test service, at the top of the record, is 0 and has no `ServiceId`.
    pub number: usize,
    /// Its name as the record has it: untrusted text.
    pub name: String,
}

/// One stream of one program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// `None` for the program under test, or the test service.
    pub service: Option<ServiceId>,
    pub name: &'static str,
    pub text: String,
    /// The note where the middle was cut, if it was.
    cut_note: Option<CutNote>,
    lost_its_start: bool,
    /// Output was lost, and the text ends with [`LOST_NOTE`] to say so.
    lost: bool,
}

/// How the line reads that stands where the middle of a stream was cut.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CutNote {
    Exactly(String),
    /// The count is not a number, so the note's own is not known.
    AnyCount,
}

impl CutNote {
    fn is(&self, line: &str) -> bool {
        match self {
            CutNote::Exactly(note) => line == note,
            CutNote::AnyCount => line.starts_with("[... ") && line.ends_with(" bytes omitted ...]"),
        }
    }

    /// Whether `line` is what is left of the note after the beginning of the stream was dropped too.
    fn may_end_in(&self, line: &str) -> bool {
        match self {
            CutNote::Exactly(note) => !line.is_empty() && note.ends_with(line),
            CutNote::AnyCount => line.ends_with(" bytes omitted ...]"),
        }
    }
}

/// A line of a stream with its number, from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    pub number: u64,
    pub text: &'a str,
}

impl Stream {
    /// The place of the stream among all that a record can have: the test service's two, then those of each service.
    pub fn position(&self) -> usize {
        let within = STREAMS.iter().position(|s| *s == self.name).unwrap_or(0);
        self.service.as_ref().map_or(0, |s| s.number) * STREAMS.len() + within
    }

    /// All lines, numbered by their place: split at line feeds only, without the empty piece after a final one. The notes
    /// about missing output are among them.
    pub fn lines(&self) -> Vec<&str> {
        let mut lines: Vec<&str> = self.text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        lines
    }

    /// Whether the line at `index` of `lines` is a note about missing output, which the recorder wrote and not the program.
    /// Only the exact line counts, and only in a stream whose record says that something is missing: a program may
    /// print a line that reads the same.
    pub fn is_note(&self, lines: &[&str], index: usize) -> bool {
        let line = lines[index];
        let is_cut_note = self.cut_note.as_ref().is_some_and(|note| {
            let is_end_of_note = index == 0 && self.lost_its_start && note.may_end_in(line);
            note.is(line) || is_end_of_note
        });
        is_cut_note || (self.lost && index + 1 == lines.len() && line == LOST_NOTE)
    }

    /// The program's lines that are known to be whole. Left out are the notes about missing output and the lines beside
    /// them, which may be halves: half a line looks like one that nobody else printed.
    pub fn whole_lines(&self) -> Vec<Line<'_>> {
        let lines = self.lines();
        let is_note: Vec<bool> = (0..lines.len()).map(|i| self.is_note(&lines, i)).collect();
        // Output that was lost is missing before its note, which is the last line, so nothing follows that one.
        let is_beside = |i: usize| (i > 0 && is_note[i - 1]) || is_note.get(i + 1) == Some(&true);
        (0..lines.len())
            .filter(|i| (*i > 0 || !self.lost_its_start) && !is_note[*i] && !is_beside(*i))
            .map(|i| Line {
                number: i as u64 + 1,
                text: lines[i],
            })
            .collect()
    }

    /// Whether output was lost before the host had it, whatever else is missing. `gap` names only the most important reason.
    pub fn lost_output(&self) -> bool {
        self.lost
    }

    fn gap(&self) -> Option<Gap> {
        if self.cut_note.is_some() || self.lost_its_start {
            Some(Gap::Cut)
        } else {
            self.lost.then_some(Gap::Lost)
        }
    }
}

/// The streams of a trial that were asked for, and what is missing from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputRecord {
    /// The test service's, then each other service's in the record's order.
    pub streams: Vec<Stream>,
    /// The most important reason why something may be missing; `None` when all of the output is here.
    pub gap: Option<Gap>,
}

/// One program's part of a record.
#[derive(Debug, Clone)]
pub struct Part<'a> {
    pub service: Option<ServiceId>,
    fields: &'a Map<String, Value>,
}

impl Part<'_> {
    /// 0 for the program under test or the test service, else the service's number.
    pub fn number(&self) -> usize {
        self.service.as_ref().map_or(0, |s| s.number)
    }

    pub fn has(&self, stream: &str) -> bool {
        self.fields.get(stream).is_some_and(Value::is_string)
    }

    /// Bytes cut from the middle of a stream; 0 for a count that is not a number.
    pub fn omitted_bytes(&self, stream: &str) -> u64 {
        self.omitted(stream).and_then(Value::as_u64).unwrap_or(0)
    }

    /// Whether output was lost before the host had it. Anything but a plain `false` says so.
    pub fn is_incomplete(&self) -> bool {
        self.fields
            .get("incomplete")
            .is_some_and(|v| v.as_bool() != Some(false))
    }

    /// From when on the output was not kept, in nanoseconds since the start of the test; `None` when that is not known or nothing was cut.
    pub fn cut_at_ns(&self) -> Option<u64> {
        self.fields.get("cut_at_ns").and_then(Value::as_u64)
    }

    fn omitted(&self, stream: &str) -> Option<&Value> {
        self.fields.get(&format!("{stream}_omitted_bytes"))
    }

    /// `None` when the stream is not there as text.
    pub fn stream(&self, name: &'static str) -> Option<Stream> {
        let text = self.fields.get(name)?.as_str()?.to_owned();
        let cut_note = match self.omitted(name).map(Value::as_u64) {
            None | Some(Some(0)) => None,
            Some(Some(n)) => Some(CutNote::Exactly(format!("[... {n} bytes omitted ...]"))),
            Some(None) => Some(CutNote::AnyCount),
        };
        Some(Stream {
            // Only records from before there were services lose a beginning without a word.
            lost_its_start: self.service.is_none() && may_have_lost_its_beginning(text.len()),
            service: self.service.clone(),
            name,
            text,
            cut_note,
            lost: self.is_incomplete(),
        })
    }
}

/// Whether text of this length may be the end of something longer. A stream that happens to have just this length is
/// taken for a cut one: that costs a "cannot tell", never a wrong "did not print it".
fn may_have_lost_its_beginning(len: usize) -> bool {
    (0..=KEPT_END_HALVINGS)
        .map(|n| KEPT_END_BYTES >> n)
        .any(|limit| (limit - BOUNDARY_SLACK..=limit).contains(&len))
}

fn service(number: usize, value: &Value) -> Option<Part<'_>> {
    let fields = value.as_object()?;
    let name = fields.get("name")?.as_str()?.to_owned();
    Some(Part {
        service: Some(ServiceId { number, name }),
        fields,
    })
}

/// The parts of a record, the test service's first. The flag is false when the list of services cannot be read whole.
/// `None` when the value is not a record.
pub fn parts(record: &Value) -> Option<(Vec<Part<'_>>, bool)> {
    let fields = record.as_object()?;
    let mut parts = vec![Part {
        service: None,
        fields,
    }];
    let Some(services) = fields.get("services") else {
        return Some((parts, true));
    };
    let list = services.as_array().map_or(&[][..], Vec::as_slice);
    let mut whole = services.is_array() && list.len() <= MAX_SERVICES;
    for (i, value) in list.iter().take(MAX_SERVICES).enumerate() {
        match service(i + 1, value) {
            Some(part) => parts.push(part),
            None => whole = false,
        }
    }
    Some((parts, whole))
}

/// Reads the `wanted` streams of every program in a record, in that order. `None` for bytes that are not a record.
pub fn read(bytes: &[u8], wanted: &[&'static str]) -> Option<OutputRecord> {
    let record: Value = serde_json::from_slice(bytes).ok()?;
    let (parts, whole) = parts(&record)?;
    let streams: Vec<Stream> = parts
        .iter()
        .flat_map(|p| wanted.iter().filter_map(|name| p.stream(name)))
        .collect();
    let gaps: Vec<Gap> = streams.iter().filter_map(Stream::gap).collect();
    let gap = if !whole || streams.len() < parts.len() * wanted.len() {
        Some(Gap::StreamMissing)
    } else if gaps.contains(&Gap::Cut) {
        Some(Gap::Cut)
    } else {
        gaps.first().copied()
    };
    Some(OutputRecord { streams, gap })
}

#[cfg(test)]
#[path = "output_record_tests.rs"]
mod tests;
