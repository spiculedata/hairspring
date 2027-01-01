//! The record a run stores of one judged trial: how the program ended, what it printed and what its properties showed. The
//! verdict is the judge's; nothing here changes it.
//!
//! Whether a trial counts in the run's property rates is the engine's answer (`trials_count_in_rates`). While the answer is no,
//! the trial's digest is the excluded one and has no ids, as before, and its properties are in its kept detail only.
use crate::compose_judge::Project;
use crate::compose_log::{ComposeLog, ServiceLog};
use crate::frames::decode;
use crate::judge::{props_of_lines, Judged};
use crate::serial::Serial;
use crate::user_judge::{has_stray_line, marks_of};
use crate::BACKEND_ID;
use hairspring_core::point::encoding::sha256_hex;
use hairspring_engine::claim_standing::trials_count_in_rates;
use hairspring_engine::kept_output::{keeps_detail, output_json_with, End, Printed};
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::sweep::{MAX_DIGEST_BYTES_IN_MEMORY, MAX_KEPT_BYTES_IN_MEMORY};
use hairspring_engine::trial_log::{counter, ReportedVerdict, TrialReport};
use hairspring_props::limits::{EVENT_PREFIX, MAX_IDS_PER_RUN};
use hairspring_props::record::TrialRecord;
use hairspring_props::{
    PropertyStat, PropertyStatus, RunCatalog, RunProps, TrialDigest, TrialProps,
};

/// What a judged trial left behind.
pub(crate) struct Evidence<'a> {
    pub judged: &'a Judged,
    pub serial: Option<&'a Serial>,
    /// The program's output is in frames (a target with a `rootfs`). Without, the whole console is what there is.
    pub framed: bool,
    /// What runs in the guest, when it is a Compose project.
    pub project: Option<&'a Project>,
}

/// The lines as one stream of text, without the event lines: they are the trial's properties.
fn stream(lines: &[Vec<u8>]) -> Vec<u8> {
    lines
        .iter()
        .filter(|l| !l.starts_with(EVENT_PREFIX.as_bytes()))
        .flat_map(|l| l.iter().copied().chain(*b"\n"))
        .collect()
}

/// What one program printed.
struct Streams {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// Some output was or may have been lost: the guest kept no more, the console was too long, a part could not be read back,
    /// a line on the console was not the program's in a frame, or the program did not end in a way that is believed, so
    /// what it wrote last may never have reached the console.
    incomplete: bool,
    /// When the guest stopped keeping it, in nanoseconds since the start of the test, when it says so.
    cut_at_ns: Option<u64>,
}

impl Streams {
    fn printed(&self) -> Printed<'_> {
        Printed {
            stdout: &self.stdout,
            stderr: &self.stderr,
            incomplete: self.incomplete,
            cut_at_ns: self.cut_at_ns,
        }
    }
}

/// What a trial printed and reported.
struct Read<'a> {
    /// Of the program under test; in a Compose project that is the test service.
    props: TrialProps,
    main: Streams,
    /// The other services of a Compose project, by name.
    services: Vec<(&'a str, Streams)>,
    /// How the services of a Compose project ended; None when that is not known for all of them.
    ends: Option<Vec<(&'a str, End)>>,
}

fn read<'a>(serial: &Serial, evidence: &Evidence<'a>) -> Read<'a> {
    let judged = evidence.judged;
    let cut_short = serial.truncated || (judged.exit_code.is_none() && judged.signal.is_none());
    if let Some(project) = evidence.project {
        return read_services(serial, judged, project, cut_short);
    }
    if !evidence.framed {
        return Read {
            props: props_of_lines(&serial.lines),
            main: Streams {
                stdout: stream(&serial.lines),
                stderr: Vec::new(),
                incomplete: cut_short,
                cut_at_ns: None,
            },
            services: Vec::new(),
            ends: None,
        };
    }
    let decoded = decode(&serial.lines);
    Read {
        props: props_of_lines(&decoded.ordered),
        main: Streams {
            stdout: stream(&decoded.stdout),
            stderr: stream(&decoded.stderr),
            incomplete: cut_short
                || marks_of(&serial.lines).cut
                || decoded.malformed > 0
                || has_stray_line(&serial.lines, true),
            cut_at_ns: None,
        },
        services: Vec::new(),
        ends: None,
    }
}

