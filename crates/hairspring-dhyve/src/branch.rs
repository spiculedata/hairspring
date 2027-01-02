//! Running from a chosen moment of an earlier trial (experimental; targets with `branch_points = true`).
//!
//! For each stop on the way the trial is run three times: to its end, which must give what is stored for it; up to
//! the point, where the machine is saved; and from that save to its end with the same seed. The last two together must be the
//! first one: the same console output to the byte, the same branch count at the end, the same registers and the same memory.
//! Only then are other seeds run from the save. A trial that cannot be repeated is said to be so and nothing is run from it.
//!
//! A program's launcher reads its seed when the program is started. With `branch_points` it looks again while the program runs,
//! takes a seed that is new and says so with `HS_BRANCH <seed>`. A seed run from the point counts only if exactly that was said.
use crate::behaviour;
use crate::ckptmeta::has_register_area;
use crate::compose_log::frame_of;
use crate::error::{InfraError, InfraKind};
use crate::frames;
use crate::fwcfg::Inputs;
use crate::host::Timings;
use crate::judge::Judged;
use crate::layout::RunPaths;
use crate::middle_stop::StopAt;
use crate::prepare::Prepared;
use crate::ready_errors::image_has;
use crate::safe_open::open_regular;
use crate::second_go::SeedStart;
use crate::serial::{self, Serial};
use crate::session::{so_far, Session};
use crate::timeline::{self, Timeline};
use crate::trial::TrialRun;
use crate::user_judge::safe_chars;
use crate::vmname::VmName;
use hairspring_engine::branch::{
    BranchReceipt, BranchRequest, BranchStep, PointAt, PointLine, ReachedStep, MAX_POINT_LINE_CHARS,
};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use std::collections::BTreeMap;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const NEW_SEED: &[u8] = b"HS_BRANCH ";
const JOB: &str = "HS_JOB ";
/// The most lines a check lists.
const MAX_LINES: usize = 5000;
/// Run 1 of a stamp is the prepare.
const FIRST_RUN: u32 = 2;

/// A string only a launcher that looks at its seed again holds.
const LAUNCHER_MARK: &[u8] = b"HS_BRANCH ";
const OLD_IMAGE: &str = "this guest image's launcher does not take a new seed at a chosen moment. Build an image with `guest/dhyve/build_image.sh --branch-points` (for a Compose project with `--compose` too) and use that one, or remove `branch_points`";
const OTHER_MODULE: &str =
    "this machine's VM module is not one this version can use to save at a chosen moment";

/// Why no seed was run from the point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoPoint {
    Cancelled,
    Because(String),
}

fn because<T>(text: impl Into<String>) -> Result<T, NoPoint> {
    Err(NoPoint::Because(text.into()))
}

impl From<InfraError> for NoPoint {
    fn from(e: InfraError) -> NoPoint {
        NoPoint::Because(e.to_string())
    }
}

/// Refuses, before any VM starts, a guest image whose launcher does not look at its seed again.
pub(crate) fn check_image(base: &Path) -> Result<(), InfraError> {
    if image_has(base, &[LAUNCHER_MARK])? {
        return Ok(());
    }
    Err(InfraError::new(InfraKind::Settings, OLD_IMAGE))
}

/// What had happened when the save that is restored was made.
#[derive(Debug, Clone, Default)]
pub(crate) struct Before {
    /// What the console already held.
    pub console: Vec<u8>,
    /// The seeds that ran to the save, first to last.
    pub seeds: Vec<u64>,
}

/// The console of a run that went on from a save: what it held when the save was made and what the run added, without the
/// launcher's `HS_BRANCH` lines. The seeds those lines name are given apart, only those the run itself wrote.
pub(crate) fn joined(before: &Before, own: &[u8], truncated: bool) -> (Serial, Vec<String>) {
    let all = [&before.console, own].concat();
    let mut kept = Vec::with_capacity(all.len());
    let mut seeds = Vec::new();
    let mut at = 0;
    for line in all.split_inclusive(|b| *b == b'\n') {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        match text.strip_prefix(NEW_SEED) {
            Some(seed) if at >= before.console.len() => {
                seeds.push(safe_chars(&String::from_utf8_lossy(seed)));
            }
            Some(_) => {}
            None => kept.extend_from_slice(line),
        }
        at += line.len();
    }
    let serial = Serial {
        seeds_before: before.seeds.clone(),
        ..serial::parse(&kept, truncated)
    };
    (serial, seeds)
}

