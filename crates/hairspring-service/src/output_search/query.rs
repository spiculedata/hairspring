//! The parameters of an output search, checked, and the place in a run a page starts from.
use super::text::Needle;
use crate::query::{parse_bool, parse_seed, parse_verdict};
use crate::{Result, ServiceError};
use hairspring_core::environment::is_unsafe_display_char;
use hairspring_engine::output_record::{MAX_SERVICES, STREAMS};
use hairspring_store::{TrialOutputRow, TrialVerdict};

/// Longest text to look for, in characters.
pub const MAX_NEEDLE_CHARS: usize = 200;
/// Lines of context on each side of a hit when a caller does not say, and at most.
pub const DEFAULT_CONTEXT_LINES: usize = 1;
pub const MAX_CONTEXT_LINES: usize = 5;
/// Longest number in a cursor, in digits.
const MAX_CURSOR_DIGITS: usize = 19;
/// Streams a record can have: those of the test service and of each other service.
const MAX_STREAMS: usize = STREAMS.len() * (1 + MAX_SERVICES);

/// What to look for in a run's kept output, as a caller sent it.
#[derive(Debug, Clone, Default)]
pub struct OutputQuery {
    /// Plain text, never a pattern. It is looked for within a line. A character that answers spell out, as in `\u{1B}`, is
    /// written that way here too; a tab can also be sent as it is.
    pub text: Option<String>,
    pub ignore_case: Option<String>,
    pub verdict: Option<String>,
    /// `stdout` or `stderr`; both when left out.
    pub stream: Option<String>,
    /// An exact seed, as a decimal string.
    pub seed: Option<String>,
    /// Lines of context on each side of a hit. Not used for the list of seeds.
    pub context: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

fn invalid(what: &str) -> ServiceError {
    ServiceError::InvalidRequest(format!("`{what}` is not valid"))
}

/// The checked form of an [`OutputQuery`].
pub(super) struct Search {
    pub needle: Needle,
    pub streams: Vec<&'static str>,
    pub context: usize,
    verdict: Option<TrialVerdict>,
    seed: Option<u64>,
}

impl Search {
    pub(super) fn parse(q: &OutputQuery) -> Result<Search> {
        let text = q.text.as_deref().ok_or_else(|| invalid("q"))?;
        let ignore_case = parse_bool(q.ignore_case.as_deref(), "ignore_case")?.unwrap_or(false);
        let chars = text.chars().count();
        if chars == 0
            || chars > MAX_NEEDLE_CHARS
            || text.chars().any(|c| c != '\t' && is_unsafe_display_char(c))
        {
            return Err(invalid("q"));
        }
        Ok(Search {
            needle: Needle::new(text, ignore_case),
            streams: streams(q.stream.as_deref())?,
            context: context(q.context.as_deref())?,
            verdict: parse_verdict(q.verdict.as_deref())?,
            seed: parse_seed(q.seed.as_deref())?,
        })
    }

    pub(super) fn wants(&self, t: &TrialOutputRow) -> bool {
        self.verdict.is_none_or(|v| t.verdict == v) && self.seed.is_none_or(|s| t.seed == s)
    }
}

fn streams(s: Option<&str>) -> Result<Vec<&'static str>> {
    match s {
        None => Ok(STREAMS.to_vec()),
        Some(name) => STREAMS
            .into_iter()
            .find(|k| *k == name)
            .map(|k| vec![k])
            .ok_or_else(|| invalid("stream")),
    }
}

fn context(s: Option<&str>) -> Result<usize> {
    match s {
        None => Ok(DEFAULT_CONTEXT_LINES),
        Some(n) if n.len() == 1 => n
            .parse()
            .ok()
            .filter(|n| *n <= MAX_CONTEXT_LINES)
            .ok_or_else(|| invalid("context")),
        Some(_) => Err(invalid("context")),
    }
}

/// How far a search of lines has got: everything up to and including this place has been dealt with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// The whole of this trial.
    Trial(u64),
    /// This trial up to a line (from 1; 0 is before the first) of a stream, by its `Stream::position`.
    Line(u64, usize, u64),
}

impl Place {
    /// `None` for no cursor. A cursor is one that [`Place::cursor`] wrote: `SEQ`, or `SEQ-STREAM-LINE`.
    pub(super) fn parse(cursor: Option<&str>) -> Result<Option<Place>> {
        let Some(cursor) = cursor else {
            return Ok(None);
        };
        let numbers: Option<Vec<u64>> = cursor.split('-').map(number).collect();
        match numbers.as_deref() {
            Some([seq]) => Ok(Some(Place::Trial(*seq))),
            Some([seq, stream, line]) if *stream < MAX_STREAMS as u64 => {
                Ok(Some(Place::Line(*seq, *stream as usize, *line)))
            }
            _ => Err(invalid("cursor")),
        }
    }

    pub(super) fn cursor(self) -> String {
        match self {
            Place::Trial(seq) => seq.to_string(),
            Place::Line(seq, stream, line) => format!("{seq}-{stream}-{line}"),
        }
    }

    /// The last trial that need not be read again.
    pub(super) fn trials_done(self) -> Option<u64> {
        match self {
            Place::Trial(seq) => Some(seq),
            Place::Line(seq, _, _) => seq.checked_sub(1),
        }
    }

    /// Whether a search that starts here is part-way through trial `seq`.
    pub(super) fn is_within(self, seq: u64) -> bool {
        matches!(self, Place::Line(s, _, _) if s == seq)
    }

    /// The number of lines of stream `stream` of trial `seq` that have been dealt with; `None` for all of them.
    pub(super) fn lines_done(self, seq: u64, stream: usize) -> Option<u64> {
        match self {
            Place::Line(s, at, line) if s == seq => match stream.cmp(&at) {
                std::cmp::Ordering::Less => None,
                std::cmp::Ordering::Equal => Some(line),
                std::cmp::Ordering::Greater => Some(0),
            },
            _ => Some(0),
        }
    }
}

fn number(s: &str) -> Option<u64> {
    (s.len() <= MAX_CURSOR_DIGITS && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_reads_back_as_the_place_it_was_written_for() {
        for place in [
            Place::Trial(0),
            Place::Trial(7),
            Place::Line(0, 1, 12),
            Place::Line(3, 65, 1),
        ] {
            assert_eq!(Place::parse(Some(&place.cursor())).unwrap(), Some(place));
        }
        for bad in [
            "",
            "-",
            "1-",
            "1-0",
            "1-66-0",
            "+1",
            "1-0-1-1",
            "99999999999999999999",
        ] {
            assert!(Place::parse(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_place_within_a_trial_reads_that_trial_again_from_its_line() {
        let place = Place::Line(3, 1, 12);
        assert_eq!(place.trials_done(), Some(2));
        assert_eq!(place.lines_done(3, 0), None);
        assert_eq!(place.lines_done(3, 1), Some(12));
        assert_eq!(place.lines_done(4, 0), Some(0));
        assert_eq!(Place::Line(0, 0, 0).trials_done(), None);
        assert_eq!(Place::Line(0, 0, 4).lines_done(0, 1), Some(0));
    }
}
