//! Putting failures together while trials come in, over one run or several that follow each other.
use super::again::Again;
use super::output::{lines, may_have_held_any_line, whole_lines};
use super::seeds::SeedRanges;
use super::view::{group as view, names};
use super::{BugGroup, BugLimits, OutputsRead};
use crate::scan::{failing_indexes, Flow};
use crate::{Result, Service};
use hairspring_engine::output_record::{Gap, OutputRecord, STREAMS};
use hairspring_engine::triage::{
    exits, group, ways, ExitPrinted, FailedTrial, FailingLines, PassingLines, Printed, Way,
};
use hairspring_props::TrialDigest;
use hairspring_store::{TrialRecord, TrialVerdict};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

/// Most failed properties that are held, over all failing trials.
const MAX_FAILED_PROPERTIES: usize = 1_000_000;

/// Reads the stored output of trials of one kind, up to a number of bytes.
struct Reader {
    left: u64,
    count: OutputsRead,
}

impl Reader {
    fn new(bytes: u64) -> Reader {
        Reader {
            left: bytes,
            count: OutputsRead::default(),
        }
    }

    /// Counts a trial and reads what it kept. `None` when there is nothing to read, and the count then says why.
    fn trial(&mut self, svc: &Service, t: &TrialRecord) -> Result<Option<OutputRecord>> {
        self.count.trials += 1;
        if self.left == 0 && t.output_ref.is_some() {
            self.count.not_read += 1;
            return Ok(None);
        }
        let fetched = svc.kept_output(t.output_ref.as_deref(), t.kept, &STREAMS)?;
        self.left = self.left.saturating_sub(fetched.bytes.unwrap_or(0));
        match &fetched.output {
            Ok(record) => {
                self.count.outputs_read += 1;
                self.count.outputs_cut += u64::from(record.gap.is_some());
                self.count.outputs_incomplete += u64::from(may_have_held_any_line(record));
            }
            Err(Gap::OverAllowance) => self.count.over_allowance += 1,
            Err(Gap::NotKept) => self.count.not_kept += 1,
            Err(_) => self.count.unreadable += 1,
        }
        Ok(fetched.output.ok())
    }
}

/// Whether a trial says how its seed ends. A pass whose events were lost, or never came, does not.
pub(super) fn has_answer(verdict: TrialVerdict, degraded: bool, report_missing: bool) -> bool {
    match verdict {
        TrialVerdict::Violation => true,
        TrialVerdict::Pass => !degraded && !report_missing,
        _ => false,
    }
}

/// Whether a property may have failed in a trial that says it passed, or failed for something else.
pub(super) fn lost_report(verdict: TrialVerdict, degraded: bool, report_missing: bool) -> bool {
    let judged = matches!(verdict, TrialVerdict::Pass | TrialVerdict::Violation);
    judged && (degraded || report_missing)
}

/// Where the watch is in the run it follows.
#[derive(Default)]
struct Place {
    run_id: String,
    last_seq: Option<u64>,
    /// Trials of the runs before this one, so that trial numbers go on rising.
    before: u64,
    /// The scan reached the end of what the run has stored.
    at_end: bool,
    /// The highest seed with a row that its run's own limit did not cut short.
    last_seed: Option<u64>,
}

/// The failures of one or more runs, grouped as they come in. Each stored trial is read once.
pub struct BugWatch {
    limits: BugLimits,
    passing: Reader,
    failing: Reader,
    passed: PassingLines,
    printed: FailingLines,
    failed: Vec<FailedTrial>,
    properties: usize,
    no_answer: u64,
    cut: u64,
    ran: SeedRanges,
    answered: SeedRanges,
    failed_seeds: SeedRanges,
    /// Trials that gave an answer.
    answers: u64,
    reports_lost: bool,
    place: Place,
    /// How many of `failed` were looked at by [`BugWatch::new_ways`].
    looked_at: usize,
}