/// Whether the launcher took `seed` at the point: said once, and with that seed. The message is an error of the seed.
pub(crate) fn took_seed(trial: &TrialRun, seed: u64) -> Result<(), InfraError> {
    let text = match trial.new_seeds.as_slice() {
        [said] if *said == seed.to_string() => return Ok(()),
        [] => "the program's launcher did not say that it took the new seed, so this seed was not tried",
        [_] => "the program's launcher said it took another seed than the one it was given",
        _ => "the program's launcher said more than once that it took a new seed",
    };
    Err(InfraError::new(InfraKind::Settings, text))
}

/// The save the seeds of a branch start from.
pub(crate) struct Reached {
    pub base: Prepared,
    /// The session whose trials start there.
    pub session: Session,
    pub first_run: u32,
    /// The absolute branch limit of every run, the one the first trial had.
    pub limit: u64,
    pub receipt: BranchReceipt,
}

impl Reached {
    /// The number the seeds from the point are given to look at: the level, so none has the number of the save it starts from.
    pub(crate) fn next_look(&self) -> u64 {
        self.receipt.steps.len() as u64
    }

    /// Where the seeds from the point start.
    pub(crate) fn start(&self) -> SeedStart<'_> {
        SeedStart {
            session: &self.session,
            prepared: &self.base,
            look: Some(self.next_look()),
            limit: Some(self.limit),
        }
    }

    /// Runs the seed of `inputs` as the `ordinal`th from the point, counted from 0.
    pub(crate) fn restore(&self, ordinal: u32, inputs: Inputs) -> Result<TrialRun, InfraError> {
        self.session
            .restore_at(&self.base, self.first_run, ordinal, inputs, self.limit)
    }
}

/// What came of the steps on the way.
pub(crate) enum Way {
    Point(Box<Reached>),
    /// Only the lines were asked for.
    Lines(Vec<PointLine>),
}

const REPEATING: &str = "repeating the trial";
const STOPPING: &str = "stopping the trial at the point and saving the machine";
const CHECKING: &str = "checking that the trial goes on from the save as it did before";

struct RemoveDirs(Vec<PathBuf>);

