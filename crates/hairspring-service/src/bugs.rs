//! A run's failures put together by what failed. Experimental.
//!
//! It reads the rows and the output a run has stored so far, so it works for every backend and while the run goes on, as far
//! as rows are stored by then. It changes nothing: no verdict, no stored failure.
//!
//! What it can tell depends on what was kept. Most passing trials keep no output, and some backends keep none at all, so the
//! answer always says how many outputs were read. A line called new is one that no passing trial **that was read** printed.
use crate::scan::{failing_indexes, Flow};
use crate::view::GUEST_NOTE;
use crate::{Result, Service};
use hairspring_engine::triage::{group, printable, FailedTrial, Group, PassingLines, Sign};
use hairspring_props::TrialDigest;
use hairspring_store::{TrialRecord, TrialVerdict};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Most seeds a group names. Its count is always whole.
pub const MAX_GROUP_SEEDS: usize = 10;

/// How much stored output one answer may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BugLimits {
    pub passing_bytes: u64,
    pub failing_bytes: u64,
}

impl Default for BugLimits {
    fn default() -> Self {
        const EACH: u64 = 32 * 1024 * 1024;
        BugLimits {
            passing_bytes: EACH,
            failing_bytes: EACH,
        }
    }
}

/// Trials of one kind, and how much of what they printed could be looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OutputsRead {
    pub trials: u64,
    pub outputs_read: u64,
    /// Of `outputs_read`, those with a part missing.
    pub outputs_cut: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BugLine {
    pub text: String,
    /// Trials of the group that printed it, whatever its numbers.
    pub trials: u64,
    pub looks_like_error: bool,
}

/// What the program under test said, as one line each.
#[derive(Debug, Clone, Serialize)]
pub struct GuestBug {
    /// What the trials have in common.
    pub failed: Vec<String>,
    /// The reason of the first of them.
    pub example: String,
    pub new_lines: Vec<BugLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BugGroup {
    pub trials: u64,
    pub first_seq: u64,
    /// The first seeds, as decimal strings, at most [`MAX_GROUP_SEEDS`].
    pub seeds: Vec<String>,
    pub outputs_read: u64,
    pub guest: GuestBug,
}

/// The failures of a run by what failed.
#[derive(Debug, Clone, Serialize)]
pub struct RunBugs {
    pub run_id: String,
    pub target: String,
    pub state: &'static str,
    pub finished: bool,
    /// Trial rows looked at.
    pub trials: u64,
    /// Trials that neither passed nor failed. They are in no group.
    pub no_answer: u64,
    pub passing: OutputsRead,
    pub failing: OutputsRead,
    /// False when a limit was reached: some rows or outputs were not looked at.
    pub whole: bool,
    pub groups: Vec<BugGroup>,
    pub guest_note: &'static str,
}

/// Longest line of output in an answer, in characters.
const MAX_LINE_CHARS: usize = 300;
/// The streams of a kept output, in the order they are read. The records give no order between the two.
const STREAMS: [(&str, &str); 2] = [
    ("stdout", "stdout_omitted_bytes"),
    ("stderr", "stderr_omitted_bytes"),
];
/// The end a worker keeps of a stream, in bytes, and how often it halves that to make a record fit. The start of a longer
/// stream is then missing and only its length shows it.
const KEPT_END_BYTES: usize = 64 * 1024;
const KEPT_END_HALVINGS: u32 = 6;
/// A cut is made between characters, so what is left can be this much shorter.
const BOUNDARY_SLACK: usize = 3;

/// The output of one trial.
struct Output {
    /// Each stream's text, with whether its start is missing.
    streams: Vec<(String, bool)>,
    cut: bool,
}

fn start_is_missing(len: usize) -> bool {
    (0..=KEPT_END_HALVINGS)
        .map(|n| KEPT_END_BYTES >> n)
        .any(|kept| (kept - BOUNDARY_SLACK..=kept).contains(&len))
}

/// The note a bounded capture leaves where it dropped the middle of a stream.
fn is_omission_note(line: &str) -> bool {
    line.starts_with("[... ") && line.ends_with(" bytes omitted ...]")
}

impl Output {
    /// `None` for bytes that are not a record of output.
    fn read(bytes: &[u8]) -> Option<Output> {
        let record: Value = serde_json::from_slice(bytes).ok()?;
        record.as_object()?;
        let mut out = Output {
            streams: Vec::new(),
            cut: false,
        };
        for (name, omitted) in STREAMS {
            let Some(text) = record.get(name).and_then(Value::as_str) else {
                out.cut = true;
                continue;
            };
            let no_start = start_is_missing(text.len());
            out.cut |= no_start || record.get(omitted).is_some_and(|n| n.as_u64() != Some(0));
            out.streams.push((text.to_owned(), no_start));
        }
        Some(out)
    }

    fn lines(&self) -> impl Iterator<Item = &str> {
        self.streams.iter().flat_map(|(text, _)| text.lines())
    }

