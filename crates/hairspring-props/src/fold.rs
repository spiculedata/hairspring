//! Folding a trial's output lines into [`TrialProps`].
//!
//! Declarations (`hello`, `catalog`, `thread`, `work`, `end`) are applied as they stream past; `assert` and `eval`
//! lines are held until the stream ends and applied after them, so the result does not depend on the order of lines
//! between those two groups. Held events are bounded by the per-trial event byte budget.

use crate::event::*;
use crate::limits::*;
use crate::line::{is_event_candidate, parse_line, IgnoreReason, LineOutcome, RejectReason};
use crate::trial::{
    CatalogConflict, DroppedCounts, EndReport, EventHealth, ProcReport, TrialProperty, TrialProps,
    Witness,
};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
enum Source<'a> {
    Output(&'a [u8]),
    Lines(Vec<&'a [u8]>),
}

/// The output of one trial (stdout and stderr, in any order the caller chooses).
#[derive(Debug, Clone)]
pub struct TrialEvents<'a> {
    source: Source<'a>,
}

impl Default for TrialEvents<'_> {
    fn default() -> Self {
        TrialEvents {
            source: Source::Output(&[]),
        }
    }
}

impl<'a> TrialEvents<'a> {
    /// Wrap raw output; lines are found lazily when folding, so nothing is allocated per line.
    pub fn from_output(output: &'a [u8]) -> Self {
        TrialEvents {
            source: Source::Output(output),
        }
    }

    pub fn from_lines<I: IntoIterator<Item = &'a [u8]>>(lines: I) -> Self {
        TrialEvents {
            source: Source::Lines(lines.into_iter().collect()),
        }
    }

    /// Fold every line with the default event budget; never panics, never fails. Anything dropped is counted in
    /// `health`.
    pub fn fold(&self) -> TrialProps {
        self.fold_with_budget(DEFAULT_MAX_EVENT_BYTES_PER_TRIAL)
    }

    /// Like [`TrialEvents::fold`] with `budget` bytes of event lines accepted from the whole trial.
    pub fn fold_with_budget(&self, budget: usize) -> TrialProps {
        match &self.source {
            Source::Output(out) => {
                Self::fold_stream_with_budget(out.split(|b| *b == b'\n'), budget)
            }
            Source::Lines(lines) => Self::fold_stream_with_budget(lines.iter().copied(), budget),
        }
    }

    /// Fold lines as they are produced, without collecting them first, with the default event budget.
    pub fn fold_stream<'l, I: IntoIterator<Item = &'l [u8]>>(lines: I) -> TrialProps {
        Self::fold_stream_with_budget(lines, DEFAULT_MAX_EVENT_BYTES_PER_TRIAL)
    }

    /// Like [`TrialEvents::fold_stream`] with `budget` bytes of event lines accepted from the whole trial.
    pub fn fold_stream_with_budget<'l, I: IntoIterator<Item = &'l [u8]>>(
        lines: I,
        budget: usize,
    ) -> TrialProps {
        let mut acc = Accumulator {
            budget,
            ..Accumulator::default()
        };
        for line in lines {
            acc.feed(line);
        }
        acc.finish()
    }
}

type ProcId = (String, String);

#[derive(Default)]
struct Accumulator {
    /// Most event-line bytes accepted from the trial.
    budget: usize,
    procs: Vec<ProcReport>,
    props: BTreeMap<String, TrialProperty>,
    declared: HashSet<ProcId>,
    declared_per_proc: HashMap<String, usize>,
    asserted: HashSet<ProcId>,
    conflicted: HashSet<ProcId>,
    conflicts: Vec<CatalogConflict>,
    /// `catalog` entries in stream order, applied once the kept kind of every id is known.
    catalogs: Vec<CatalogEntry>,
    /// The kind each catalogued id keeps when declarations disagree.
    kept: HashMap<String, AssertKind>,
    /// `assert` and `eval` events, applied after all declarations.
    deferred: Vec<Event>,
    perturbing: bool,
    health: EventHealth,
}

impl Accumulator {
    fn finish(mut self) -> TrialProps {
        self.resolve_kept_kinds();
        for entry in std::mem::take(&mut self.catalogs) {
            self.declare(
                &entry.proc,
                &entry.id,
                entry.kind,
                &entry.msg,
                entry.loc.as_ref(),
            );
        }
        for event in std::mem::take(&mut self.deferred) {
            match event {
                Event::Assert(a) => self.apply_assert(a),
                Event::Eval(e) => self.apply_eval(e),
                _ => {}
            }
        }
        self.check_reports();
        self.conflicts
            .sort_by(|a, b| (&a.id, &a.proc).cmp(&(&b.id, &b.proc)));
        TrialProps {
            procs: self.procs,
            properties: self.props.into_values().collect(),
            conflicts: self.conflicts,
            perturbing: self.perturbing,
            health: self.health,
        }
    }