/// How each service ended, in the plan's order. A console with a part missing may lack an end, so then nothing is said. Nor is
/// it when there is an exit line that the judge did not believe: the test's end is what `judged` says and nothing else.
fn ends<'a>(
    serial: &Serial,
    judged: &Judged,
    log: &ComposeLog,
    project: &'a Project,
) -> Option<Vec<(&'a str, End)>> {
    let is_whole = !serial.truncated && log.malformed == 0 && !log.has_stray && !log.has_event_gap;
    let of_test = (judged.signal.map(End::Signal)).or(judged.exit_code.map(End::Code));
    if !is_whole || !log.has_job || (serial.exit.is_some() && of_test.is_none()) {
        return None;
    }
    let end = |n: usize| {
        if n == project.test {
            return of_test;
        }
        // One that others wait for had ended with 0 before the save, or there would be no save.
        let before_the_save = project.is_job[n].then_some(0);
        log.services[n].end.or(before_the_save).map(End::Code)
    };
    let names = project.names.iter().enumerate();
    let ends: Vec<_> = names
        .filter_map(|(n, name)| Some((name.as_str(), end(n)?)))
        .collect();
    // No program ends with a larger number, and a record that has one is refused with all that is sent beside it.
    let is_real = |(_, end): &(&str, End)| match end {
        End::Code(number) | End::Signal(number) => (0..=255).contains(number),
    };
    ends.iter().all(is_real).then_some(ends)
}

fn read_services<'a>(
    serial: &Serial,
    judged: &Judged,
    project: &'a Project,
    cut_short: bool,
) -> Read<'a> {
    let log = ComposeLog::of_trial(&serial.lines, project.names.len());
    let streams = |n: usize, service: &ServiceLog| Streams {
        stdout: stream(&service.stdout),
        stderr: stream(&service.stderr),
        cut_at_ns: log.cut_at_ns(n),
        // A frame that cannot be read back does not say for certain whose it was.
        incomplete: cut_short || service.cut.is_some() || log.malformed > 0 || log.has_stray,
    };
    let others = project.names.iter().zip(&log.services).enumerate();
    Read {
        props: props_of_lines(&log.services[project.test].output),
        main: streams(project.test, &log.services[project.test]),
        services: others
            .filter(|(n, _)| *n != project.test)
            .map(|(n, (name, service))| (name.as_str(), streams(n, service)))
            .collect(),
        ends: ends(serial, judged, &log, project),
    }
}

/// SHA-256 of what the program printed, each stream with its length before it. Of a Compose project it is every service's output, in
/// the plan's order.
pub(crate) fn output_sha256(serial: &Serial, framed: bool, project: Option<&Project>) -> String {
    let streams = if let Some(project) = project {
        let log = ComposeLog::of_trial(&serial.lines, project.names.len());
        let services = log.services.iter();
        services
            .flat_map(|s| [stream(&s.stdout), stream(&s.stderr)])
            .collect()
    } else if framed {
        let decoded = decode(&serial.lines);
        vec![stream(&decoded.stdout), stream(&decoded.stderr)]
    } else {
        vec![stream(&serial.lines), Vec::new()]
    };
    let mut bytes = Vec::with_capacity(streams.iter().map(|s| s.len() + 8).sum());
    for stream in &streams {
        bytes.extend_from_slice(&(stream.len() as u64).to_le_bytes());
        bytes.extend_from_slice(stream);
    }
    sha256_hex(&bytes)
}

/// Whether the program reported anything through an SDK.
fn has_events(props: &TrialProps) -> bool {
    *props != TrialProps::default()
}

/// Of the passing trials that no other rule keeps, this many with a cut log keep their output, so that a page shows what the run's warning counts.
/// No more, because a service that prints much in every seed would use up the allowance that a later finding needs.
const CUT_PASSES_KEPT: u64 = 5;

/// Makes the records of one run's trials, in judging order.
pub(crate) struct Records {
    in_rates: bool,
    catalog: RunCatalog,
    kept_bytes: u64,
    digest_bytes: u64,
    cut_passes_kept: u64,
}

impl Default for Records {
    fn default() -> Records {
        Records::new(trials_count_in_rates(BACKEND_ID))
    }
}

impl Records {
    /// For a run that counts in no rate, whatever the backend's trials do.
    pub(crate) fn in_no_rate() -> Records {
        Records::new(false)
    }

    fn new(in_rates: bool) -> Records {
        Records {
            in_rates,
            catalog: RunCatalog::new(),
            kept_bytes: 0,
            digest_bytes: 0,
            cut_passes_kept: 0,
        }
    }

