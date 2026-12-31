//! A Compose project's image and its judge, each by itself, for `dhyve-user-tool`: the guest's tests can so boot what a run boots
//! and have its console judged as a run judges it.
use crate::compose_errors::start_failure;
use crate::compose_image::check;
use crate::compose_judge::Project;
use crate::compose_log::ComposeLog;
use crate::error::InfraError;
use crate::runlog::LogEnd;
use crate::serial::parse;
use hairspring_engine::verdict::Verdict;
use std::path::Path;

/// Writes `base` and the files of `pack` to `out`. Returns the size of what was added.
pub fn build(base: &Path, out: &Path, pack: &Path, memory_mib: u32) -> Result<u64, InfraError> {
    check(pack)?.build_image(base, out, memory_mib)
}

/// Judges one console that holds the start and the trial. `is_over_time`: it was ended because its time ran out.
pub fn judge(pack: &Path, console: &[u8], is_over_time: bool) -> Result<Verdict, InfraError> {
    let project = Project::new(&check(pack)?, String::new());
    let serial = parse(console, false);
    let log = ComposeLog::of_start(&serial.lines, project.names.len());
    let is_ready = serial.lines.iter().any(|l| l == b"HS_READY");
    match start_failure(&log, &project).filter(|_| !is_ready) {
        Some(e) => Err(e),
        None => project
            .judge_log(&serial, is_over_time, LogEnd::Unchecked, 0)
            .map(|judged| judged.verdict),
    }
}
