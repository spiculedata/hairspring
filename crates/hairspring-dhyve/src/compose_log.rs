//! What the console of a Compose guest holds: the output of each service in frames that carry the service's number, and the
//! lines of the supervisor that started them.
//!
//! ```text
//! O<n> text, E<n> text, O<n>+, E<n>+     the output of service n, framed as `crate::frames` says
//! H<n> text                              the last output of its health check, when it never became healthy
//! HS_SVC <n> <name>                      it starts
//! HS_SVC_CHECK <n> <code>                its health check ended with another code than the time before
//! HS_SVC_END <n> <code>                  it ended by itself (128 and the signal when it was killed); never the test
//! HS_SVC_OOM <n> guest                   a process of it was killed, because the whole guest was short of memory
//! HS_SVC_OOM <n> limit <files> <limit>   a process of it was killed at the service's own limit, with the bytes of its files
//! HS_SVC_WAIT <n>                        once a minute before the save: the start still waits for it
//! HS_CUT <n> <time>                      its output is cut from here on, except for reports: violations and the SDK's events
//! HS_CUT <n>                             the same from an older guest, which keeps nothing more, no reports either
//! HS_LOST <n>                            a report of it did not fit what is kept for them
//! HS_EVENT <number> <time> <kind> <n, or n/network> <detail>     what it did, and what `crate::compose_faults` reads
//! HS_SVC_FAIL <n> <what> <number>, then HS_LAUNCH_FAIL <stage> <number>    the start failed
//! ```
//!
//! What a service prints is always in a frame, so none of it can be taken for a line of the supervisor.
use crate::frames::unescape;
use crate::user_judge::launch_failure_parts;
use hairspring_core::faults::{Event, EventError, EventKind, EventLog, EventTarget};
use hairspring_props::limits::EVENT_PREFIX;
use std::collections::BTreeMap;
use std::ops::Range;

const READY: &[u8] = b"HS_READY";
const JOB: &[u8] = b"HS_JOB ";
const EXIT: &str = "HS_EXIT ";
const MAX_WORD_BYTES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Killed {
    /// The whole guest was short of memory.
    Guest,
    /// The service met a limit of its own.
    Limit,
    /// It met its own limit, and files took so much of it that the same service might not meet it on a machine with a disk.
    Files { files: u64, limit: u64 },
}

/// Files may take one part in this many of a service's limit before a kill at the limit says nothing about the service.
const FILES_PART: u64 = 10;

fn killed_at_limit(files: u64, limit: u64) -> Killed {
    match files > limit / FILES_PART {
        true => Killed::Files { files, limit },
        false => Killed::Limit,
    }
}

/// What is missing of a service's output after a cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cut {
    /// Everything, and nobody knows from when: a guest image that keeps no room for reports.
    Whole,
    /// Everything but the reports, from this moment of the guest's clock on.
    ExceptReports { vtime_ns: u64 },
}

/// Places in a service's two streams.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Places {
    pub stdout: Vec<Range<usize>>,
    pub stderr: Vec<Range<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ServiceLog {
    pub started: bool,
    /// Every line of its two streams, in the order they were written.
    pub output: Vec<Vec<u8>>,
    pub stdout: Vec<Vec<u8>>,
    pub stderr: Vec<Vec<u8>>,
    pub check_output: Vec<Vec<u8>>,
    pub last_check: Option<i32>,
    pub end: Option<i32>,
    /// The end that the next event about it has to tell of.
    untold_end: Option<i32>,
    /// The guest said that the start waits for it.
    pub waited_for: bool,
    pub killed: Option<Killed>,
    pub cut: Option<Cut>,
    /// A report was lost after the cut: a violation, or an event of the SDK.
    pub lost_report: bool,
    /// The lines that came right before the supervisor said that it had stopped the service, with nothing of anybody else in between.
    /// What the service printed while it was being killed is among them.
    pub before_stops: Places,
}

impl ServiceLog {
    /// The last line that says something, as text.
    pub(crate) fn last_line(&self) -> Option<String> {
        let lines = self.output.iter().rev();
        lines
            .map(|l| String::from_utf8_lossy(l).trim().to_string())
            .find(|l| !l.is_empty())
    }
}

