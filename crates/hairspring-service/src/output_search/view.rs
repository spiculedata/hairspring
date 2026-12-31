//! What an output search answers. Text from the program under test is only ever under `guest`.
use hairspring_engine::output_record::Gap;
use serde::Serialize;

/// What the run is, so that an answer about its stored trials is not read as one about all it ran.
#[derive(Debug, Clone, Serialize)]
pub struct OutputRun {
    pub state: &'static str,
    /// False while more trials can still arrive.
    pub finished: bool,
    /// Trials the run says it ran, and those it has a stored row for. Only stored ones can be searched.
    pub trials_run: u64,
    pub trials_stored: u64,
}

/// What this page read. Add the pages up for the whole search: a trial counts once, on the page that starts it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OutputRead {
    /// Trials the filters let through. The five counts below add up to it.
    pub trials: u64,
    /// All of the output that was asked for was there.
    pub searched: u64,
    /// Some output was there, and some was cut or missing.
    pub searched_in_part: u64,
    pub not_kept: u64,
    pub over_allowance: u64,
    pub unreadable: u64,
}

impl OutputRead {
    pub(super) fn count(&mut self, gap: Option<Gap>) {
        self.trials += 1;
        *match gap {
            None => &mut self.searched,
            Some(Gap::Cut | Gap::StreamMissing | Gap::Lost) => &mut self.searched_in_part,
            Some(Gap::NotKept) => &mut self.not_kept,
            Some(Gap::OverAllowance) => &mut self.over_allowance,
            Some(Gap::Unreadable) => &mut self.unreadable,
        } += 1;
    }

    /// This page and another together.
    pub fn plus(&self, other: &OutputRead) -> OutputRead {
        OutputRead {
            trials: self.trials + other.trials,
            searched: self.searched + other.searched,
            searched_in_part: self.searched_in_part + other.searched_in_part,
            not_kept: self.not_kept + other.not_kept,
            over_allowance: self.over_allowance + other.over_allowance,
            unreadable: self.unreadable + other.unreadable,
        }
    }
}

/// A line near a hit. A time can join it when a backend records one.
#[derive(Debug, Clone, Serialize)]
pub struct OutputContextLine {
    pub line: u64,
    pub text: String,
    /// Only the start of the line is here.
    pub cut: bool,
}

/// The matching line in three pieces. Control and reordering characters are spelled out, as in `\u{1B}`.
#[derive(Debug, Clone, Serialize)]
pub struct OutputHitText {
    /// The name of the service that printed the line, when it is not the program under test or the test service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub before: String,
    pub matched: String,
    pub after: String,
    /// The line goes on to the left of `before`, or to the right of `after`.
    pub before_cut: bool,
    pub after_cut: bool,
    pub context_before: Vec<OutputContextLine>,
    pub context_after: Vec<OutputContextLine>,
}

/// One line that has the text.
#[derive(Debug, Clone, Serialize)]
pub struct OutputHit {
    pub seq: u64,
    /// A decimal string: a seed can exceed 2^53.
    pub seed: String,
    pub verdict: &'static str,
    pub class: &'static str,
    /// `failed`, `passed` or `other`.
    pub group: &'static str,
    /// The number of the service that printed it, from 1 in the record's order; its name is in `guest`. Left out for the
    /// program under test, or the test service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<usize>,
    pub stream: &'static str,
    /// The line's number in the kept output of its stream, from 1.
    pub line: u64,
    /// How often the line has the text; the first is shown.
    pub matches: u32,
    /// The page of the web UI that shows the trial's output at this line.
    pub path: String,
    pub guest: OutputHitText,
}

impl OutputHitText {
    /// How much text this is, to bound an answer.
    pub(super) fn bytes(&self) -> usize {
        let around = self.context_before.iter().chain(&self.context_after);
        self.service.as_ref().map_or(0, String::len)
            + self.before.len()
            + self.matched.len()
            + self.after.len()
            + around.map(|c| c.text.len()).sum::<usize>()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OutputHitsPage {
    pub run_id: String,
    pub run: OutputRun,
    pub hits: Vec<OutputHit>,
    pub next_cursor: Option<String>,
    /// Why the page ends before the run does: `page`, `bytes`, `time` or `trials`. `None` at the end of the run.
    pub stopped: Option<&'static str>,
    pub read: OutputRead,
    pub guest_note: &'static str,
}

/// The untrusted part of an [`OutputPlace`].
#[derive(Debug, Clone, Serialize)]
pub struct OutputPlaceText {
    pub service: String,
}

/// Where a trial's output first has the text.
#[derive(Debug, Clone, Serialize)]
pub struct OutputPlace {
    /// As in an [`OutputHit`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guest: Option<OutputPlaceText>,
    pub stream: &'static str,
    pub line: u64,
    pub path: String,
}

/// Whether one trial has the text.
#[derive(Debug, Clone, Serialize)]
pub struct OutputTrial {
    pub seq: u64,
    pub seed: String,
    pub verdict: &'static str,
    pub class: &'static str,
    pub group: &'static str,
    /// `present`, `absent` (all of its output was read) or `unknown`.
    pub text: &'static str,
    /// Why it is `unknown`: `not_kept`, `over_allowance`, `unreadable`, `stream_missing`, `cut` or `lost`.
    pub why: Option<&'static str>,
    /// Lines that have the text, in the output that was kept.
    pub lines: u64,
    pub first: Option<OutputPlace>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OutputSeedsPage {
    pub run_id: String,
    pub run: OutputRun,
    pub trials: Vec<OutputTrial>,
    pub next_cursor: Option<String>,
    pub stopped: Option<&'static str>,
    pub read: OutputRead,
}