impl Drop for RemoveDirs {
    fn drop(&mut self) {
        for dir in &self.0 {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Holds the point's save until the run ends, and removes it then.
pub(crate) struct Saves(#[allow(dead_code)] RemoveDirs);

/// What one run to its end left.
struct Whole {
    console: Vec<u8>,
    timeline: Timeline,
    /// The record a stored trial has too; empty for a part of one.
    behaviour: String,
}

/// How a trial of the run is judged, given by the run so that a repeat is judged as the trial was.
pub(crate) type Judge<'a> = &'a dyn Fn(&TrialRun) -> Result<Judged, InfraError>;

pub(crate) struct Walk<'a> {
    pub session: &'a Session,
    pub prepared: &'a Prepared,
    pub request: &'a BranchRequest,
    pub judge: Judge<'a>,
    /// The program is not the one whose trials the request names, as a control is not: how each of its own trials on the way goes is
    /// not compared with what is stored. All else is checked.
    pub is_other_program: bool,
    /// Says what is being done; false ends the run.
    pub say: &'a mut dyn FnMut(&str) -> bool,
}

impl Walk<'_> {
    fn go(&mut self, text: &str) -> Result<(), NoPoint> {
        if (self.say)(text) {
            Ok(())
        } else {
            Err(NoPoint::Cancelled)
        }
    }

    /// Does `work`, one run of `session`, and says now and then that `text` still goes on.
    fn heard<T: Send>(
        &mut self,
        session: &Session,
        text: &str,
        work: impl FnOnce() -> T + Send,
    ) -> Result<T, NoPoint> {
        let mut is_wanted = true;
        let done = session.heard(
            &mut |t| {
                is_wanted = (self.say)(&format!("{text}{}", so_far(t)));
                is_wanted
            },
            work,
        );
        if is_wanted {
            Ok(done)
        } else {
            Err(NoPoint::Cancelled)
        }
    }

    /// Goes to the point: every step's checks, then the save the seeds start from.
    pub(crate) fn reach(mut self) -> Result<(Way, Saves), NoPoint> {
        let first = self.prepared;
        let limit = first_limit(self.session, first)?;
        if !self.request.check_only {
            check_module(first)?;
        }
        let stops = stops_session(self.session, first);
        let mut dirs = RemoveDirs(Vec::new());
        let mut base = first.clone();
        let mut before = Before::default();
        let mut run = FIRST_RUN;
        let mut steps: Vec<ReachedStep> = Vec::new();
        let mut same_devices = true;
        let mut line = None;
        let last = self.request.steps.len().saturating_sub(1);
        for (i, step) in self.request.steps.iter().enumerate() {
            let level = Session {
                before: (i > 0).then(|| Arc::new(before.clone())),
                ..stops.clone()
            };
            // The repeat, the stop and the run on from it all have the number the trial itself had, so that they equal it.
            let inputs = self.session.inputs_of(step.seed)?.with_look(i as u64);
            self.go(REPEATING)?;
            let files = RunFiles::before(&level, &base, run)?;
            let trial = self.heard(&level, REPEATING, || {
                level.restore_stop_trial(&base, run, inputs, limit)
            })??;
            run += 1;
            files.drop_memory();
            let whole = self.repeat_of(&level, &trial, step, i > 0)?;
            let start = base.record.keys.branch_count;
            let project = self.session.project.as_ref();
            let names = project.map(|p| p.names.as_slice());
            let console = Console::of(&whole, i > 0, names)?;
            if self.request.check_only && i == last {
                drop(files);
                return Ok((Way::Lines(console.listed(start)), Saves(dirs)));
            }
            let branches = console.point(&step.at, start, whole.timeline.end)?;
            line = console.line_before(start + branches);
            self.go(STOPPING)?;
            let slot = u8::try_from(i + 1).unwrap_or(u8::MAX);
            let at = StopAt {
                slot,
                run,
                target: start + branches,
            };
            dirs.0
                .extend(level.layout.stop_checkpoint_dir(&base.stamp, slot));
            let stop_files = RunFiles::before(&level, &base, run)?;
            run += 1;
            let stop = self.heard(&level, STOPPING, || level.stop_slice(&base, inputs, at))?;
            let stop = stop.map_err(|e| {
                NoPoint::Because(format!("the machine could not be saved at the point: {e}"))
            })?;
            let part = console_of(&level, &stop_files.0)?;
            drop(stop_files);
            let next = stop.as_base(&base);
            if next.record.keys.branch_count != at.target {
                return because("the machine did not stop at the count that was asked for");
            }
            self.go(CHECKING)?;
            let control_files = RunFiles::before(&level, &next, run)?;
            let control = self.heard(&level, CHECKING, || {
                level.restore_stop_trial(&next, run, inputs, limit)
            })??;
            run += 1;
            control_files.drop_memory();
            // The run is not judged, only compared: a VM that did not stop where it was told to can have printed the same.
            if let Some(e) = &control.wrong_stop {
                return Err(e.clone().into());
            }
            let after = Whole {
                console: console_of(&level, &control.run)?,
                timeline: timeline_of(&control.run)?,
                behaviour: String::new(),
            };
            same_devices &= compare(&whole, &part, &after, at.target).map_err(NoPoint::Because)?;
            drop((files, control_files));
            steps.push(ReachedStep {
                seed: step.seed,
                branches,
                behaviour: whole.behaviour,
            });
            before.console.extend_from_slice(&part);
            before.seeds.push(step.seed);
            base = next;
        }
        let session = Session {
            point_dir: Some(base.record.dir.clone()),
            before: Some(Arc::new(before)),
            ..self.session.clone()
        };
        let receipt = BranchReceipt {
            run_id: self.request.run_id.clone(),
            trial: self.request.trial,
            checked: true,
            same_devices,
            steps,
            line,
        };
        let reached = Reached {
            base,
            session,
            first_run: run,
            limit,
            receipt,
        };
        Ok((Way::Point(Box::new(reached)), Saves(dirs)))
    }

    /// The trial of `step` run to its end again, when it gave the stored result.
    fn repeat_of(
        &self,
        session: &Session,
        trial: &TrialRun,
        step: &BranchStep,
        branched: bool,
    ) -> Result<Whole, NoPoint> {
        let judged = (self.judge)(trial)?;
        if branched {
            took_seed(trial, step.seed)?;
        }
        let (verdict, reason) = crate::run::reported(&judged.verdict);
        // The stored reason went through the same function, which makes it one line and cuts it.
        let now = TrialReport::without_events(0, step.seed, verdict, &reason, 0);
        let has_answer = !matches!(verdict, ReportedVerdict::Infra | ReportedVerdict::Unusable);
        if self.is_other_program && !has_answer {
            return because(format!(
                "seed {} gave no answer on the way: {reason}",
                step.seed
            ));
        }
        if !self.is_other_program && (now.verdict, &now.reason) != (step.verdict, &step.reason) {
            return because(format!(
                "seed {} did not give the stored result again: it was `{}`{} and is now `{}`{}",
                step.seed,
                step.verdict.as_str(),
                in_brackets(&step.reason),
                now.verdict.as_str(),
                in_brackets(&now.reason),
            ));
        }
        let console = console_of(session, &trial.run)?;
        let timeline = timeline_of(&trial.run)?;
        let Some(now) = trial.behaviour.clone() else {
            return because(format!(
                "{NO_END}, so it cannot be compared with the stored one"
            ));
        };
        let stored = step.behaviour.as_deref().unwrap_or("");
        let differs = behaviour::difference(stored, &now);
        if let Some(what) = differs.filter(|_| !self.is_other_program) {
            return because(format!(
                "the repeat of seed {} is not the stored trial, although it ended with the same result; what differs: {what}",
                step.seed
            ));
        }
        Ok(Whole {
            console,
            timeline,
            behaviour: now,
        })
    }
}

fn in_brackets(reason: &str) -> String {
    if reason.is_empty() {
        String::new()
    } else {
        format!(" ({reason})")
    }
}

fn first_limit(session: &Session, first: &Prepared) -> Result<u64, NoPoint> {
    session
        .host
        .shape
        .trial_limit(first.record.keys.branch_count)
        .map_err(NoPoint::Because)
}

/// The save the run already has says which form of save the module writes.
fn check_module(first: &Prepared) -> Result<(), NoPoint> {
    let read = |name: &str| {
        std::fs::read(first.record.dir.join(name))
            .map_err(|e| InfraError::io("read the save's description", &e))
    };
    let meta = read("boot.meta")?;
    match has_register_area(&String::from_utf8_lossy(&meta), &read("boot.kern")?) {
        Ok(true) => Ok(()),
        Ok(false) => because(OTHER_MODULE),
        Err(e) => because(e.to_string()),
    }
}

/// The session of the checks: it keeps whole logs, because the counts are read from them, and may save at a count.
fn stops_session(session: &Session, first: &Prepared) -> Session {
    // Each start is given its own limit here, also when the target's is one number from power-on.
    let mut stops = session
        .with_shape(session.host.shape.limited_from_checkpoint())
        .with_stop_saves()
        .with_keep_all();
    stops.stop_base = Some(first.record.dir.clone());
    // A trial may take its whole time to get to the point.
    let factor = stops.host.shape.wait_factor();
    let Timings { trial_cap, .. } = *stops.timings();
    stops.chain.second_stop = stops.chain.second_stop.max(trial_cap);
    stops.chain.save_wait *= factor;
    stops.chain.cap = stops.chain.second_stop + stops.chain.save_wait + stops.chain.cap / 20;
    stops
}

/// The files of one run of the checks: removed when they have been read, and also when the run fails, so it is made before the
/// run starts.
pub(crate) struct RunFiles(RunPaths);

impl RunFiles {
    pub(crate) fn before(
        session: &Session,
        base: &Prepared,
        run: u32,
    ) -> Result<RunFiles, InfraError> {
        let name = VmName::new(&base.stamp, run)
            .map_err(|e| InfraError::new(InfraKind::Settings, e.to_string()))?;
        Ok(RunFiles(session.layout.run_paths(&base.stamp, &name)))
    }

    /// The memory file is as large as the guest's memory and is not read, so it goes first.
    fn drop_memory(&self) {
        let _ = std::fs::remove_file(&self.0.state_mem);
    }
}

impl Drop for RunFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0.dir);
    }
}