/// What stands at a place of the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// So many lines of a service's output, more than one only when a frame had a line end in it.
    Line {
        service: usize,
        is_stderr: bool,
        count: u64,
    },
    Event,
}

/// Which service the start failed on, and what failed: a word and a number of the supervisor's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServiceFailure {
    pub service: usize,
    pub what: String,
    pub number: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ComposeLog {
    /// By the number of the service.
    pub services: Vec<ServiceLog>,
    pub guest_short_of_memory: bool,
    pub launch_failure: Option<(String, String)>,
    pub service_failure: Option<ServiceFailure>,
    /// How many exit reports there are.
    pub exits: usize,
    /// After the trial began there is a line that nothing in the guest is meant to write.
    pub has_stray: bool,
    /// There is a job line, with which a trial begins.
    pub has_job: bool,
    /// Reads the events in their order. One is missing, twice there or back in time, tells of an end that has no line of its own, or of the start
    /// of a service that had ended.
    events: EventLog,
    /// What came on the console, in its order: lines of output without the SDK's event lines, each at its end, and the events up to the first that
    /// cannot be read.
    pub order: Vec<Place>,
    lost_an_event: bool,
    /// When the first event was, which is the start of the test.
    pub began_ns: Option<u64>,
    pub has_event_gap: bool,
    /// Frames that could not be read back, and lines that began and never ended.
    pub malformed: u32,
    /// The service whose lines are the last ones so far, and how many of each stream it had before them.
    talks: Option<(usize, usize, usize)>,
}

/// A frame: the letter, the service, whether the line goes on in the next one, and the text.
pub(crate) fn frame_of(line: &[u8], services: usize) -> Option<(u8, usize, bool, &[u8])> {
    frame_among(line, b"OEH", services)
}

/// The same for a frame with one of `letters`.
pub(crate) fn frame_among<'a>(
    line: &'a [u8],
    letters: &[u8],
    services: usize,
) -> Option<(u8, usize, bool, &'a [u8])> {
    let (letter, rest) = line.split_first()?;
    if !letters.contains(letter) {
        return None;
    }
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    let (number, rest) = rest.split_at(digits);
    let service = number_of(std::str::from_utf8(number).ok()?, services)?;
    let (goes_on, rest) = match rest.strip_prefix(b"+") {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    match rest.split_first() {
        None => Some((*letter, service, goes_on, &[])),
        Some((b' ', text)) => Some((*letter, service, goes_on, text)),
        Some(_) => None,
    }
}

/// The number of a service, written as the supervisor writes it.
fn number_of(text: &str, services: usize) -> Option<usize> {
    let number: usize = text.parse().ok()?;
    (number < services && number.to_string() == text).then_some(number)
}

fn code_of(text: &str) -> Option<i32> {
    let code: i32 = text.parse().ok()?;
    (code >= 0 && code.to_string() == text).then_some(code)
}

fn bytes_of(text: &str) -> Option<u64> {
    let bytes: u64 = text.parse().ok()?;
    (bytes.to_string() == text).then_some(bytes)
}

/// Whether the service of an event is one of the project's: `<service>`, `<service>/<network>`, or `-` for none. Which kind of event is
/// about what is for `EventLog` alone to say.
fn is_in_project(target: &str, services: usize) -> bool {
    let service = target.split('/').next().unwrap_or(target);
    target == "-" || number_of(service, services).is_some()
}

fn is_word(text: &str) -> bool {
    let is_plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=MAX_WORD_BYTES).contains(&text.len()) && text.bytes().all(is_plain)
}

/// The lines of a trial, and the place of the first job line among them. The save is at the last ready line before it.
pub(crate) fn after_the_save(lines: &[Vec<u8>]) -> (&[Vec<u8>], Option<usize>) {
    let job = lines.iter().position(|l| l.starts_with(JOB));
    let saved = match job {
        Some(job) => lines[..job].iter().rposition(|l| l == READY),
        None => lines.iter().position(|l| l == READY),
    };
    let from = saved.map_or(0, |at| at + 1);
    (&lines[from..], job.map(|job| job - from))
}

