//! Reading a trial's kept-output record for the detail view.
//!
//! The record is JSON a worker sent, so nothing in it is trusted: each part is read on its own, and a part that is not
//! the expected shape or size is left out rather than cut or guessed at.
use crate::ingest::are_ends;
use crate::view::{GuestService, OmittedBytes, ScheduleView, ServiceOutput};
use hairspring_engine::kept_faults::{KeptEvents, KeptPlan, EVENTS_KEY, FAULTS_KEY};
use hairspring_engine::kept_order;
use hairspring_engine::kept_output::ENDS_KEY;
use hairspring_engine::output_record::{parts, Part, STREAMS};
use serde_json::Value;

/// Longest text field of a schedule summary that is served.
const MAX_SCHEDULE_FIELD_BYTES: usize = 8 * 1024;

/// What the detail view reads from a kept-output record.
#[derive(Debug, Default)]
pub(crate) struct OutputMeta {
    pub streams: Vec<&'static str>,
    pub omitted: OmittedBytes,
    pub incomplete: bool,
    pub cut_at_ns: Option<u64>,
    pub services: Vec<ServiceOutput>,
    pub schedule: Option<ScheduleView>,
    pub ends: Option<Value>,
    pub events: Option<KeptEvents>,
    pub faults: Option<KeptPlan>,
    pub order: Option<Vec<i64>>,
}

fn text_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)?
        .as_str()
        .filter(|s| s.len() <= MAX_SCHEDULE_FIELD_BYTES)
        .map(str::to_owned)
}

fn schedule(v: &Value) -> Option<ScheduleView> {
    Some(ScheduleView {
        sched_turns: v.get("sched_turns")?.as_u64()?,
        syscalls: v.get("syscalls")?.as_u64()?,
        virttime_elapsed: text_field(v, "virttime_elapsed"),
        timeslice_stats: text_field(v, "timeslice_stats"),
        per_thread_timeslice: text_field(v, "per_thread_timeslice"),
    })
}

fn events(v: &Value) -> Option<KeptEvents> {
    let events: KeptEvents = serde_json::from_value(v.clone()).ok()?;
    events.is_sound().then_some(events)
}

fn faults(v: &Value) -> Option<KeptPlan> {
    let faults: KeptPlan = serde_json::from_value(v.clone()).ok()?;
    faults.is_sound().then_some(faults)
}

fn streams(part: &Part) -> Vec<&'static str> {
    STREAMS.into_iter().filter(|s| part.has(s)).collect()
}

fn omitted(part: &Part) -> OmittedBytes {
    OmittedBytes {
        stdout: part.omitted_bytes("stdout"),
        stderr: part.omitted_bytes("stderr"),
    }
}

fn service(part: &Part) -> Option<ServiceOutput> {
    let id = part.service.as_ref()?;
    Some(ServiceOutput {
        service: id.number,
        guest: GuestService {
            name: id.name.clone(),
        },
        output_streams: streams(part),
        output_omitted_bytes: omitted(part),
        output_incomplete: part.is_incomplete(),
        output_cut_at_ns: part.cut_at_ns(),
    })
}

impl OutputMeta {
    /// An unreadable record reads as one with nothing in it.
    pub(crate) fn read(bytes: &[u8]) -> OutputMeta {
        let Ok(v) = serde_json::from_slice::<Value>(bytes) else {
            return OutputMeta::default();
        };
        let (parts, _) = parts(&v).unwrap_or_default();
        let Some(main) = parts.first() else {
            return OutputMeta::default();
        };
        OutputMeta {
            streams: streams(main),
            omitted: omitted(main),
            incomplete: main.is_incomplete(),
            cut_at_ns: main.cut_at_ns(),
            services: parts.iter().filter_map(service).collect(),
            schedule: v.get("schedule").and_then(schedule),
            ends: v.get(ENDS_KEY).filter(|e| are_ends(e)).cloned(),
            events: v.get(EVENTS_KEY).and_then(events),
            faults: v.get(FAULTS_KEY).and_then(faults),
            order: kept_order::of_record(&v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_is_served_when_it_is_of_these_lines_and_left_out_otherwise() {
        let order = |list: &str| {
            let record = format!(
                r#"{{"stdout":"a\nb\n","services":[{{"name":"db","stdout":"x\n"}}],"order":{list}}}"#
            );
            OutputMeta::read(record.as_bytes()).order
        };
        assert_eq!(order("[0,1,2,1,0,1]"), Some(vec![0, 1, 2, 1, 0, 1]));
        assert_eq!(order("[0,2]"), None);
        assert_eq!(OutputMeta::read(br#"{"stdout":"a"}"#).order, None);
    }

    #[test]
    fn how_services_ended_is_read_when_it_is_sound_and_left_out_otherwise() {
        let ends = |list: &str| {
            let record = format!(r#"{{"stdout":"a","ends":{list}}}"#);
            OutputMeta::read(record.as_bytes()).ends
        };
        let two = r#"[{"name":"db","code":3},{"name":"web","signal":9}]"#;
        assert_eq!(ends(two), serde_json::from_str(two).ok());
        assert_eq!(ends("[]"), Some(serde_json::json!([])));
        for bad in [r#"[{"name":"db"}]"#, r#"[{"name":"db","code":"x"}]"#, "7"] {
            assert_eq!(ends(bad), None, "{bad}");
        }
    }
}
