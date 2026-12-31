//! Reading a trial's kept-output record for the detail view.
//!
//! The record is JSON a worker sent, so nothing in it is trusted: each part is read on its own, and a part that is not
//! the expected shape or size is left out rather than cut or guessed at.
use crate::view::{GuestService, OmittedBytes, ScheduleView, ServiceOutput};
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
    pub services: Vec<ServiceOutput>,
    pub schedule: Option<ScheduleView>,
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
            services: parts.iter().filter_map(service).collect(),
            schedule: v.get("schedule").and_then(schedule),
        }
    }
}