    /// The lines that are known to be whole: half a line would look like one that nobody else printed.
    fn whole_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (text, no_start) in &self.streams {
            let lines: Vec<&str> = text.lines().collect();
            let notes: Vec<usize> = (0..lines.len())
                .filter(|i| is_omission_note(lines[*i]))
                .collect();
            let whole =
                |i: usize| (i > 0 || !no_start) && notes.iter().all(|note| note.abs_diff(i) > 1);
            out.extend(
                (0..lines.len())
                    .filter(|i| whole(*i))
                    .map(|i| lines[i].to_owned()),
            );
        }
        out
    }
}

/// Reads stored output up to a number of bytes.
struct Reader<'a> {
    svc: &'a Service,
    left: u64,
    count: OutputsRead,
    skipped: bool,
}

impl<'a> Reader<'a> {
    fn new(svc: &'a Service, bytes: u64) -> Reader<'a> {
        Reader {
            svc,
            left: bytes,
            count: OutputsRead::default(),
            skipped: false,
        }
    }

    /// Counts a trial and reads what it kept. `None` when it kept nothing, or the limit was reached.
    fn trial(&mut self, t: &TrialRecord) -> Result<Option<Output>> {
        self.count.trials += 1;
        let Some(hash) = t.output_ref.as_deref() else {
            return Ok(None);
        };
        if self.left == 0 {
            self.skipped = true;
            return Ok(None);
        }
        let Some(bytes) = self.svc.store.get_blob(hash)? else {
            return Ok(None);
        };
        self.left = self.left.saturating_sub(bytes.len() as u64);
        let output = Output::read(&bytes);
        if let Some(o) = &output {
            self.count.outputs_read += 1;
            self.count.outputs_cut += u64::from(o.cut);
        }
        Ok(output)
    }
}

/// A guest's text as one printable line of bounded length.
fn shown(text: &str) -> String {
    printable(text).chars().take(MAX_LINE_CHARS).collect()
}

fn sign_text(sign: &Sign) -> String {
    match sign {
        Sign::Property(id) => format!("property {}", shown(id)),
        Sign::Reason(reason) => shown(reason),
        Sign::ExitWithLine { reason, line } => format!("{}: {}", shown(reason), shown(line)),
    }
}

fn view(g: Group, failed: &[FailedTrial]) -> BugGroup {
    let first = &failed[g.members[0]];
    BugGroup {
        trials: g.members.len() as u64,
        first_seq: first.seq,
        seeds: g
            .members
            .iter()
            .take(MAX_GROUP_SEEDS)
            .map(|i| failed[*i].seed.to_string())
            .collect(),
        outputs_read: g.outputs_read,
        guest: GuestBug {
            failed: g.signs.iter().map(sign_text).collect(),
            example: shown(&first.reason),
            new_lines: g
                .new_lines
                .into_iter()
                .map(|l| BugLine {
                    text: shown(&l.example),
                    trials: l.trials,
                    looks_like_error: l.looks_like_error,
                })
                .collect(),
        },
    }
}

impl Service {
    /// The failures a run has stored so far, by what failed. `None` for an unknown run.
    pub fn run_bugs(&self, run_id: &str, limits: BugLimits) -> Result<Option<RunBugs>> {
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let mut passing = Reader::new(self, limits.passing_bytes);
        let mut failing = Reader::new(self, limits.failing_bytes);
        let mut printed = PassingLines::default();
        let mut failed: Vec<FailedTrial> = Vec::new();
        let (mut trials, mut no_answer) = (0, 0);
        let mut failed_idx: Vec<Vec<u32>> = Vec::new();
        let end = self.scan_trials(run_id, None, |t| {
            trials += 1;
            match t.verdict {
                TrialVerdict::Pass => {
                    if let Some(output) = passing.trial(t)? {
                        printed.add_trial(output.lines());
                    }
                }
                TrialVerdict::Violation => {
                    let lines = failing.trial(t)?.map(|o| o.whole_lines());
                    failed.push(FailedTrial {
                        seq: t.seq,
                        seed: t.seed,
                        properties: Vec::new(),
                        reason: t.reason.clone(),
                        lines,
                    });
                    // A digest that cannot be read names no property, and the trial's reason then decides.
                    let digest = TrialDigest::decode(&t.digest);
                    failed_idx.push(digest.map_or_else(|_| Vec::new(), |d| failing_indexes(&d)));
                }
                _ => no_answer += 1,
            }
            Ok(Flow::Continue)
        })?;
        // The catalog grows while a run goes on, so it is read after the rows that refer to it.
        let names: BTreeMap<u32, String> = self
            .store
            .get_catalog(run_id)?
            .into_iter()
            .map(|c| (c.idx, c.prop_id))
            .collect();
        for (trial, idx) in failed.iter_mut().zip(&failed_idx) {
            trial.properties = idx.iter().filter_map(|i| names.get(i).cloned()).collect();
        }
        let groups = group(&failed, &printed)
            .into_iter()
            .map(|g| view(g, &failed))
            .collect();
        Ok(Some(RunBugs {
            run_id: run.id,
            target: run.target,
            state: run.state.as_str(),
            finished: run.state.is_terminal(),
            trials,
            no_answer,
            whole: end.exhausted && !passing.skipped && !failing.skipped && !printed.is_full(),
            passing: passing.count,
            failing: failing.count,
            groups,
            guest_note: GUEST_NOTE,
        }))
    }
}