impl ComposeLog {
    /// The console of the start, up to the save.
    pub(crate) fn of_start(lines: &[Vec<u8>], services: usize) -> ComposeLog {
        ComposeLog::read(lines, services, None)
    }

    /// The console of a trial: what comes after the save, which is at the last ready line before the first job line. A line
    /// that the guest does not write counts from the job line on; what the kernel says before that is not looked at.
    pub(crate) fn of_trial(lines: &[Vec<u8>], services: usize) -> ComposeLog {
        let (lines, job) = after_the_save(lines);
        ComposeLog::read(lines, services, job)
    }

    /// `job` is the place of the job line.
    fn read(lines: &[Vec<u8>], services: usize, job: Option<usize>) -> ComposeLog {
        let mut log = ComposeLog {
            services: vec![ServiceLog::default(); services],
            has_job: job.is_some(),
            ..ComposeLog::default()
        };
        let mut begun: BTreeMap<(u8, usize), Vec<u8>> = BTreeMap::new();
        for (place, line) in lines.iter().enumerate() {
            let Some((letter, service, goes_on, text)) = frame_of(line, services) else {
                let is_known = line.is_empty() || log.own_line(line).is_some();
                log.talks = None;
                log.has_stray |= !is_known && job.is_some_and(|job| place > job);
                continue;
            };
            let (bytes, is_valid) = unescape(text);
            log.malformed += u32::from(!is_valid);
            let mut whole = begun.remove(&(letter, service)).unwrap_or_default();
            whole.extend_from_slice(&bytes);
            if goes_on {
                begun.insert((letter, service), whole);
            } else {
                log.keep(letter, service, whole);
            }
        }
        for ((letter, service), whole) in begun {
            log.malformed += 1;
            log.keep(letter, service, whole);
        }
        log
    }

    fn keep(&mut self, letter: u8, service: usize, line: Vec<u8>) {
        if letter != b'H' && !line.starts_with(EVENT_PREFIX.as_bytes()) {
            self.order.push(Place::Line {
                service,
                is_stderr: letter == b'E',
                count: 1 + line.iter().filter(|b| **b == b'\n').count() as u64,
            });
        }
        if self.talks.is_none_or(|(n, ..)| n != service) {
            let had = &self.services[service];
            self.talks = Some((service, had.stdout.len(), had.stderr.len()));
        }
        let service = &mut self.services[service];
        let stream = match letter {
            b'H' => return service.check_output.push(line),
            b'E' => &mut service.stderr,
            _ => &mut service.stdout,
        };
        stream.push(line.clone());
        service.output.push(line);
    }

    fn service(&mut self, n: &str) -> Option<&mut ServiceLog> {
        let n = number_of(n, self.services.len())?;
        self.services.get_mut(n)
    }

