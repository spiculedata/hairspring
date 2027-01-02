//! What one trial of a Compose project means. The test service decides: it must end with 0, and no other service may end while
//! it runs. What makes a trial say nothing (no memory left in the guest, no branches, output that is not whole) is never a
//! finding and never a pass.
use crate::compose_errors::trial_failure;
use crate::compose_faults::{events_of_trial, seconds, FaultPlan};
use crate::compose_image::Pack;
use crate::compose_log::{ComposeLog, Cut, Killed, Place, ServiceLog};
use crate::error::{InfraError, InfraKind};
use crate::judge::{first_marker, infra_of, props_of_lines, Judged};
use crate::runlog::LogEnd;
use crate::serial::{GuestExit, Serial};
use crate::session::Ended;
use crate::trial::TrialRun;
use crate::user_judge::{end_agrees, shown_up_to, MANY_EXITS, STRAY_TEXT, UNREADABLE_TEXT};
use hairspring_engine::crash_checks::{Check, CrashChecks};
use hairspring_engine::kept_faults::{KeptEvents, KeptHappenings, Names};
use hairspring_engine::kept_order::{stream_number, Came};
use hairspring_engine::verdict::{judge, TrialFacts, Verdict};
use hairspring_pack::plan::{Role, Service, Until};
use std::cmp::Ordering;

/// What of the pack the judge and the messages need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Project {
    /// The services' names, by their numbers in the plan.
    pub names: Vec<String>,
    /// The networks' names, by their numbers.
    pub networks: Vec<String>,
    /// The number of the test.
    pub test: usize,
    /// Which services have a health check.
    pub has_check: Vec<bool>,
    /// Which services do one job: another service waits until they have ended with 0.
    pub is_job: Vec<bool>,
    /// Which services have an init, whose program a planned stop ends before the rest of it.
    pub has_init: Vec<bool>,
    pub pack_sha256: String,
    /// The guest image that the project's files were added to.
    pub base_sha256: String,
    /// Set for a target with faults.
    pub faults: Option<FaultPlan>,
    /// Which crashes of a service count.
    pub checks: CrashChecks,
}

/// What the supervisor reports for a service whose program was killed.
const KILLED_CODE: i32 = 128 + 9;
/// How much of a service's last line a finding shows, and how much of its output a bundle keeps.
const LAST_LINE_CHARS: usize = 160;
const KEPT_LINES: usize = 10;
const KEPT_LINE_CHARS: usize = 200;

/// The last thing that a service said, as far as it was kept.
fn last_words(service: &ServiceLog) -> String {
    let (and, kept) = match service.cut {
        Some(_) => (" (its output was cut)", " that was kept"),
        None => ("", ""),
    };
    match service.last_line() {
        Some(line) => format!(": \"{}\"{and}", shown_up_to(&line, LAST_LINE_CHARS)),
        None => format!("; it printed nothing{kept}"),
    }
}

/// `code 1`, or for a service that a signal killed, `code 137 (signal 9)`: the supervisor reports 128 and the signal.
pub(crate) fn code_text(code: i32) -> String {
    match code.saturating_sub(128) {
        signal @ 1..=64 => format!("code {code} (signal {signal})"),
        _ => format!("code {code}"),
    }
}

/// Which services another one waits for until they have completed.
pub(crate) fn jobs(services: &[Service]) -> Vec<bool> {
    let is_job = |n| {
        let waits = |s: &Service| s.after.contains(&(n, Until::Completed));
        services.iter().any(waits)
    };
    (0..services.len()).map(is_job).collect()
}

impl Project {
    pub(crate) fn new(pack: &Pack, base_sha256: String) -> Project {
        let services = &pack.plan.services;
        let is_test = |s: &Service| s.role == Role::Test;
        Project {
            names: services.iter().map(|s| s.name.clone()).collect(),
            networks: pack.plan.networks.clone(),
            test: services.iter().position(is_test).unwrap_or_default(),
            has_check: services.iter().map(|s| s.health.is_some()).collect(),
            is_job: jobs(services),
            has_init: services.iter().map(|s| s.init).collect(),
            pack_sha256: pack.sha256.clone(),
            base_sha256,
            faults: None,
            checks: CrashChecks::default(),
        }
    }

