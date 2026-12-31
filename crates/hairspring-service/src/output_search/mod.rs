//! Searching what a run's trials wrote: the lines that have a text, and which seeds have it and which do not.
//!
//! What is searched is the output the store kept, which is often not all of it: most passing trials keep none, a long
//! stream loses its middle or its beginning, and some backends keep nothing. So an answer always says how many trials
//! were read whole, in part and not at all, and a trial is only said to lack the text when all of its output was read.
//!
//! Every request is bounded: in trials, in bytes of output read, in time, and in the size of its answer. One that stops
//! early hands back a cursor and says why. Lines come in a fixed order: by trial in judging order, then standard output
//! before standard error, then by line number. Within a stream that is the order the lines were recorded in; between
//! the two streams, and between threads or processes that share one, the records give no order and none is claimed.
mod kept;
mod query;
mod text;
mod view;

pub use query::{OutputQuery, DEFAULT_CONTEXT_LINES, MAX_CONTEXT_LINES, MAX_NEEDLE_CHARS};
pub use view::{
    OutputContextLine, OutputHit, OutputHitText, OutputHitsPage, OutputPlace, OutputRead,
    OutputRun, OutputSeedsPage, OutputTrial,
};

use crate::output_view::STREAMS;
use crate::query::{page_size, parse_cursor};
use crate::scan::{Flow, ScanEnd};
use crate::trial_class::TrialClass;
use crate::view::GUEST_NOTE;
use crate::{Result, Service};
use hairspring_store::{RunRecord, TrialOutputRow};
use kept::{Gap, Kept};
use query::{Place, Search};
use std::time::{Duration, Instant};
use text::{head, lines, tail, visible, Match, CONTEXT_CHARS, SIDE_CHARS};

/// Hits in one page when a caller gives no limit, and at most.
pub const DEFAULT_OUTPUT_HITS: u32 = 50;
pub const MAX_OUTPUT_HITS: u32 = 200;
/// Trials in one page of the list of seeds when a caller gives no limit, and at most.
pub const DEFAULT_OUTPUT_TRIALS: u32 = 500;
pub const MAX_OUTPUT_TRIALS: u32 = 2000;
/// A page of hits ends once its guest text takes this many bytes, whatever its limit is.
const MAX_ANSWER_TEXT: usize = 256 * 1024;

/// How much one request may read before it hands back a cursor. The first trial with output is always read, so a
/// search that goes on from its cursor always ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputLimits {
    /// Bytes of stored output records.
    pub bytes: u64,
    pub time: Duration,
}

impl Default for OutputLimits {
    fn default() -> Self {
        OutputLimits {
            bytes: 64 * 1024 * 1024,
            time: Duration::from_secs(2),
        }
    }
}

/// Counts what a request has read against its limits.
struct Meter {
    limits: OutputLimits,
    started: Instant,
    bytes: u64,
    records: u64,
}

impl Meter {
    fn new(limits: OutputLimits) -> Meter {
        Meter {
            limits,
            started: Instant::now(),
            bytes: 0,
            records: 0,
        }
    }

    /// The limit that has been reached, once something has been read.
    fn reached(&self) -> Option<&'static str> {
        if self.records == 0 {
            None
        } else if self.bytes >= self.limits.bytes {
            Some("bytes")
        } else if self.started.elapsed() >= self.limits.time {
            Some("time")
        } else {
            None
        }
    }
}

fn line_path(run_id: &str, seq: u64, stream: &str, line: u64) -> String {
    format!("/runs/{run_id}/trials/{seq}?stream={stream}&line={line}")
}

fn context_line(all: &[&str], index: usize) -> OutputContextLine {
    let piece = head(all[index], CONTEXT_CHARS);
    OutputContextLine {
        line: index as u64 + 1,
        text: piece.text,
        cut: piece.cut,
    }
}

