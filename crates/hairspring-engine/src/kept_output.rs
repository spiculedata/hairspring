//! What a run keeps of its trials' output and detail, the same for every backend that has some: which trials keep it, how
//! much, and the JSON record the store takes (`{"stdout": ..., "stderr": ...}`).
use crate::head_tail::HeadTail;
use crate::kept_faults::{KeptHappenings, EVENTS_KEY, FAULTS_KEY};
use crate::kept_order::{order_json, KeptLines, ORDER_KEY};
use crate::trial_log::ReportedVerdict;

/// The first trials of a run always keep their detail, so every run has a few examples to look at.
pub const DETAIL_FIRST_TRIALS: u64 = 32;
/// One trial in this many keeps its detail whatever it did, so passing trials are represented too.
pub const DETAIL_SAMPLE_EVERY: u64 = 100;
/// Most bytes kept of each output stream.
pub const OUTPUT_STREAM_BYTES: usize = 64 * 1024;
/// Largest kept output record once serialised; the streams are cut shorter until it fits.
pub const MAX_OUTPUT_JSON_BYTES: usize = 128 * 1024;
/// The key of a record whose streams may lack more than their counts of omitted bytes say: the guest kept no more, or part of
/// the output could not be read. Its value is `true`; a record that lacks nothing else has no such key.
pub const INCOMPLETE_KEY: &str = "incomplete";
/// Beside [`INCOMPLETE_KEY`], when it is known: from when on the program's output was not kept, in nanoseconds since the start of the test.
/// Lines that report a violation or a property are kept after it.
pub const CUT_AT_KEY: &str = "cut_at_ns";
/// The key of the list of the other services in a guest that runs several, and of each one's name in it. Each has the keys of a
/// record of its own beside its name.
pub const SERVICES_KEY: &str = "services";
pub const SERVICE_NAME_KEY: &str = "name";
/// Most services a record lists, and the longest name, in bytes.
pub const MAX_SERVICES: usize = 32;
pub const MAX_SERVICE_NAME_BYTES: usize = 128;
/// The key of the list of ends: how each service of such a guest ended, for those that did before the machine stopped. A record
/// without it does not say; it never means that all were still running.
pub const ENDS_KEY: &str = "ends";
/// Beside the name in an end: one of these two.
pub const END_CODE_KEY: &str = "code";
pub const END_SIGNAL_KEY: &str = "signal";
/// Most ends a record lists.
pub const MAX_ENDS: usize = 64;
/// The last line of each stream of a record with [`INCOMPLETE_KEY`].
pub const INCOMPLETE_NOTE: &str = "[... some of this trial's output was lost, here or before ...]";

/// Whether a trial keeps its detail and output.
pub fn keeps_detail(seq: u64, seed: u64, verdict: ReportedVerdict, degraded: bool) -> bool {
    verdict != ReportedVerdict::Pass
        || degraded
        || seq < DETAIL_FIRST_TRIALS
        || seed.is_multiple_of(DETAIL_SAMPLE_EVERY)
}

/// What one program printed, whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Printed<'a> {
    pub stdout: &'a [u8],
    pub stderr: &'a [u8],
    /// Output was lost before it came here, nobody knows how much.
    pub incomplete: bool,
    /// See [`CUT_AT_KEY`].
    pub cut_at_ns: Option<u64>,
}

/// How a service ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// With this exit status. A guest that reports a signal as 128 and its number does so here too.
    Code(i32),
    Signal(i32),
}

/// The record of a trial: `main` is the program under test (in a guest that runs several services, the test service), and
/// `services` are the others by name, in their order. Each stream is cut in the middle, with a mark there and the number of bytes
/// left out, until the record fits. The other services get a quarter of the room of `main`.
///
/// `main` is at the top of the record, as in a trial with one program, so a reader that knows nothing of services still works.
pub fn output_json(main: Printed, services: &[(&str, Printed)]) -> String {
    output_json_with(main, services, None, &KeptHappenings::default())
}

/// As [`output_json`], with how the services ended, in their order, when that is known, and with the trial's events and faults. Those are
/// never cut here, and the output has the room that they leave. The order in which the output came is left out when it has no room then.
pub fn output_json_with(
    main: Printed,
    services: &[(&str, Printed)],
    ends: Option<&[(&str, End)]>,
    happenings: &KeptHappenings,
) -> String {
    let events = happenings.events.as_ref().map(|e| serde_json::json!(e));
    let faults = happenings.faults.as_ref().map(|f| serde_json::json!(f));
    let mut limit = OUTPUT_STREAM_BYTES;
    loop {
        let mut record = record(main, limit);
        if !services.is_empty() {
            record[SERVICES_KEY] = services
                .iter()
                .map(|(name, printed)| {
                    let mut one = self::record(*printed, limit / 4);
                    one[SERVICE_NAME_KEY] = (*name).into();
                    one
                })
                .collect();
        }
        for (key, value) in [(EVENTS_KEY, &events), (FAULTS_KEY, &faults)] {
            if let Some(value) = value {
                record[key] = value.clone();
            }
        }
        if let Some(ends) = ends {
            record[ENDS_KEY] = ends
                .iter()
                .map(|(name, end)| end_json(name, *end))
                .collect();
        }
        let text = record.to_string();
        if text.len() <= MAX_OUTPUT_JSON_BYTES || limit == 0 {
            return with_order(record, main, services, limit, happenings).unwrap_or(text);
        }
        limit /= 2;
    }
}