    /// What the guest says happened to the services in the trial of `seed`, and the faults that the seed planned.
    pub(crate) fn happenings(&self, seed: u64, serial: &Serial) -> KeptHappenings {
        let names = Names {
            services: &self.names,
            networks: &self.networks,
        };
        let events = events_of_trial(&serial.lines);
        KeptHappenings {
            events: Some(KeptEvents::new(&events, names)),
            faults: self
                .faults
                .as_ref()
                .and_then(|f| f.kept(seed, serial, names)),
            order: Some(self.order_of(serial)),
        }
    }

    /// In which order output and events came, with the services numbered as in a record: the test, then the others as in the plan.
    fn order_of(&self, serial: &Serial) -> Vec<Came> {
        let number = |n: usize| match n.cmp(&self.test) {
            Ordering::Less => n + 1,
            Ordering::Equal => 0,
            Ordering::Greater => n,
        };
        let log = ComposeLog::of_trial(&serial.lines, self.names.len());
        let came = log.order.iter().map(|place| match *place {
            Place::Event => Came::Event,
            Place::Line {
                service,
                is_stderr,
                count,
            } => Came::Lines {
                stream: stream_number(number(service), is_stderr),
                count,
            },
        });
        came.collect()
    }

    /// What the services themselves reported: failed properties, and lines that say a rule was broken.
    fn reports(&self, log: &ComposeLog) -> Vec<String> {
        let report = |(name, service): (&String, &ServiceLog)| {
            let facts = TrialFacts {
                exit_code: Some(0),
                property_failures: props_of_lines(&service.output).verdict(),
                marker_line: first_marker(&service.output),
                ..TrialFacts::default()
            };
            match judge(&facts) {
                Verdict::Violation(text) => Some(format!("service {name}: {text}")),
                _ => None,
            }
        };
        self.names
            .iter()
            .zip(&log.services)
            .filter_map(report)
            .collect()
    }

    /// A service that was killed at its own limit when files took a good part of it. They are in memory here, and on a disk
    /// elsewhere, so what followed says nothing about the project.
    fn full_of_files(&self, log: &ComposeLog) -> Option<String> {
        let mib = |bytes: u64| bytes.div_ceil(1 << 20);
        log.services.iter().zip(&self.names).find_map(|(service, name)| {
            let Some(Killed::Files { files, limit }) = service.killed else {
                return None;
            };
            Some(format!(
                "service {name} met its memory limit of {} MiB, of which files took {} MiB: files are in memory here. Raise its `mem_limit`",
                mib(limit),
                mib(files)
            ))
        })
    }

    /// The services that did not last until the test was done.
    fn ends(&self, log: &ComposeLog) -> Vec<String> {
        let services = log.services.iter().enumerate();
        services.filter_map(|(n, s)| self.bad_end(n, s)).collect()
    }

    /// Why the way in which service `n` ended is a finding, when it is.
    pub(crate) fn bad_end(&self, n: usize, service: &ServiceLog) -> Option<String> {
        let name = &self.names[n];
        let words = last_words(service);
        let for_memory = service.killed == Some(Killed::Limit);
        if for_memory && self.checks.has(Check::Memory) {
            return Some(format!(
                "service {name} used all the memory it may have, and a process of it was killed{words}"
            ));
        }
        let code = service.end.filter(|_| n != self.test)?;
        let is_done = self.is_job[n] && code == 0;
        if is_done || (for_memory && code == KILLED_CODE) || self.is_end_left_out(code) {
            return None;
        }
        Some(format!(
            "service {name} ended with {} while the test was running{words}",
            code_text(code)
        ))
    }

    /// The test's own end, when it is not a clean one.
    fn failed_test(&self, log: &ComposeLog, exit: GuestExit) -> Option<String> {
        let how = match (exit.code, exit.signal) {
            (_, Some(signal)) => format!("was ended by signal {signal}"),
            (Some(0), None) => return None,
            (Some(code), None) => format!("ended with code {code}"),
            (None, None) => "ended in a way that is not known".to_string(),
        };
        let words = last_words(&log.services[self.test]);
        Some(format!("service {} {how}{words}", self.names[self.test]))
    }

    /// The console shows that the trial began and that the test was started.
    fn saw_the_start(&self, log: &ComposeLog) -> bool {
        log.has_job && log.services[self.test].started
    }