    /// The record of a judged trial.
    pub(crate) fn row(
        &mut self,
        seq: u64,
        seed: u64,
        verdict: ReportedVerdict,
        reason: &str,
        elapsed_ms: u64,
        evidence: &Evidence,
    ) -> TrialReport {
        let bare = TrialReport {
            exit_code: evidence.judged.exit_code,
            signal: evidence.judged.signal,
            ..TrialReport::without_events(seq, seed, verdict, reason, elapsed_ms)
        };
        let Some(serial) = evidence.serial else {
            return bare;
        };
        let read = read(serial, evidence);
        let counted = self.counted(
            TrialReport {
                work_ops: counter(read.props.total_work()),
                ..bare
            },
            &read.props,
        );
        if !keeps_detail(seq, seed, verdict, read.props.is_degraded()) {
            let is_cut = read.services.iter().any(|(_, s)| s.cut_at_ns.is_some());
            if !is_cut || self.cut_passes_kept >= CUT_PASSES_KEPT {
                return counted;
            }
            self.cut_passes_kept += 1;
        }
        let happenings = evidence.project.map(|p| p.happenings(seed, serial));
        let others = read.services.iter();
        let others: Vec<(&str, Printed)> = others.map(|(n, s)| (*n, s.printed())).collect();
        self.bounded(TrialReport {
            detail: Some(&read.props)
                .filter(|p| has_events(p))
                .and_then(TrialRecord::encode)
                .and_then(|b| String::from_utf8(b).ok()),
            output: Some(output_json_with(
                read.main.printed(),
                &others,
                read.ends.as_deref(),
                &happenings.unwrap_or_default(),
            )),
            ..counted
        })
    }

    /// The row with its properties in its digest and the run's catalogue, when this backend's trials count in rates. A trial
    /// with no events has nothing to count, and one that failed in the host is not to be trusted.
    fn counted(&mut self, row: TrialReport, props: &TrialProps) -> TrialReport {
        if !self.in_rates
            || !has_events(props)
            || row.verdict == ReportedVerdict::Infra
            || self.digest_bytes >= MAX_DIGEST_BYTES_IN_MEMORY
        {
            return row;
        }
        let undecided = matches!(
            row.verdict,
            ReportedVerdict::Inconclusive | ReportedVerdict::Cut
        );
        let recorded = std::mem::take(&mut self.catalog).record(props, undecided, MAX_IDS_PER_RUN);
        self.catalog = recorded.catalog;
        let mut digest = recorded.digest;
        // Not all it did was seen, so it can't say that something never happened.
        digest.flags.degraded |= row.verdict == ReportedVerdict::Unusable;
        let digest = digest.encode();
        self.digest_bytes = self.digest_bytes.saturating_add(digest.len() as u64);
        TrialReport {
            digest,
            catalog: recorded.updates,
            ..row
        }
    }

    /// A run holds its records until it ends, so what they keep is bounded: past the bound a record has no detail and
    /// output, and says that they were dropped.
    fn bounded(&mut self, row: TrialReport) -> TrialReport {
        let len = |t: &Option<String>| t.as_ref().map_or(0, String::len) as u64;
        let with = self.kept_bytes + len(&row.detail) + len(&row.output);
        if with > MAX_KEPT_BYTES_IN_MEMORY {
            return TrialReport {
                detail: None,
                output: None,
                kept_dropped: true,
                ..row
            };
        }
        self.kept_bytes = with;
        row
    }
}

/// The outcome with the statistics of the properties its records count, if they count any. In a run that did not finish, a
/// property not met yet is not rated, never unmet.
pub(crate) fn with_properties(outcome: RunOutcome) -> RunOutcome {
    let folded = outcome.trial_log.iter().try_fold(
        (RunCatalog::new(), RunProps::new()),
        |(catalog, run), row| {
            let catalog = row
                .catalog
                .iter()
                .try_fold(catalog, |c, update| c.apply(update, MAX_IDS_PER_RUN).ok())?;
            let digest = TrialDigest::decode(&row.digest).ok()?;
            let run = run.add_digest(row.seed, &digest, &catalog);
            Some((catalog, run))
        },
    );
    let Some((_, run)) = folded else {
        return outcome;
    };
    let summary = run.summary();
    if summary.trials == 0 {
        return outcome;
    }
    let whole = matches!(outcome.status, RunStatus::Passed | RunStatus::Inconclusive);
    let stats = run
        .finish()
        .into_iter()
        .map(|s| match s.status {
            PropertyStatus::Unmet if !whole => PropertyStat {
                status: PropertyStatus::Unrated,
                ..s
            },
            _ => s,
        })
        .collect();
    outcome.with_properties(stats, summary)
}

#[cfg(test)]
#[path = "trial_record_tests.rs"]
mod tests;