fn console_of(session: &Session, run: &RunPaths) -> Result<Vec<u8>, NoPoint> {
    match serial::read_bytes(&run.uart_log, session.bounds.uart_log_bytes) {
        Ok(Some((bytes, false))) => Ok(bytes),
        Ok(Some((_, true))) => {
            because("the program writes more output than is read, so its repeat cannot be compared")
        }
        Ok(None) => because("the console log is missing"),
        Err(e) => because(format!("the console log could not be read: {}", e.kind())),
    }
}

pub(crate) fn timeline_of(run: &RunPaths) -> Result<Timeline, NoPoint> {
    let file =
        open_regular(&run.run_log).map_err(|e| InfraError::io("read the machine's log", &e))?;
    timeline::read(
        BufReader::new(file),
        &run.control_sock.display().to_string(),
    )
    .map_err(|why| {
        NoPoint::Because(format!(
            "the branch counts of the trial are not known: {why}"
        ))
    })
}

const NO_END: &str = "the trial did not come to an end of its own (its time ran out)";
const NOT_THE_SAME: &str = "the trial did not go on from the save as it did without the stop";

/// Whether `part` and then `after` are together `whole`. `Ok(false)`: they are, but for the state of the devices.
fn compare(whole: &Whole, part: &[u8], after: &Whole, target: u64) -> Result<bool, String> {
    let differs = |what: &str| Err(format!("{NOT_THE_SAME}: {what}"));
    if !whole.console.starts_with(part) {
        return Err("the trial did not reach the point as it did the first time: its output up to there differs".into());
    }
    if whole.console[part.len()..] != after.console {
        return differs("its output differs");
    }
    if after.timeline.start != target || after.timeline.end != whole.timeline.end {
        return differs("its branch count at the end differs");
    }
    let hash = |t: &Timeline, name: &str| t.hashes.get(name).cloned();
    if hash(&whole.timeline, "final_mem").is_none() {
        return Err(format!(
            "{NO_END}, so there is nothing to compare a second run of it with"
        ));
    }
    for (name, what) in [("final_regs", "registers"), ("final_mem", "memory")] {
        let (a, b) = (hash(&whole.timeline, name), hash(&after.timeline, name));
        if a.is_none() || a != b {
            return differs(&format!("the machine's {what} at the end differ"));
        }
    }
    let devices = "final_devices";
    Ok(hash(&whole.timeline, devices) == hash(&after.timeline, devices))
}