impl BugWatch {
    pub fn new(limits: BugLimits) -> BugWatch {
        BugWatch {
            limits,
            passing: Reader::new(limits.passing_bytes),
            failing: Reader::new(limits.failing_bytes),
            passed: PassingLines::default(),
            printed: FailingLines::default(),
            failed: Vec::new(),
            properties: 0,
            no_answer: 0,
            cut: 0,
            ran: SeedRanges::default(),
            answered: SeedRanges::default(),
            failed_seeds: SeedRanges::default(),
            answers: 0,
            reports_lost: false,
            place: Place::default(),
            looked_at: 0,
        }
    }

    /// Reads the trials the run has stored since the last call. Another run than the last time is read from its start.
    pub fn follow(&mut self, svc: &Service, run_id: &str) -> Result<()> {
        if self.place.run_id != run_id {
            self.place = Place {
                run_id: run_id.to_owned(),
                before: self.trials(),
                ..Place::default()
            };
        }
        let began = Instant::now();
        let first_new = self.failed.len();
        let mut failed_idx: Vec<Vec<u32>> = Vec::new();
        let after = self.place.last_seq;
        let end = svc.scan_trials(run_id, after, |t| {
            if t.verdict != TrialVerdict::Cut {
                self.place.last_seed = self.place.last_seed.max(Some(t.seed));
                self.ran.add(t.seed);
            }
            if has_answer(t.verdict, t.degraded, t.report_missing) {
                self.answered.add(t.seed);
                self.answers += 1;
            }
            self.reports_lost |= lost_report(t.verdict, t.degraded, t.report_missing);
            match t.verdict {
                TrialVerdict::Pass => self.add_passing(svc, t)?,
                TrialVerdict::Violation => {
                    self.add_failing(svc, t)?;
                    // A digest that cannot be read names no property, and the trial's reason then decides.
                    let digest = TrialDigest::decode(&t.digest);
                    failed_idx.push(digest.map_or_else(|_| Vec::new(), |d| failing_indexes(&d)));
                }
                other => {
                    self.no_answer += 1;
                    self.cut += u64::from(other == TrialVerdict::Cut);
                }
            }
            Ok(match began.elapsed() < self.limits.time {
                true => Flow::Continue,
                false => Flow::Stop,
            })
        })?;
        self.place.last_seq = end.last_seq.or(self.place.last_seq);
        self.place.at_end = end.exhausted;
        self.name_properties(svc, first_new, &failed_idx)
    }

    fn add_passing(&mut self, svc: &Service, t: &TrialRecord) -> Result<()> {
        if let Some(record) = self.passing.trial(svc, t)? {
            self.passed
                .add_trial(lines(&record).iter().map(|line| &**line));
            if may_have_held_any_line(&record) {
                self.passed.lost_some();
            }
        }
        Ok(())
    }

    fn add_failing(&mut self, svc: &Service, t: &TrialRecord) -> Result<()> {
        self.failed_seeds.add(t.seed);
        let mut output_cut = false;
        let printed = match self.failing.trial(svc, t)? {
            Some(record) => {
                output_cut = record.gap.is_some() || may_have_held_any_line(&record);
                let lines = whole_lines(&record, t.seq);
                let lines = lines.iter().map(|(place, line)| (place.clone(), &**line));
                Printed::Lines(self.printed.add_trial(lines))
            }
            None => Printed::Missing,
        };
        self.failed.push(FailedTrial {
            seq: self.place.before + t.seq,
            seed: t.seed,
            properties: Vec::new(),
            reason: t.reason.clone(),
            printed,
            output_cut,
        });
        Ok(())
    }

    /// Gives the failed trials from `first` on the names of the properties that failed in them.
    fn name_properties(&mut self, svc: &Service, first: usize, idx: &[Vec<u32>]) -> Result<()> {
        if idx.iter().all(Vec::is_empty) {
            return Ok(());
        }
        // The catalog grows while a run goes on, so it is read after the rows that refer to it.
        let catalog = svc.store.get_catalog(&self.place.run_id)?;
        let names: BTreeMap<u32, Arc<str>> = catalog
            .into_iter()
            .map(|c| (c.idx, Arc::from(c.prop_id)))
            .collect();
        for (trial, idx) in self.failed[first..].iter_mut().zip(idx) {
            // One is enough to put a trial somewhere.
            let room = MAX_FAILED_PROPERTIES.saturating_sub(self.properties).max(1);
            let named = idx.iter().filter_map(|i| names.get(i).cloned());
            trial.properties = named.take(room).collect();
            self.properties += trial.properties.len();
        }
        Ok(())
    }