    /// Why a trial in which all went well still says nothing: something was lost that could have been a finding.
    fn incomplete(&self, log: &ComposeLog, serial: &Serial) -> Option<String> {
        if serial.truncated {
            return Some("the serial log was longer than the size read".into());
        }
        if let Some(n) = log.services.iter().position(|s| s.lost_report) {
            return Some(format!(
                "a report of service {} (a violation or an event of the SDK) did not fit what is kept after its output was cut; make it print less",
                self.names[n]
            ));
        }
        // What another service prints decides nothing but for its reports, and those are kept after a cut, or said to be lost. An older
        // guest keeps none.
        let costs_the_answer = |(n, s): (usize, &ServiceLog)| match s.cut {
            Some(Cut::Whole) => true,
            Some(Cut::ExceptReports { .. }) => n == self.test,
            None => false,
        };
        if let Some(n) = log.services.iter().enumerate().position(costs_the_answer) {
            return Some(format!(
                "service {} wrote more output than was kept; make it print less",
                self.names[n]
            ));
        }
        if log.malformed > 0 {
            return Some(UNREADABLE_TEXT.into());
        }
        if log.has_stray {
            return Some(STRAY_TEXT.into());
        }
        if !self.saw_the_start(log) {
            return Some("the console does not show that the test was started".into());
        }
        if log.has_event_gap {
            return Some(
                "the console lacks a line about the services, or has one twice or out of order"
                    .into(),
            );
        }
        for (n, service) in log.services.iter().enumerate() {
            let props = props_of_lines(&service.output);
            if props.is_degraded() {
                return Some(format!(
                    "events of service {} were lost or contradictory",
                    self.names[n]
                ));
            }
            // The other services are stopped when the test is done, so only the test can say that it has reported all.
            if n == self.test && !props.report_missing().is_empty() {
                return Some(format!(
                    "service {} sent no end report (cut off, or it ended before reporting)",
                    self.names[n]
                ));
            }
        }
        None
    }

    /// Judges a trial. `timeout_secs` is the time it was allowed.
    pub(crate) fn judge_trial(
        &self,
        run: &TrialRun,
        timeout_secs: u64,
    ) -> Result<Judged, InfraError> {
        if let Some(e) = infra_of(run, run.log_end == LogEnd::BranchLimit) {
            return Err(e);
        }
        let serial = run.serial.as_ref();
        let serial = serial.ok_or_else(|| InfraError::bare(InfraKind::SerialMissing))?;
        let is_over_time = run.ended == Ended::Cap;
        self.judge_log(
            serial,
            is_over_time,
            run.log_end,
            timeout_secs,
            run.inputs.seed,
        )
    }