fn hit_text(all: &[&str], index: usize, m: Match, context: usize) -> OutputHitText {
    let line = all[index];
    let before = tail(&line[..m.start], SIDE_CHARS);
    let after = head(&line[m.end..], SIDE_CHARS);
    let last = all.len().min(index + 1 + context);
    OutputHitText {
        before: before.text,
        matched: visible(&line[m.start..m.end]),
        after: after.text,
        before_cut: before.cut,
        after_cut: after.cut,
        context_before: (index.saturating_sub(context)..index)
            .map(|i| context_line(all, i))
            .collect(),
        context_after: (index + 1..last).map(|i| context_line(all, i)).collect(),
    }
}

/// A page of hits as it fills up.
struct Hits<'a> {
    run_id: &'a str,
    search: &'a Search,
    limit: usize,
    /// Where this page starts, and how far it has got.
    from: Option<Place>,
    at: Option<Place>,
    rows: Vec<OutputHit>,
    text_bytes: usize,
}

impl Hits<'_> {
    fn is_full(&self) -> bool {
        self.rows.len() >= self.limit || self.text_bytes >= MAX_ANSWER_TEXT
    }

    /// Adds the matching lines of a trial. False when the page filled up before the trial's end.
    fn add(&mut self, row: &TrialOutputRow, record: &Kept) -> bool {
        for stream in &record.streams {
            let position = STREAMS.iter().position(|s| *s == stream.name).unwrap_or(0);
            let done = match self.from {
                Some(place) => place.lines_done(row.seq, position),
                None => Some(0),
            };
            let Some(done) = done else { continue };
            let all = lines(&stream.text);
            for index in usize::try_from(done).unwrap_or(usize::MAX)..all.len() {
                let Some(m) = self.search.needle.find(all[index]) else {
                    continue;
                };
                if self.is_full() {
                    return false;
                }
                let guest = hit_text(&all, index, m, self.search.context);
                self.text_bytes += guest.bytes();
                self.push(row, stream.name, index as u64 + 1, m.count, guest);
                self.at = Some(Place::Line(row.seq, position, index as u64 + 1));
            }
        }
        true
    }

    fn push(
        &mut self,
        row: &TrialOutputRow,
        stream: &'static str,
        line: u64,
        matches: u32,
        guest: OutputHitText,
    ) {
        let class = TrialClass::of_output(row);
        self.rows.push(OutputHit {
            seq: row.seq,
            seed: row.seed.to_string(),
            verdict: row.verdict.as_str(),
            class: class.as_str(),
            group: class.group(),
            stream,
            line,
            matches,
            path: line_path(self.run_id, row.seq, stream, line),
            guest,
        });
    }
}

fn judge(
    run_id: &str,
    row: &TrialOutputRow,
    record: &std::result::Result<Kept, Gap>,
    s: &Search,
) -> OutputTrial {
    let (mut count, mut first) = (0, None);
    for stream in record.iter().flat_map(|k| &k.streams) {
        for (index, line) in lines(&stream.text).into_iter().enumerate() {
            if s.needle.find(line).is_some() {
                count += 1;
                first.get_or_insert((stream.name, index as u64 + 1));
            }
        }
    }
    let gap = gap_of(record);
    let class = TrialClass::of_output(row);
    let (text, why) = match (count, gap) {
        (0, None) => ("absent", None),
        (0, Some(gap)) => ("unknown", Some(gap.as_str())),
        _ => ("present", None),
    };
    OutputTrial {
        seq: row.seq,
        seed: row.seed.to_string(),
        verdict: row.verdict.as_str(),
        class: class.as_str(),
        group: class.group(),
        text,
        why,
        lines: count,
        first: first.map(|(stream, line)| OutputPlace {
            stream,
            line,
            path: line_path(run_id, row.seq, stream, line),
        }),
    }
}

fn gap_of(record: &std::result::Result<Kept, Gap>) -> Option<Gap> {
    match record {
        Ok(kept) => kept.gap,
        Err(gap) => Some(*gap),
    }
}

/// Why a walk that nothing stopped ended before the run did.
fn walk_stop(end: &ScanEnd) -> Option<&'static str> {
    (!end.exhausted).then_some("trials")
}

impl Service {
    fn output_run(&self, run: &RunRecord) -> Result<OutputRun> {
        Ok(OutputRun {
            state: run.state.as_str(),
            finished: run.state.is_terminal(),
            trials_run: run.trials,
            trials_stored: self.store.count_trials(&run.id)?,
        })
    }