/// The record with its order, when there is one and it fits.
fn with_order(
    mut record: serde_json::Value,
    main: Printed,
    services: &[(&str, Printed)],
    limit: usize,
    happenings: &KeptHappenings,
) -> Option<String> {
    let came = happenings.order.as_ref()?;
    let others = services.iter().map(|(_, printed)| (*printed, limit / 4));
    let streams: Vec<KeptLines> = std::iter::once((main, limit))
        .chain(others)
        .flat_map(|(p, limit)| {
            [p.stdout, p.stderr].map(|text| KeptLines::new(text, limit, p.incomplete))
        })
        .collect();
    let events = happenings.events.as_ref().map_or(0, |e| e.list.len());
    record[ORDER_KEY] = order_json(came, &streams, events)?;
    let text = record.to_string();
    (text.len() <= MAX_OUTPUT_JSON_BYTES).then_some(text)
}

fn end_json(name: &str, end: End) -> serde_json::Value {
    let (key, number) = match end {
        End::Code(code) => (END_CODE_KEY, code),
        End::Signal(signal) => (END_SIGNAL_KEY, signal),
    };
    let mut one = serde_json::json!({ SERVICE_NAME_KEY: name });
    one[key] = number.into();
    one
}

/// Writes one stream into a record.
pub(crate) fn put_stream(
    record: &mut serde_json::Value,
    name: &str,
    kept: HeadTail,
    incomplete: bool,
) {
    let (mut text, omitted) = kept.finish();
    if incomplete {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(INCOMPLETE_NOTE);
        text.push('\n');
    }
    record[name] = text.into();
    if omitted.is_truncated() {
        record[format!("{name}_omitted_bytes")] = omitted.bytes.into();
    }
}