    /// When declarations of one id disagree, the kind declared by the process with the lowest tag wins, so the
    /// outcome does not depend on which process spoke first. Within one process the first declaration in stream
    /// order wins.
    fn resolve_kept_kinds(&mut self) {
        let mut best: HashMap<&str, (&str, AssertKind)> = HashMap::new();
        for c in &self.catalogs {
            let entry = best
                .entry(c.id.as_str())
                .or_insert((c.proc.as_str(), c.kind));
            if c.proc.as_str() < entry.0 {
                *entry = (c.proc.as_str(), c.kind);
            }
        }
        self.kept = best
            .into_iter()
            .map(|(id, (_, kind))| (id.to_owned(), kind))
            .collect();
    }

    /// The kind an id currently has: the resolved catalog kind, else whatever created it (an `eval`).
    fn kind_of(&self, id: &str) -> Option<AssertKind> {
        self.kept
            .get(id)
            .copied()
            .or_else(|| self.props.get(id).map(|p| p.kind))
    }

    /// Cross-checks between what `end` promised and what arrived.
    fn check_reports(&mut self) {
        for p in &self.procs {
            let Some(end) = &p.end else { continue };
            let declared = self.declared_per_proc.get(&p.tag).copied().unwrap_or(0);
            if end.sites != declared as u64 {
                self.health.sites_mismatch += 1;
            }
            if end.threads != p.threads.len() as u64 {
                self.health.thread_count_mismatch += 1;
            }
            let unreported = self
                .declared
                .iter()
                .filter(|key| key.0 == p.tag && !self.asserted.contains(*key))
                .count();
            self.health.unreported_ids += unreported as u64;
        }
    }

    fn feed(&mut self, line: &[u8]) {
        if !is_event_candidate(line) {
            return;
        }
        let cost = (line.len().min(MAX_LINE_BYTES) + 1) as u64;
        if self.health.event_bytes.saturating_add(cost) > self.budget as u64 {
            self.health.over_limit += 1;
            return;
        }
        self.health.event_bytes += cost;
        match parse_line(line) {
            LineOutcome::NotEvent => {}
            LineOutcome::Rejected(reason) => self.count_rejection(reason),
            LineOutcome::Ignored(IgnoreReason::UnknownKind) => self.health.unknown_kind += 1,
            LineOutcome::Ignored(IgnoreReason::UnsupportedVersion) => {
                self.health.unsupported_version += 1
            }
            LineOutcome::Event {
                event,
                unknown_fields,
            } => {
                self.health.accepted += 1;
                self.health.unknown_fields += u64::from(unknown_fields);
                self.apply(event);
            }
        }
    }

    fn count_rejection(&mut self, reason: RejectReason) {
        match reason {
            RejectReason::TooLong => self.health.too_long += 1,
            RejectReason::InvalidUtf8 => self.health.invalid_utf8 += 1,
            RejectReason::OverLimit(_) => self.health.over_limit += 1,
            _ => self.health.malformed += 1,
        }
    }

