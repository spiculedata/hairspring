//! Searching what a run's trials wrote: the lines that have a text, and which seeds have it and which do not.
//!
//! What is searched is the output the store kept, which is often not all of it: most passing trials keep none, a long
//! stream loses its middle or its beginning, and some backends keep nothing. So an answer always says how many trials
//! were read whole, in part and not at all, and a trial is only said to lack the text when all of its output was read.
//!
//! Every request is bounded: in trials, in bytes of output read, in time, and in the size of its answer. One that stops
//! early hands back a cursor and says why. Lines come in a fixed order: by trial in judging order, then standard output
//! before standard error, then by line number; in a guest with several services the test service comes first, then the
//! others in the record's order. Within a stream that is the order the lines were recorded in; between
//! the two streams, and between threads or processes that share one, the records give no order and none is claimed.
mod query;
mod text;
mod view;

pub use query::{OutputQuery, DEFAULT_CONTEXT_LINES, MAX_CONTEXT_LINES, MAX_NEEDLE_CHARS};
pub use view::{
    OutputContextLine, OutputHit, OutputHitText, OutputHitsPage, OutputPlace, OutputPlaceText,
    OutputRead, OutputRun, OutputSeedsPage, OutputTrial,
};

use crate::output_reader::Fetched;
use crate::query::{page_size, parse_cursor};
use crate::scan::{Flow, ScanEnd};
use crate::trial_class::TrialClass;
use crate::view::GUEST_NOTE;
use crate::{Result, Service};
use hairspring_engine::output_record::{OutputRecord, ServiceId, Stream};
use hairspring_store::{RunRecord, TrialOutputRow};
use query::{Place, Search};
use std::time::{Duration, Instant};
use text::{head, tail, visible, Match, CONTEXT_CHARS, SIDE_CHARS};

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

/// Longest name of a service in an answer, in characters.
const MAX_SERVICE_CHARS: usize = 128;

/// The page of the web UI that shows a line. A service is named by its number: its name is not to be trusted in a link.
fn line_path(run_id: &str, seq: u64, stream: &Stream, line: u64) -> String {
    let name = stream.name;
    let path = format!("/runs/{run_id}/trials/{seq}?stream={name}&line={line}");
    match &stream.service {
        None => path,
        Some(service) => format!("{path}&service={}", service.number),
    }
}

fn service_number(stream: &Stream) -> Option<usize> {
    stream.service.as_ref().map(|s| s.number)
}

fn service_name(service: &ServiceId) -> String {
    head(&service.name, MAX_SERVICE_CHARS).text
}

fn context_line(all: &[&str], index: usize) -> OutputContextLine {
    let piece = head(all[index], CONTEXT_CHARS);
    OutputContextLine {
        line: index as u64 + 1,
        text: piece.text,
        cut: piece.cut,
    }
}

fn hit_text(
    stream: &Stream,
    all: &[&str],
    index: usize,
    m: Match,
    context: usize,
) -> OutputHitText {
    let line = all[index];
    let before = tail(&line[..m.start], SIDE_CHARS);
    let after = head(&line[m.end..], SIDE_CHARS);
    let last = all.len().min(index + 1 + context);
    OutputHitText {
        service: stream.service.as_ref().map(service_name),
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
    fn add(&mut self, row: &TrialOutputRow, record: &OutputRecord) -> bool {
        for stream in &record.streams {
            let position = stream.position();
            let done = match self.from {
                Some(place) => place.lines_done(row.seq, position),
                None => Some(0),
            };
            let Some(done) = done else { continue };
            let all = stream.lines();
            for index in usize::try_from(done).unwrap_or(usize::MAX)..all.len() {
                if stream.is_note(&all, index) {
                    continue;
                }
                let Some(m) = self.search.needle.find(all[index]) else {
                    continue;
                };
                if self.is_full() {
                    return false;
                }
                let guest = hit_text(stream, &all, index, m, self.search.context);
                self.text_bytes += guest.bytes();
                self.push(row, stream, index as u64 + 1, m.count, guest);
                self.at = Some(Place::Line(row.seq, position, index as u64 + 1));
            }
        }
        true
    }

    fn push(
        &mut self,
        row: &TrialOutputRow,
        stream: &Stream,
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
            service: service_number(stream),
            stream: stream.name,
            line,
            matches,
            path: line_path(self.run_id, row.seq, stream, line),
            guest,
        });
    }
}

fn judge(run_id: &str, row: &TrialOutputRow, fetched: &Fetched, s: &Search) -> OutputTrial {
    let (mut count, mut first) = (0, None);
    for stream in fetched.output.iter().flat_map(|r| &r.streams) {
        let all = stream.lines();
        for (index, line) in all.iter().enumerate() {
            if !stream.is_note(&all, index) && s.needle.find(line).is_some() {
                count += 1;
                first.get_or_insert((stream, index as u64 + 1));
            }
        }
    }
    let gap = fetched.gap();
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
            service: service_number(stream),
            stream: stream.name,
            line,
            guest: stream.service.as_ref().map(|s| OutputPlaceText {
                service: service_name(s),
            }),
            path: line_path(run_id, row.seq, stream, line),
        }),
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

    /// The streams of a trial that are to be searched, counted against the limits.
    fn searched_output(
        &self,
        row: &TrialOutputRow,
        search: &Search,
        meter: &mut Meter,
    ) -> Result<Fetched> {
        let fetched = self.kept_output(row.output_ref.as_deref(), row.kept, &search.streams)?;
        if let Some(bytes) = fetched.bytes {
            meter.records += 1;
            meter.bytes += bytes;
        }
        Ok(fetched)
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
            let fetched = self.searched_output(row, &search, &mut meter)?;
            if !from.is_some_and(|p| p.is_within(row.seq)) {
                read.count(fetched.gap());
                page.at = Some(Place::Line(row.seq, 0, 0));
            }
            if fetched.output.as_ref().is_ok_and(|r| !page.add(row, r)) {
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
                let fetched = self.searched_output(row, &search, &mut meter)?;
                read.count(fetched.gap());
                trials.push(judge(run_id, row, &fetched, &search));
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