/// The lines of one run, each with the count right after it.
struct Console {
    /// The count from which the program runs with its seed: after the job line, or after the line that says a new seed was taken.
    seeded: u64,
    /// The program's own lines, joined from their frames. Of a Compose project each begins with the name of its service.
    lines: Vec<(u64, String)>,
}

impl Console {
    /// `services` are the names of a Compose project's services.
    fn of(whole: &Whole, branched: bool, services: Option<&[String]>) -> Result<Console, NoPoint> {
        let printed: Vec<String> = whole
            .console
            .split(|b| *b == b'\n')
            .map(|l| String::from_utf8_lossy(l.strip_suffix(b"\r").unwrap_or(l)).into_owned())
            .collect();
        // What follows the last line end is a line that never ended.
        let printed = &printed[..printed.len().saturating_sub(1)];
        let logged = &whole.timeline.lines;
        // A run that went on from the middle of a line logs that line in its own way.
        let skip = usize::from(branched);
        let agree = printed.len() == logged.len()
            && printed
                .iter()
                .zip(logged)
                .skip(skip)
                .all(|(p, (_, l))| p == l);
        if !agree {
            return because("the output lines in the machine's log are not those on the console, so their counts are not known");
        }
        let mark = if branched { "HS_BRANCH " } else { JOB };
        let Some(seeded) = logged.iter().find(|(_, l)| l.starts_with(mark)) else {
            return because("the trial's log does not say where the program was given its seed");
        };
        if let Some(names) = services {
            return Ok(Console {
                seeded: seeded.0 + 1,
                lines: service_lines(logged, names),
            });
        }
        let mut lines = Vec::new();
        // Each stream can be in the middle of a long line.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for (count, text) in logged {
            if !frames::is_frame(text.as_bytes()) {
                continue;
            }
            let parts = if text.starts_with('O') {
                &mut out
            } else {
                &mut err
            };
            parts.push(text.as_bytes().to_vec());
            // A long line comes in several frames and ends with the last of them.
            if !matches!(text.as_bytes().get(1), Some(b'+')) {
                let whole = frames::decode(parts).ordered.pop().unwrap_or_default();
                lines.push((count + 1, safe_chars(&String::from_utf8_lossy(&whole))));
                parts.clear();
            }
        }
        Ok(Console {
            seeded: seeded.0 + 1,
            lines,
        })
    }

    /// The point `at` as branches after `start`, when a seed can start there.
    fn point(&self, at: &PointAt, start: u64, end: u64) -> Result<u64, NoPoint> {
        let count = match at {
            PointAt::Branches(n) => start.saturating_add(*n),
            PointAt::AfterLine { text, occurrence } => {
                let wanted = usize::try_from(*occurrence).unwrap_or(usize::MAX);
                let found: Vec<u64> = self
                    .lines
                    .iter()
                    .filter(|(_, l)| l.contains(text.as_str()))
                    .map(|(c, _)| *c)
                    .collect();
                match found.get(wanted.saturating_sub(1)) {
                    Some(count) => *count,
                    None => {
                        return because(format!(
                            "the trial prints {} lines that hold that text, so there is no line {occurrence} of them",
                            found.len()
                        ))
                    }
                }
            }
        };
        if count < self.seeded {
            return because(format!(
                "the point is before the program has its seed; the first one possible is {} branches after the save",
                self.seeded - start
            ));
        }
        if count >= end {
            return because(format!(
                "the point is not before the end of the trial, {} branches after the save",
                end - start
            ));
        }
        Ok(count - start)
    }

    /// The last line that was out at `count`.
    fn line_before(&self, count: u64) -> Option<String> {
        let (_, text) = self.lines.iter().rev().find(|(c, _)| *c <= count)?;
        Some(cut(text))
    }

    fn listed(&self, start: u64) -> Vec<PointLine> {
        self.lines
            .iter()
            .filter(|(count, _)| *count >= self.seeded)
            .take(MAX_LINES)
            .map(|(count, text)| PointLine {
                branches: count - start,
                text: cut(text),
            })
            .collect()
    }
}