    /// Index of the process with this tag, creating it unless the per-trial cap is reached.
    fn proc_slot(&mut self, tag: &str) -> Option<usize> {
        if let Some(i) = self.procs.iter().position(|p| p.tag == tag) {
            return Some(i);
        }
        if self.procs.len() >= MAX_PROCS_PER_TRIAL {
            self.health.over_limit += 1;
            return None;
        }
        self.procs.push(ProcReport {
            tag: tag.to_owned(),
            sdk: None,
            sdk_version: None,
            catalog_hash: None,
            signal_handlers: None,
            work_ops: None,
            end: None,
            threads: Vec::new(),
        });
        Some(self.procs.len() - 1)
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Hello(h) => self.apply_hello(h),
            Event::Work(w) => self.apply_work(w),
            Event::Thread(t) => self.apply_thread(t),
            Event::End(e) => self.apply_end(e),
            Event::Catalog(c) => {
                if self.proc_slot(&c.proc).is_some() {
                    self.catalogs.push(c);
                }
            }
            Event::Assert(_) | Event::Eval(_) => {
                if matches!(event, Event::Eval(_)) {
                    self.perturbing = true;
                }
                self.deferred.push(event);
            }
        }
    }

    fn apply_hello(&mut self, h: Hello) {
        let Some(i) = self.proc_slot(&h.proc) else {
            return;
        };
        let p = &mut self.procs[i];
        if p.signal_handlers.is_some() {
            self.health.duplicates += 1;
            return;
        }
        p.sdk = Some(h.sdk);
        p.sdk_version = Some(h.sdk_version);
        p.catalog_hash = Some(h.catalog_hash);
        p.signal_handlers = Some(h.signal_handlers);
    }

    fn apply_work(&mut self, w: Work) {
        let Some(i) = self.proc_slot(&w.proc) else {
            return;
        };
        if self.procs[i].work_ops.is_some() {
            self.health.duplicates += 1;
            return;
        }
        self.procs[i].work_ops = Some(w.ops);
    }

    fn apply_thread(&mut self, t: ThreadLine) {
        let Some(i) = self.proc_slot(&t.proc) else {
            return;
        };
        let threads = &mut self.procs[i].threads;
        if threads.iter().any(|x| x.thread == t.thread.thread) {
            self.health.duplicates += 1;
        } else if threads.len() >= MAX_THREADS_PER_PROC {
            self.health.over_limit += 1;
        } else {
            threads.push(t.thread);
        }
    }

    fn apply_end(&mut self, e: End) {
        let Some(i) = self.proc_slot(&e.proc) else {
            return;
        };
        if self.procs[i].end.is_some() {
            self.health.duplicates += 1;
            return;
        }
        self.procs[i].end = Some(EndReport {
            reason: e.reason,
            status: e.status,
            sites: e.sites,
            evals: e.evals,
            dropped: e.dropped,
            threads: e.threads,
        });
    }

    /// Register `id` as catalogued by `proc`. Returns false when the declaration was refused.
    fn declare(
        &mut self,
        proc: &str,
        id: &str,
        kind: AssertKind,
        msg: &str,
        loc: Option<&Loc>,
    ) -> bool {
        let key = (proc.to_owned(), id.to_owned());
        if let Some(kept) = self.kind_of(id) {
            if kept != kind {
                self.record_conflict(&key, kept, kind);
                return false;
            }
        }
        if !self.declared.contains(&key) {
            let count = self.declared_per_proc.entry(proc.to_owned()).or_insert(0);
            if *count >= MAX_IDS_PER_PROC {
                self.health.over_limit += 1;
                return false;
            }
            *count += 1;
            self.declared.insert(key);
        }
        self.props
            .entry(id.to_owned())
            .or_insert_with(|| TrialProperty {
                id: id.to_owned(),
                kind,
                must_hit: kind.must_hit(),
                msg: msg.to_owned(),
                loc: loc.cloned(),
                hits: 0,
                trues: 0,
                falses: 0,
                first_false: None,
                first_true: None,
            });
        true
    }

    fn record_conflict(&mut self, key: &ProcId, kept: AssertKind, rejected: AssertKind) {
        if self.conflicted.insert(key.clone()) {
            self.health.conflicts += 1;
            self.conflicts.push(CatalogConflict {
                id: key.1.clone(),
                kept,
                rejected,
                proc: key.0.clone(),
                dropped: DroppedCounts::default(),
            });
        }
    }

    fn apply_assert(&mut self, a: AssertReport) {
        let key = (a.proc.clone(), a.id.clone());
        if self.conflicted.contains(&key) {
            self.health.dropped_asserts += 1;
            if let Some(c) = self
                .conflicts
                .iter_mut()
                .find(|c| c.id == a.id && c.proc == a.proc)
            {
                c.dropped = DroppedCounts {
                    hits: c.dropped.hits.saturating_add(a.hits),
                    trues: c.dropped.trues.saturating_add(a.trues),
                    falses: c.dropped.falses.saturating_add(a.falses),
                };
            }
            return;
        }
        if !self.declared.contains(&key) {
            self.health.uncatalogued += 1;
            return;
        }
        if !self.asserted.insert(key) {
            // A second report for the same (proc, id): its counts are still evidence, so they are added.
            self.health.duplicates += 1;
        }
        let Some(p) = self.props.get_mut(&a.id) else {
            return;
        };
        add_counts(p, a.trues, a.falses);
        if p.first_false.is_none() {
            p.first_false = a.first_false.map(|w| located(&a.proc, w));
        }
        if p.first_true.is_none() {
            p.first_true = a.first_true.map(|w| located(&a.proc, w));
        }
    }

    /// Eval lines come from scripts that never send hello or end, so they do not create a process entry (which
    /// would then read as a lost report).
    fn apply_eval(&mut self, e: Eval) {
        if !self.declare(&e.proc, &e.id, e.kind, "", None) {
            return;
        }
        // Reachable and unreachable sites carry no condition: any evaluation is a hit.
        let ok = e.ok || !e.kind.has_condition();
        if let Some(p) = self.props.get_mut(&e.id) {
            add_counts(p, u64::from(ok), u64::from(!ok));
        }
    }
}

/// Largest `trues` or `falses` kept for a property of one trial. Two of them still fit a `u64`, so `hits` stays their sum,
/// which a digest must have to be read back.
const MAX_OUTCOMES: u64 = i64::MAX as u64;

/// Adds evaluations to a property's counts. Each outcome is capped by itself, so a failure never becomes zero.
fn add_counts(p: &mut TrialProperty, trues: u64, falses: u64) {
    p.trues = p.trues.saturating_add(trues).min(MAX_OUTCOMES);
    p.falses = p.falses.saturating_add(falses).min(MAX_OUTCOMES);
    p.hits = p.trues + p.falses;
}

fn located(proc: &str, w: WireWitness) -> Witness {
    Witness {
        proc: proc.to_owned(),
        thread: w.thread,
        ord: w.ord,
        vals: w.vals,
    }
}
