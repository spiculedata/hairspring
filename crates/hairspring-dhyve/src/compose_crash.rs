//! Crashes that a service told of itself (experimental): the texts that `hairspring_engine::crash_text` knows, in the output of every
//! service but the test, which has its own word on what it found. Nothing that a planned kill caused inside its service counts.
use crate::compose_judge::Project;
use crate::compose_log::{ComposeLog, ServiceLog};
use crate::user_judge::shown_up_to;
use hairspring_engine::crash_checks::Check;
use hairspring_engine::crash_text::{crashes_in, CrashText, Stream};
use std::ops::Range;

/// How much of the text a finding shows.
const TEXT_CHARS: usize = 200;

/// Signals that the kernel sends to a program for its own mistake, or that it ends itself with: an illegal instruction, a trap, an abort,
/// a bus error, an arithmetic error, a bad address and a bad system call.
const CRASH_SIGNALS: [i32; 7] = [4, 5, 6, 7, 8, 11, 31];

/// Whether a service that ended with `code` was ended by a crash: the supervisor, as a shell, reports 128 and the signal.
pub(crate) fn is_crash_code(code: i32) -> bool {
    CRASH_SIGNALS.contains(&code.saturating_sub(128))
}

fn is_in(places: &[Range<usize>], line: usize) -> bool {
    places.iter().any(|p| p.contains(&line))
}

impl Project {
    /// The first crash that service `n` told of and that is to count.
    pub(crate) fn told_crash(&self, n: usize, service: &ServiceLog) -> Option<CrashText> {
        if n == self.test {
            return None;
        }
        // Of a service with an init its program is killed first, so what else runs in it may still say that it lost it.
        let doubtful = |stream: Stream| match (self.has_init[n], stream) {
            (false, _) => &[][..],
            (true, Stream::Err) => &service.before_stops.stderr[..],
            (true, Stream::Out) => &service.before_stops.stdout[..],
        };
        let of = |stream: Stream, lines: &[Vec<u8>]| {
            let mut found = crashes_in(stream, lines).into_iter();
            found.find(|c| self.checks.has(c.check) && !is_in(doubtful(stream), c.line))
        };
        of(Stream::Err, &service.stderr).or_else(|| of(Stream::Out, &service.stdout))
    }

    /// The services that told of a crash and whose end is no finding. Where it is one, the crash is named in the bundle.
    pub(crate) fn told_crashes(&self, log: &ComposeLog) -> Vec<String> {
        let services = log.services.iter().enumerate();
        services
            .filter(|(n, s)| self.bad_end(*n, s).is_none())
            .filter_map(|(n, s)| {
                let crash = self.told_crash(n, s)?;
                Some(format!(
                    "service {} printed {}: \"{}\"",
                    self.names[n],
                    crash.check.found(),
                    shown_up_to(&crash.text, TEXT_CHARS)
                ))
            })
            .collect()
    }

    /// For the bundle of a finding: the crashes that services told of.
    pub(crate) fn crash_params(&self, log: &ComposeLog) -> Vec<(String, String)> {
        let told = log.services.iter().enumerate().filter_map(|(n, s)| {
            let crash = self.told_crash(n, s)?;
            let text = shown_up_to(&crash.text, TEXT_CHARS);
            let said = format!("{}: {text}", crash.check.found());
            Some((format!("service_crash.{}", self.names[n]), said))
        });
        told.collect()
    }

    /// Said once at the start of a run.
    pub(crate) fn checks_note(&self) -> Option<String> {
        let off = self.checks.off()?;
        Some(format!(
            "these checks are switched off for this target: {off}. What they would find counts as nothing."
        ))
    }

    /// Whether the end of a service is left out because its check is switched off.
    pub(crate) fn is_end_left_out(&self, code: i32) -> bool {
        is_crash_code(code) && !self.checks.has(Check::Crash)
    }
}

#[cfg(test)]
#[path = "compose_crash_tests.rs"]
mod tests;