    /// Takes in a line of the supervisor's. None when it is not one that it writes.
    fn own_line(&mut self, line: &[u8]) -> Option<()> {
        let line = std::str::from_utf8(line).ok()?;
        let count = self.services.len();
        if line.starts_with(EXIT) {
            self.exits += 1;
            return Some(());
        }
        if let Some((stage, number)) = launch_failure_parts(line) {
            let failure = (stage.to_string(), number.to_string());
            self.launch_failure.get_or_insert(failure);
            return Some(());
        }
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["HS_OOM"] => self.guest_short_of_memory = true,
            ["HS_SVC", n, _] => self.service(n)?.started = true,
            ["HS_SVC_CHECK", n, code] => self.service(n)?.last_check = Some(code_of(code)?),
            ["HS_SVC_END", n, code] => {
                let code = code_of(code)?;
                let service = self.service(n)?;
                (service.end, service.untold_end) = (Some(code), Some(code));
            }
            ["HS_SVC_OOM", n, "guest"] => self.service(n)?.killed = Some(Killed::Guest),
            // The whole guest's want of memory decides, whatever else happened to the service, and then a kill with many files.
            ["HS_SVC_OOM", n, "limit", files, limit] => {
                let killed = killed_at_limit(bytes_of(files)?, bytes_of(limit)?);
                let service = self.service(n)?;
                if matches!(service.killed, None | Some(Killed::Limit)) {
                    service.killed = Some(killed);
                }
            }
            ["HS_SVC_WAIT", n] => {
                self.service(n)?.waited_for = true;
            }
            ["HS_CUT", n] => self.service(n)?.cut = Some(Cut::Whole),
            ["HS_CUT", n, time] => {
                let vtime_ns = bytes_of(time)?;
                let cut = &mut self.service(n)?.cut;
                cut.get_or_insert(Cut::ExceptReports { vtime_ns });
            }
            ["HS_LOST", n] => self.service(n)?.lost_report = true,
            ["HS_EVENT", _, _, _, target, _] => {
                if !is_in_project(target, count) {
                    return None;
                }
                let read = self.events.read(line.as_bytes());
                self.lost_an_event |= read.is_err();
                match read {
                    Ok(Some(event)) => {
                        if !self.lost_an_event {
                            self.order.push(Place::Event);
                        }
                        self.event(&event);
                    }
                    Ok(None) | Err(EventError::Form) => return None,
                    Err(EventError::Sequence | EventError::Time) => self.has_event_gap = true,
                }
            }
            ["HS_SVC_FAIL", n, what, number] if is_word(what) => {
                let failure = ServiceFailure {
                    service: number_of(n, count)?,
                    what: what.to_string(),
                    number: code_of(number)?,
                };
                self.service_failure.get_or_insert(failure);
            }
            _ => return None,
        }
        Some(())
    }

    /// The guest writes the end of a service in a line of its own before the event.
    fn event(&mut self, event: &Event) {
        self.began_ns.get_or_insert(event.vtime_ns);
        if let (EventKind::Stop, EventTarget::Service(n)) = (event.kind, event.target) {
            self.mark_last_words(usize::from(n));
        }
        if let (EventKind::End, EventTarget::Service(n)) = (event.kind, event.target) {
            let service = self.services.get_mut(usize::from(n));
            let told = service.and_then(|s| s.untold_end.take());
            let detail = std::str::from_utf8(&event.detail).ok().and_then(code_of);
            self.has_event_gap |= told.is_none() || told != detail;
        }
        // One that ended by itself is never started again: a fault finds it gone and is left out.
        if let (EventKind::Start, EventTarget::Service(n)) = (event.kind, event.target) {
            let service = self.services.get(usize::from(n));
            self.has_event_gap |= service.is_some_and(|s| s.end.is_some());
        }
    }

    /// Service `n` was stopped.
    fn mark_last_words(&mut self, n: usize) {
        let Some((_, out, err)) = self.talks.filter(|(talks, ..)| *talks == n) else {
            return;
        };
        let service = &mut self.services[n];
        let places = &mut service.before_stops;
        places.stdout.push(out..service.stdout.len());
        places.stderr.push(err..service.stderr.len());
    }

    /// How long after the start of the test the output of service `n` was cut; `None` when it was not, or an older guest does not say when.
    pub(crate) fn cut_at_ns(&self, n: usize) -> Option<u64> {
        match self.services[n].cut? {
            Cut::Whole => None,
            Cut::ExceptReports { vtime_ns } => {
                Some(vtime_ns.saturating_sub(self.began_ns.unwrap_or(vtime_ns)))
            }
        }
    }

    /// The services that lost a process because the whole guest was short of memory; None when that did not happen.
    pub(crate) fn short_of_memory(&self) -> Option<Vec<usize>> {
        let of_guest = |n: &usize| self.services[*n].killed == Some(Killed::Guest);
        let killed: Vec<usize> = (0..self.services.len()).filter(of_guest).collect();
        (self.guest_short_of_memory || !killed.is_empty()).then_some(killed)
    }
}

#[cfg(test)]
#[path = "compose_log_tests.rs"]
mod tests;