fn record(printed: Printed, limit: usize) -> serde_json::Value {
    let mut record = serde_json::json!({});
    for (name, bytes) in [("stdout", printed.stdout), ("stderr", printed.stderr)] {
        let mut kept = HeadTail::new(limit);
        kept.push(bytes);
        put_stream(&mut record, name, kept, printed.incomplete);
    }
    if printed.incomplete {
        record[INCOMPLETE_KEY] = true.into();
    }
    if let Some(at) = printed.cut_at_ns {
        record[CUT_AT_KEY] = at.into();
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn read(stdout: &[u8], stderr: &[u8], incomplete: bool) -> Value {
        let main = Printed {
            stdout,
            stderr,
            incomplete,
            cut_at_ns: None,
        };
        let text = output_json(main, &[]);
        assert!(text.len() <= MAX_OUTPUT_JSON_BYTES, "{}", text.len());
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn short_streams_are_kept_whole_and_nothing_else_is_said() {
        assert_eq!(
            read(b"a\nb\n", b"", false),
            serde_json::json!({"stdout": "a\nb\n", "stderr": ""})
        );
    }

    #[test]
    fn the_ends_are_listed_when_they_are_known_and_the_record_still_fits() {
        let main = Printed::default();
        let value = |ends| -> Value {
            serde_json::from_str(&output_json_with(
                main,
                &[],
                ends,
                &KeptHappenings::default(),
            ))
            .unwrap()
        };
        assert!(value(None).get(ENDS_KEY).is_none());
        assert_eq!(value(Some(&[]))[ENDS_KEY], serde_json::json!([]));
        let two = [("db", End::Code(3)), ("check", End::Signal(9))];
        assert_eq!(
            value(Some(&two))[ENDS_KEY],
            serde_json::json!([{"name": "db", "code": 3}, {"name": "check", "signal": 9}])
        );
        let name = "n".repeat(MAX_SERVICE_NAME_BYTES);
        let many = vec![(name.as_str(), End::Code(255)); MAX_ENDS];
        let long = vec![1u8; 200_000];
        let main = Printed {
            stdout: &long,
            ..main
        };
        let text = output_json_with(main, &[], Some(&many), &KeptHappenings::default());
        assert!(text.len() <= MAX_OUTPUT_JSON_BYTES, "{}", text.len());
    }

    #[test]
    fn a_long_stream_keeps_its_start_and_its_end_and_counts_what_it_lost() {
        let long = [b"FIRST\n".as_slice(), &vec![b'x'; 500_000], b"\nLAST\n"].concat();
        let v = read(&long, b"err\n", false);
        let out = v["stdout"].as_str().unwrap();
        assert!(out.starts_with("FIRST\n") && out.ends_with("\nLAST\n"));
        let lost = (long.len() - OUTPUT_STREAM_BYTES) as u64;
        assert_eq!(v["stdout_omitted_bytes"], lost);
        assert!(out.contains(&format!("\n[... {lost} bytes omitted ...]\n")));
        assert_eq!(v["stderr"], "err\n");
        assert!(v.get("stderr_omitted_bytes").is_none());
    }

    #[test]
    fn text_that_grows_when_written_as_json_still_fits_and_keeps_both_ends() {
        let hostile = [b"FIRST".as_slice(), &[1u8; 400_000], b"LAST"].concat();
        let v = read(&hostile, &hostile, false);
        for name in ["stdout", "stderr"] {
            let text = v[name].as_str().unwrap();
            assert!(text.starts_with("FIRST") && text.ends_with("LAST"));
        }
        read(&[0xff; 300_000], &[0xff; 300_000], true);
    }

    #[test]
    fn output_lost_before_it_came_here_is_said_in_both_streams_and_in_the_record() {
        let v = read(b"half", b"", true);
        assert_eq!(v["incomplete"], true);
        assert_eq!(v["stdout"], format!("half\n{INCOMPLETE_NOTE}\n"));
        assert_eq!(v["stderr"], format!("{INCOMPLETE_NOTE}\n"));
    }

    #[test]
    fn the_test_service_is_where_a_reader_that_knows_no_services_looks() {
        let of = |stdout| Printed {
            stdout,
            ..Printed::default()
        };
        let db = Printed {
            incomplete: true,
            ..of(b"db\n")
        };
        let text = output_json(of(b"test\n"), &[("db", db), ("web", of(b"web\n"))]);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((&v["stdout"], &v["stderr"]), (&"test\n".into(), &"".into()));
        assert!(v.get(INCOMPLETE_KEY).is_none(), "only db lost output");
        assert_eq!(v["services"][0]["name"], "db");
        assert_eq!(v["services"][0]["incomplete"], true);
        assert_eq!(
            v["services"][1],
            serde_json::json!({"name": "web", "stdout": "web\n", "stderr": ""})
        );
    }

    #[test]
    fn events_and_faults_stand_beside_the_output_and_are_never_cut() {
        use crate::kept_faults::{KeptEvent, KeptEvents, KeptPlan, MAX_KEPT_EVENTS};
        let event = KeptEvent {
            seq: 1,
            at_ns: 2,
            kind: "end".into(),
            service: Some("db".into()),
            network: None,
            fault: None,
            detail: Some("1".repeat(50)),
        };
        let happenings = KeptHappenings {
            events: Some(KeptEvents {
                list: vec![event; MAX_KEPT_EVENTS],
                lost: 3,
            }),
            faults: Some(KeptPlan::default()),
            order: None,
        };
        let loud = vec![1u8; 400_000];
        let printed = Printed {
            stdout: &loud,
            ..Printed::default()
        };
        let text = output_json_with(printed, &[], None, &happenings);
        assert!(text.len() <= MAX_OUTPUT_JSON_BYTES);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["events"], serde_json::json!(happenings.events));
        assert_eq!(v["faults"], serde_json::json!(happenings.faults));
        assert!(!v["stdout"].as_str().unwrap().is_empty());
        let v: Value = serde_json::from_str(&output_json(printed, &[])).unwrap();
        assert!(v.get("faults").is_none() && v.get("events").is_none());
    }

    #[test]
    fn many_loud_services_fit_and_each_keeps_its_last_line() {
        let loud = [vec![1u8; 200_000], b"LAST\n".to_vec()].concat();
        let printed = Printed {
            stdout: &loud,
            stderr: &loud,
            incomplete: false,
            cut_at_ns: None,
        };
        let text = output_json(printed, &[("s", printed); MAX_SERVICES]);
        assert!(text.len() <= MAX_OUTPUT_JSON_BYTES);
        let v: Value = serde_json::from_str(&text).unwrap();
        for one in v["services"].as_array().unwrap().iter().chain([&v]) {
            assert!(one["stdout"].as_str().unwrap().ends_with("LAST\n"));
        }
    }

    #[test]
    fn failing_trials_the_first_ones_and_a_sample_keep_their_detail() {
        use ReportedVerdict::{Infra, Pass, Violation};
        assert!(keeps_detail(31, 7, Pass, false));
        assert!(!keeps_detail(32, 7, Pass, false));
        assert!(keeps_detail(32, 200, Pass, false));
        assert!(keeps_detail(32, 7, Pass, true));
        assert!(keeps_detail(999, 7, Violation, false) && keeps_detail(999, 7, Infra, false));
    }
}