/// The lines of a Compose project's services, each with the count right after it. Two services can each be in the middle of a line.
fn service_lines(logged: &[(u64, String)], names: &[String]) -> Vec<(u64, String)> {
    let mut begun: BTreeMap<(u8, usize), Vec<u8>> = BTreeMap::new();
    let mut lines = Vec::new();
    for (count, text) in logged {
        let Some((letter, service, goes_on, text)) = frame_of(text.as_bytes(), names.len()) else {
            continue;
        };
        // What a health check prints before the save is not the output of a trial.
        if letter == b'H' {
            continue;
        }
        let mut whole = begun.remove(&(letter, service)).unwrap_or_default();
        whole.extend_from_slice(&frames::unescape(text).0);
        if goes_on {
            begun.insert((letter, service), whole);
        } else {
            let text = safe_chars(&String::from_utf8_lossy(&whole));
            lines.push((count + 1, format!("{}: {text}", names[service])));
        }
    }
    lines
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_POINT_LINE_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_that_went_on_is_one_console_without_the_launchers_new_seed_lines() {
        let before = Before {
            console: b"HS_JOB 1 rc=0\nHS_BRANCH 7\nO hal".to_vec(),
            seeds: vec![1, 7],
        };
        let own = b"f\nHS_BRANCH 9\nO HS_BRANCH 3\nHS_EXIT 0 0\n";
        let (serial, seeds) = joined(&before, own, false);
        let lines: Vec<_> = serial
            .lines
            .iter()
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .collect();
        assert_eq!(
            lines,
            ["HS_JOB 1 rc=0", "O half", "O HS_BRANCH 3", "HS_EXIT 0 0"]
        );
        assert_eq!(seeds, ["9"]);
        assert_eq!(serial.exit.unwrap().code, Some(0));
        assert_eq!(serial.seeds_before, [1, 7]);
        let (serial, seeds) = joined(&Before::default(), b"O x\n", true);
        assert!(seeds.is_empty() && serial.seeds_before.is_empty());
    }

    fn whole(console: &str, end: u64, mem: &str) -> Whole {
        let hashes = [
            ("final_regs", "1"),
            ("final_mem", mem),
            ("final_devices", "3"),
        ];
        Whole {
            behaviour: String::new(),
            console: console.as_bytes().to_vec(),
            timeline: Timeline {
                start: 100,
                end,
                lines: Vec::new(),
                hashes: hashes
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            },
        }
    }

    #[test]
    fn two_parts_are_the_whole_only_when_output_count_registers_and_memory_agree() {
        let all = whole("O a\nO b\n", 900, "2");
        let rest = |console: &str, end, mem| whole(console, end, mem);
        assert_eq!(
            compare(&all, b"O a\n", &rest("O b\n", 900, "2"), 100),
            Ok(true)
        );
        let mut devices = rest("O b\n", 900, "2");
        devices
            .timeline
            .hashes
            .insert("final_devices".into(), "4".into());
        assert_eq!(compare(&all, b"O a\n", &devices, 100), Ok(false));
        let mut none = rest("O b\n", 900, "2");
        none.timeline.hashes.remove("final_mem");
        for (part, after, says) in [
            (&b"O c\n"[..], rest("O b\n", 900, "2"), "up to there"),
            (b"O a\n", rest("O c\n", 900, "2"), "output differs"),
            (b"O a\n", rest("O b\n", 901, "2"), "branch count"),
            (b"O a\n", rest("O b\n", 900, "9"), "memory"),
            (b"O a\n", none, "memory"),
        ] {
            let text = compare(&all, part, &after, 100).unwrap_err();
            assert!(text.contains(says), "{text}");
        }
        assert!(compare(&all, b"O a\n", &rest("O b\n", 900, "2"), 101).is_err());
    }

    fn console(lines: &[(u64, &str)], branched: bool) -> Result<Console, NoPoint> {
        let mut w = whole("", 1000, "2");
        w.console = lines
            .iter()
            .flat_map(|(_, l)| format!("{l}\n").into_bytes())
            .collect();
        w.timeline.lines = lines.iter().map(|(c, l)| (*c, l.to_string())).collect();
        Console::of(&w, branched, None)
    }

    #[test]
    fn a_point_is_named_by_a_count_or_by_an_output_line() {
        let c = console(
            &[
                (149, "HS_JOB 1 rc=0"),
                (199, "O ready"),
                (299, "O+ a long "),
                (399, "O line"),
                (499, "E ready again"),
            ],
            false,
        )
        .unwrap();
        let line = |text: &str, occurrence| PointAt::AfterLine {
            text: text.into(),
            occurrence,
        };
        let at = |p: &PointAt| c.point(p, 100, 1000);
        assert_eq!(at(&line("ready", 1)), Ok(100));
        assert_eq!(at(&line("ready", 2)), Ok(400));
        assert_eq!(at(&line("a long line", 1)), Ok(300));
        assert!(matches!(at(&line("ready", 3)), Err(NoPoint::Because(t)) if t.contains("2 lines")));
        assert_eq!(at(&PointAt::Branches(50)), Ok(50));
        assert!(
            matches!(at(&PointAt::Branches(49)), Err(NoPoint::Because(t)) if t.contains("is 50 branches"))
        );
        assert_eq!(at(&PointAt::Branches(899)), Ok(899));
        assert!(
            matches!(at(&PointAt::Branches(900)), Err(NoPoint::Because(t)) if t.contains("end"))
        );
        assert!(at(&PointAt::Branches(u64::MAX)).is_err());
        assert_eq!(c.line_before(350).as_deref(), Some("ready"));
        assert_eq!(c.line_before(150), None);
        let listed: Vec<_> = c
            .listed(100)
            .into_iter()
            .map(|l| (l.branches, l.text))
            .collect();
        assert_eq!(listed[1], (300, "a long line".to_string()));
    }

    #[test]
    fn two_streams_of_one_program_do_not_mix() {
        let lines = |frames: [&str; 4]| -> Vec<(u64, String)> {
            let mut all = vec![(149, "HS_JOB 1 rc=0")];
            all.extend([199, 249, 299, 349].into_iter().zip(frames));
            console(&all, false).unwrap().lines
        };
        let line = |count: u64, text: &str| (count, text.to_string());
        // A long line of one stream is begun, and a line of the other ends before it does.
        assert_eq!(
            lines(["O+ half of ", "E careful", "O a line", "E done"]),
            [
                line(250, "careful"),
                line(300, "half of a line"),
                line(350, "done")
            ]
        );
        assert_eq!(
            lines(["E+ half of ", "O careful", "E a line", "O done"]),
            [
                line(250, "careful"),
                line(300, "half of a line"),
                line(350, "done")
            ]
        );
        // Both are begun at once.
        assert_eq!(
            lines(["O+ one ", "E+ two ", "O line", "E lines"]),
            [line(300, "one line"), line(350, "two lines")]
        );
        // A line whose end never came is no line, and changes no other.
        assert_eq!(
            lines(["O whole", "O+ never ends", "E careful", "E done"]),
            [line(200, "whole"), line(300, "careful"), line(350, "done")]
        );
    }

    #[test]
    fn a_line_of_a_service_is_named_and_two_services_do_not_mix() {
        let logged: Vec<(u64, String)> = [
            (99, "HS_JOB 1 rc=0"),
            (149, "HS_SVC 1 check"),
            (199, "O0+ half of "),
            (249, "O1 paid"),
            (299, "O0 a line"),
            (349, "E1 \\x07 late"),
            (399, "O7 no such service"),
            (449, "HS_EVENT 1 0 end 0 1"),
        ]
        .map(|(c, l)| (c, l.to_string()))
        .to_vec();
        let names = ["db".to_string(), "check".to_string()];
        let lines = service_lines(&logged, &names);
        let texts: Vec<_> = lines.iter().map(|(c, l)| (*c, l.as_str())).collect();
        assert_eq!(
            texts[..2],
            [(250, "check: paid"), (300, "db: half of a line")]
        );
        assert_eq!(texts.len(), 3);
        assert!(texts[2].1.starts_with("check: ") && texts[2].1.ends_with(" late"));
    }

    #[test]
    fn counts_are_not_guessed_when_the_log_and_the_console_disagree() {
        let mut w = whole("HS_JOB 1 rc=0\nO a\n", 1000, "2");
        w.timeline.lines = vec![(5, "HS_JOB 1 rc=0".into())];
        assert!(Console::of(&w, false, None).is_err());
        assert!(console(&[(149, "O a")], false).is_err(), "no job line");
        assert!(console(&[(149, "HS_JOB 1 rc=0")], true).is_err());
        assert!(console(&[(140, "O rest"), (149, "HS_BRANCH 4")], true).is_ok());
    }
}