    /// Trials looked at.
    pub fn trials(&self) -> u64 {
        self.passing.count.trials + self.failing.count.trials + self.no_answer
    }

    /// Trials that neither passed nor failed, those cut short by the run's own limit included.
    pub fn no_answer(&self) -> u64 {
        self.no_answer
    }

    /// Of [`BugWatch::no_answer`], those the run's own limit cut short: their seeds did not run.
    pub fn cut(&self) -> u64 {
        self.cut
    }

    /// The highest seed that ran in the run followed now.
    pub fn last_seed(&self) -> Option<u64> {
        self.place.last_seed
    }

    /// Whether the last call of [`BugWatch::follow`] read all the run had stored, and did not stop because of its time limit.
    pub fn at_end(&self) -> bool {
        self.place.at_end
    }

    pub fn passing(&self) -> &OutputsRead {
        &self.passing.count
    }

    pub fn failing(&self) -> &OutputsRead {
        &self.failing.count
    }

    pub fn can_compare(&self) -> bool {
        self.passed.can_compare()
    }

    /// What was not looked at because there was too much of it.
    pub fn limits_reached(&self) -> Vec<&'static str> {
        [
            ("trials", !self.place.at_end),
            ("passing_output", self.passing.count.not_read > 0),
            ("failing_output", self.failing.count.not_read > 0),
            ("passing_lines", self.passed.is_full()),
            ("failing_lines", self.printed.is_full()),
            ("properties", self.properties >= MAX_FAILED_PROPERTIES),
        ]
        .into_iter()
        .filter(|(_, reached)| *reached)
        .map(|(name, _)| name)
        .collect()
    }

    /// Everything that failed so far, by what failed: how many ways there are, and the largest.
    pub fn groups(&self, target: &str, again: &Again) -> (u64, Vec<BugGroup>) {
        let groups = group(&self.failed, &self.printed, &self.passed);
        let shown = groups.shown.into_iter();
        (
            groups.total as u64,
            shown
                .map(|g| {
                    let first = self.failed[g.way.members[0]].seed;
                    view(g, &self.failed, again.command(target, first))
                })
                .collect(),
        )
    }

    /// The ways of failing that only failures read since the last call have shown: the first seed of each and what failed.
    pub fn new_ways(&mut self) -> Vec<(u64, String)> {
        let from = std::mem::replace(&mut self.looked_at, self.failed.len());
        if from == self.failed.len() {
            return Vec::new();
        }
        ways(&self.failed, &self.printed, &self.passed)
            .into_iter()
            .filter(|w| w.members.iter().all(|i| *i >= from))
            .map(|w| (self.failed[w.members[0]].seed, names(&w).join("; ")))
            .collect()
    }

    /// Every way of failing so far, and the trials its members stand for.
    pub(super) fn all_ways(&self) -> (Vec<Way>, &[FailedTrial]) {
        (
            ways(&self.failed, &self.printed, &self.passed),
            &self.failed,
        )
    }

    pub(super) fn exits(&self) -> BTreeMap<String, ExitPrinted> {
        exits(&self.failed, &self.printed)
    }

    /// The seeds that ran, those of them that gave an answer, and those that failed.
    pub(super) fn seeds(&self) -> [&SeedRanges; 3] {
        [&self.ran, &self.answered, &self.failed_seeds]
    }

    pub(super) fn answers(&self) -> u64 {
        self.answers
    }

    /// Whether some trial may have failed a property that nobody was told of.
    pub(super) fn reports_lost(&self) -> bool {
        self.reports_lost
    }

    /// How many ways of failing there are so far.
    pub fn ways(&self) -> u64 {
        ways(&self.failed, &self.printed, &self.passed).len() as u64
    }
}