    /// What the console of the trial of `seed` means. `is_over_time` says that its time ran out, `end` how the VM ended.
    pub(crate) fn judge_log(
        &self,
        serial: &Serial,
        is_over_time: bool,
        end: LogEnd,
        timeout_secs: u64,
        seed: u64,
    ) -> Result<Judged, InfraError> {
        let log = ComposeLog::of_trial(&serial.lines, self.names.len());
        let without_exit = |verdict, started| {
            Ok(Judged {
                verdict,
                exit_code: None,
                signal: None,
                started,
            })
        };
        if let Some(text) = trial_failure(&log, self) {
            return without_exit(Verdict::Infra(text), false);
        }
        if let Some(killed) = log.short_of_memory() {
            let names: Vec<&str> = killed.iter().map(|n| self.names[*n].as_str()).collect();
            let of = match names.is_empty() {
                true => String::new(),
                false => format!(" (a process was killed in: {})", names.join(", ")),
            };
            let text = format!("the guest ran out of memory{of}; raise `memory_mib`");
            return without_exit(Verdict::Inconclusive(text), true);
        }
        if let Some(text) = self.full_of_files(&log) {
            return without_exit(Verdict::Inconclusive(text), true);
        }
        let faults = self.faults.as_ref();
        if let Some(why) = faults.and_then(|f| f.why_not_done(seed, serial)) {
            return without_exit(Verdict::Infra(why), true);
        }
        let reports = self.reports(&log);
        let ends = [self.ends(&log), self.told_crashes(&log)].concat();
        if is_over_time {
            // As for a single program, what a trial reported that did not finish is no finding. A service that ended or crashed is:
            // a test that waits for it for ever is what that looks like.
            if !ends.is_empty() {
                return without_exit(Verdict::Violation(ends.join("; ")), true);
            }
            let marker = log.services.iter().find_map(|s| first_marker(&s.output));
            let facts = TrialFacts {
                timeout_secs,
                timed_out: true,
                marker_line: marker,
                ..TrialFacts::default()
            };
            return without_exit(judge(&facts), true);
        }
        let mut findings = [reports, ends].concat();
        if end == LogEnd::BranchLimit {
            if !findings.is_empty() {
                return without_exit(Verdict::Violation(findings.join("; ")), true);
            }
            if first_marker(&serial.lines).is_some() {
                return Err(InfraError::bare(InfraKind::NoExitStatus));
            }
            let text = "the services used up the branches of `branch_limit`";
            return without_exit(Verdict::Inconclusive(text.into()), true);
        }
        let Some(exit) = serial.exit else {
            return Err(InfraError::bare(InfraKind::NoExitStatus));
        };
        if log.exits > 1 {
            return without_exit(Verdict::Inconclusive(MANY_EXITS.into()), true);
        }
        if !end_agrees(end, exit.code, exit.signal) {
            if findings.is_empty() {
                return Err(InfraError::bare(InfraKind::ExitReportMismatch));
            }
            return without_exit(Verdict::Violation(findings.join("; ")), true);
        }
        findings.extend(self.failed_test(&log, exit));
        let verdict = if !findings.is_empty() {
            Verdict::Violation(findings.join("; "))
        } else if let Some(why) = self.incomplete(&log, serial) {
            if !self.saw_the_start(&log) {
                // The exit report is then not known to be the test's.
                return without_exit(Verdict::Inconclusive(why), true);
            }
            Verdict::Inconclusive(why)
        } else {
            Verdict::Pass
        };
        Ok(Judged {
            verdict,
            exit_code: exit.code,
            signal: exit.signal,
            started: true,
        })
    }

    /// For the bundle of a finding: how each service ended, and the end of what it printed in the trial. The test's end is what
    /// `judged` says: with an exit line that the judge did not believe, it is not known.
    pub(crate) fn bundle_params(
        &self,
        serial: Option<&Serial>,
        seed: u64,
        judged: &Judged,
    ) -> Vec<(String, String)> {
        let Some(serial) = serial else {
            return Vec::new();
        };
        let log = ComposeLog::of_trial(&serial.lines, self.names.len());
        let faults = self.faults.as_ref();
        let mut params = faults.map_or_else(Vec::new, |f| f.bundle_params(seed, serial));
        params.extend(self.crash_params(&log));
        for (n, service) in log.services.iter().enumerate() {
            let name = &self.names[n];
            let end = match (n == self.test, judged.signal, judged.exit_code) {
                (true, Some(signal), _) => format!("signal {signal}"),
                (true, None, Some(code)) => code_text(code),
                (true, None, None) if serial.exit.is_some() => "not known".to_string(),
                (true, None, None) => "still running".to_string(),
                (false, ..) => service.end.map_or("still running".to_string(), code_text),
            };
            params.push((format!("service_end.{name}"), end));
            if service.cut.is_some() || service.lost_report {
                let after = match service.lost_report {
                    true => ", and some of its reports after that were lost too",
                    false => ", except reports",
                };
                let from = log.cut_at_ns(n).map_or_else(
                    || {
                        "from a moment that is not known, and no reports were kept after it"
                            .to_string()
                    },
                    |ns| format!("from {} of the test on{after}", seconds(ns)),
                );
                params.push((format!("service_output_cut.{name}"), from));
            }
            let lines = service.output.iter().filter(|l| !l.is_empty());
            let lines: Vec<String> = lines
                .map(|l| shown_up_to(&String::from_utf8_lossy(l), KEPT_LINE_CHARS))
                .collect();
            let kept = &lines[lines.len().saturating_sub(KEPT_LINES)..];
            if !kept.is_empty() {
                params.push((format!("service_output.{name}"), kept.join(" | ")));
            }
        }
        params
    }
}

#[cfg(test)]
#[path = "compose_judge_tests.rs"]
pub(crate) mod tests;