    /// The streams of a trial that are to be searched. The record is looked up by the reference its row holds, never by
    /// anything a caller sent.
    fn output_record(
        &self,
        row: &TrialOutputRow,
        search: &Search,
        meter: &mut Meter,
    ) -> Result<std::result::Result<Kept, Gap>> {
        let Some(hash) = row.output_ref.as_deref() else {
            return Ok(Err(kept::no_record(row.kept)));
        };
        let Some(bytes) = self.store.get_blob(hash)? else {
            return Ok(Err(Gap::Unreadable));
        };
        meter.records += 1;
        meter.bytes += bytes.len() as u64;
        Ok(kept::read(&bytes, &search.streams).ok_or(Gap::Unreadable))
    }

    /// One page of the lines of a run's kept output that have a text. `None` for an unknown run.
    pub fn output_hits(&self, run_id: &str, q: &OutputQuery) -> Result<Option<OutputHitsPage>> {
        let search = Search::parse(q)?;
        let from = Place::parse(q.cursor.as_deref())?;
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let run = self.output_run(&run)?;
        let mut page = Hits {
            run_id,
            search: &search,
            limit: page_size(q.limit, DEFAULT_OUTPUT_HITS, MAX_OUTPUT_HITS),
            from,
            at: from,
            rows: Vec::new(),
            text_bytes: 0,
        };
        let mut meter = Meter::new(self.cfg.output_search);
        let mut read = OutputRead::default();
        let mut stopped = None;
        let after = from.and_then(Place::trials_done);
        let end = self.scan_output_rows(run_id, after, |row| {
            if !search.wants(row) {
                page.at = Some(Place::Trial(row.seq));
                return Ok(Flow::Continue);
            }
            stopped = meter.reached();
            if stopped.is_some() {
                return Ok(Flow::Stop);
            }
            let record = self.output_record(row, &search, &mut meter)?;
            if !from.is_some_and(|p| p.is_within(row.seq)) {
                read.count(gap_of(&record));
                page.at = Some(Place::Line(row.seq, 0, 0));
            }
            if record.as_ref().is_ok_and(|kept| !page.add(row, kept)) {
                stopped = Some("page");
                return Ok(Flow::Stop);
            }
            page.at = Some(Place::Trial(row.seq));
            Ok(Flow::Continue)
        })?;
        let stopped = stopped.or_else(|| walk_stop(&end));
        Ok(Some(OutputHitsPage {
            run_id: run_id.to_owned(),
            run,
            next_cursor: stopped.and(page.at).map(Place::cursor),
            stopped,
            read,
            hits: page.rows,
            guest_note: GUEST_NOTE,
        }))
    }

    /// One page of a run's trials, each with whether its kept output has a text. `None` for an unknown run.
    pub fn output_seeds(&self, run_id: &str, q: &OutputQuery) -> Result<Option<OutputSeedsPage>> {
        let search = Search::parse(q)?;
        let mut at = parse_cursor(q.cursor.as_deref())?;
        let limit = page_size(q.limit, DEFAULT_OUTPUT_TRIALS, MAX_OUTPUT_TRIALS);
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let run = self.output_run(&run)?;
        let mut meter = Meter::new(self.cfg.output_search);
        let mut read = OutputRead::default();
        let mut trials: Vec<OutputTrial> = Vec::new();
        let mut stopped = None;
        let end = self.scan_output_rows(run_id, at, |row| {
            if search.wants(row) {
                stopped = if trials.len() == limit {
                    Some("page")
                } else {
                    meter.reached()
                };
                if stopped.is_some() {
                    return Ok(Flow::Stop);
                }
                let record = self.output_record(row, &search, &mut meter)?;
                read.count(gap_of(&record));
                trials.push(judge(run_id, row, &record, &search));
            }
            at = Some(row.seq);
            Ok(Flow::Continue)
        })?;
        let stopped = stopped.or_else(|| walk_stop(&end));
        Ok(Some(OutputSeedsPage {
            run_id: run_id.to_owned(),
            run,
            trials,
            next_cursor: stopped.and(at).map(|seq| seq.to_string()),
            stopped,
            read,
        }))
    }
}
