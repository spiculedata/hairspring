//! What a run of a Compose project says when its services do not get as far as the save, or a trial could not be started. They
//! are errors of the run and never findings: no seed has run, and each message about the start says so.
use crate::compose_judge::{code_text, Project};
use crate::compose_log::{ComposeLog, ServiceFailure};
use crate::error::{InfraError, InfraKind};
use crate::host::ENV_COMPOSE_INITRD;
use crate::ready_errors::tail_of;
use hairspring_engine::config::DHYVE_MAX_READY_TIMEOUT_SECS;

const NO_SEED: &str = "No seed was run; this is not a finding.";
/// What to do about a service that did its work and ended, when no other service says that it waits for that.
const ONE_SHOT: &str = " If it is meant to do one job and end, name it in the `depends_on` of the service that needs it, with `condition: service_completed_successfully`, and pack the project again.";
/// What the supervisor reports for a health check that took longer than it may.
const CHECK_TOO_LONG: i32 = 124;
/// And for one whose program could not be started.
const CHECK_NOT_STARTED: i32 = 125;
/// Numbers of Linux errors, as the guest reports them.
const NOT_THERE: i32 = 2;
const WRONG_FORMAT: i32 = 8;
const NOT_ALLOWED: i32 = 13;

/// A string that only the image for Compose projects holds: the line its supervisor writes when a service cannot start.
pub(crate) const SUPERVISOR_MARK: &[u8] = b"HS_SVC_FAIL";

pub(crate) fn no_base_image() -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("kind = \"compose\" needs a guest image of its own. Set {ENV_COMPOSE_INITRD} to the file initrd-compose.cpio, which `guest/dhyve/get_guest_image.sh --compose` makes."),
    )
}

pub(crate) fn wrong_base_image() -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The guest image that {ENV_COMPOSE_INITRD} names cannot run the services of a Compose project. Use the file initrd-compose.cpio, which `guest/dhyve/get_guest_image.sh --compose` makes."),
    )
}

pub(crate) fn base_image_without_faults() -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The guest image that {ENV_COMPOSE_INITRD} names cannot carry out faults. Build initrd-compose.cpio again from this version of Hairspring, or turn the faults of this target off. No service was started."),
    )
}

pub(crate) fn base_image_without_new_faults() -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The guest image that {ENV_COMPOSE_INITRD} names cannot take the faults of a new seed in the middle of a trial. Build initrd-compose.cpio again from this version of Hairspring with `--branch-points`, or turn the faults or the `branch_points` of this target off. No service was started."),
    )
}

pub(crate) fn base_image_without_partitions() -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The guest image that {ENV_COMPOSE_INITRD} names cannot split the services into two groups. Build initrd-compose.cpio again from this version of Hairspring, or take `partition` out of the `kinds` of this target's faults. No service was started."),
    )
}

/// `text`, and the end of what the service printed, in the length that a message may have.
fn with_output(text: String, log: &ComposeLog, project: &Project, service: usize) -> InfraError {
    let heading = format!(" The last output of {}: ", project.names[service]);
    let output = &log.services[service].output;
    let tail = tail_of(output, text.chars().count(), &heading)
        .unwrap_or_else(|| format!(" {} printed nothing.", project.names[service]));
    InfraError::new(InfraKind::Compose, format!("{text}{tail}"))
}

fn check_text(code: i32) -> String {
    match code {
        CHECK_TOO_LONG => "Its health check took longer than it may.".into(),
        CHECK_NOT_STARTED => "Its health check could not be started.".into(),
        code => format!("Its health check last ended with {code}."),
    }
}

/// Why the program of a service did not start, for the numbers that mostly have one cause.
fn cause_text(failure: &ServiceFailure) -> String {
    match (failure.what.as_str(), failure.number) {
        ("exec", NOT_THERE) => {
            "its program is not in its image, or needs an interpreter or a loader that is not"
                .into()
        }
        ("exec", WRONG_FORMAT) => "its program is not one for linux/amd64".into(),
        ("exec", NOT_ALLOWED) => "its user may not run its program".into(),
        ("setup-memory", _) => {
            "the first files of its volumes do not fit its memory limit. Files are in memory here: raise its `mem_limit`"
                .into()
        }
        ("etc-readonly", _) => {
            "its /etc cannot be written to and does not have the files `hosts`, `hostname` and `resolv.conf`, which the guest fills in. Make them part of what is mounted there"
                .into()
        }
        ("run-readonly", _) => {
            "its /run cannot be written to and has no folder `hairspring`, where the guest puts the seed. Make an empty folder `hairspring` part of what is mounted there"
                .into()
        }
        ("cwd", _) => format!(
            "its working directory cannot be used (error {})",
            failure.number
        ),
        (what, number) => format!("step {what} failed with error {number}"),
    }
}

fn of_service(
    failure: &ServiceFailure,
    stage: &str,
    log: &ComposeLog,
    project: &Project,
) -> InfraError {
    let n = failure.service;
    let name = &project.names[n];
    let text = match stage {
        "service-unhealthy" => {
            let said = log.services[n].check_output.last();
            let said = said.map(|l| {
                let line = crate::user_judge::shown_up_to(&String::from_utf8_lossy(l), 100);
                format!(" The check said: \"{line}\".")
            });
            format!(
                "Service {name} never became healthy. {NO_SEED} {}{}",
                check_text(failure.number),
                said.unwrap_or_default()
            )
        }
        "service-ended" => format!(
            "Service {name} ended with {} before all services were ready. {NO_SEED}{}",
            code_text(failure.number),
            if failure.number == 0 { ONE_SHOT } else { "" }
        ),
        "oom-before-ready" => format!(
            "The guest ran out of memory before the services were ready, and service {name} lost a process. {NO_SEED} Raise `memory_mib`, or make the services use less."
        ),
        _ => format!("Service {name} could not be started: {}. {NO_SEED}", cause_text(failure)),
    };
    with_output(text, log, project, n)
}

/// The sentence for a failure that is not one service's.
fn of_guest(stage: &str, number: &str) -> String {
    let versions = "The pack and the guest image are not of one version: pack the project again and build the guest image again, both from this version of Hairspring.";
    let image = format!(
        "The guest image that {ENV_COMPOSE_INITRD} names may not belong to the kernel of this host's settings."
    );
    match stage {
        "oom-before-ready" => format!(
            "The guest ran out of memory before the services were ready. {NO_SEED} Raise `memory_mib`, or make the services use less."
        ),
        "tree" | "unpack" => format!(
            "The guest did not unpack all the files of the services (stage {stage}, error {number}). {NO_SEED} A larger `memory_mib` may do."
        ),
        "ready-mode" | "plan-read" => {
            format!("The guest did not find the plan of the services (stage {stage}, error {number}). {NO_SEED} {versions}")
        }
        stage if stage.starts_with("plan-") => format!(
            "The guest did not take the plan of the services (stage {stage}, line {number}). {NO_SEED} {versions}"
        ),
        "faults-kernel" => {
            let number: u32 = number.parse().unwrap_or(0);
            let found = match (number / 1000, number % 1000) {
                (0, _) => String::new(),
                (major, minor) => format!(", and it has {major}.{minor}"),
            };
            format!("The guest needs Linux 6.7 or later for faults{found}: an older one would lose other packets in every run. {NO_SEED} Take the kernel that the guest image was made for, or leave the faults out.")
        }
        "faults-pipe" => format!(
            "The guest could not make `/dev/hs` in the service with the test (error {number}). {NO_SEED} If the project mounts something there, pack it again: the packer now says so."
        ),
        "modules" | "cgroup" | "network" => format!(
            "The guest could not make what the services run in (stage {stage}, error {number}). {NO_SEED} {image}"
        ),
        _ => format!(
            "The services could not be started in the guest (stage {stage}, error {number}). {NO_SEED}"
        ),
    }
}

/// The error for a start that the supervisor gave up; None when it did not.
pub(crate) fn start_failure(log: &ComposeLog, project: &Project) -> Option<InfraError> {
    let (stage, number) = log.launch_failure.as_ref()?;
    Some(match &log.service_failure {
        Some(failure) => of_service(failure, stage, log, project),
        None => InfraError::new(InfraKind::Compose, of_guest(stage, number)),
    })
}

/// The text for a trial in which the guest could not go on after the save; None when it did. A service that failed is enough:
/// the line after it can be lost.
pub(crate) fn trial_failure(log: &ComposeLog, project: &Project) -> Option<String> {
    if let Some(failure) = &log.service_failure {
        return Some(format!(
            "service {} could not be started after the save: {}",
            project.names[failure.service],
            cause_text(failure)
        ));
    }
    let (stage, number) = log.launch_failure.as_ref()?;
    Some(match stage.as_str() {
        "faults-clock" => format!(
            "the guest's clock cannot go back as far as fault {number} asks, because the guest has no date of its own. Leave the kind `clock` out"
        ),
        "faults-ask" => "the test wrote something else than the line `quiet` or `go` to /dev/hs/faults".to_string(),
        _ => format!("the guest could not go on after the save (stage {stage}, error {number})"),
    })
}

/// The services that were waited for, and the one of them to show the output of.
fn waited_for(log: &ComposeLog, project: &Project) -> (String, Option<usize>) {
    let mut waiting = Vec::new();
    let mut shown = None;
    for (n, service) in log
        .services
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != project.test)
    {
        let name = &project.names[n];
        if !service.started {
            waiting.push(format!("{name} (not started)"));
        } else if project.has_check[n] && service.last_check != Some(0) {
            let check = match service.last_check {
                Some(code) => format!("health check: {code}"),
                None => "no health check has ended".into(),
            };
            waiting.push(format!("{name} ({check})"));
            shown.get_or_insert(n);
        } else if !project.has_check[n]
            && service.end.is_none()
            && (service.waited_for || project.is_job[n])
        {
            waiting.push(format!("{name} (has not ended yet)"));
            shown.get_or_insert(n);
        }
    }
    let running = |n: &usize| log.services[*n].started && *n != project.test;
    let shown = shown.or_else(|| (0..log.services.len()).rev().find(running));
    let text = match waiting.is_empty() {
        true => String::new(),
        false => format!(" Still waiting for: {}.", waiting.join(", ")),
    };
    (text, shown)
}

fn not_ready(text: String, log: &ComposeLog, project: &Project) -> InfraError {
    let (waiting, shown) = waited_for(log, project);
    let text = format!("{text}{waiting}");
    match shown {
        Some(service) => with_output(text, log, project, service),
        None => InfraError::new(InfraKind::Compose, text),
    }
}

/// The error for services that were not all ready before the time ran out.
pub(crate) fn not_ready_in_time(secs: u64, log: &ComposeLog, project: &Project) -> InfraError {
    let text = format!(
        "The services were not ready within {secs} seconds from power-on. {NO_SEED} If they are only slow, raise `ready_timeout_secs` (at most {DHYVE_MAX_READY_TIMEOUT_SECS})."
    );
    not_ready(text, log, project)
}

/// The error for services that were not all ready when a log of the VM was full. `log` is None when it was the console, which
/// is then too long to read back.
pub(crate) fn not_ready_log_full(
    waited: u64,
    log: Option<&ComposeLog>,
    project: &Project,
) -> InfraError {
    let which = if log.is_some() { "VM's" } else { "console" };
    let text = format!(
        "The services were not ready within {waited} seconds, when the {which} log was full. {NO_SEED} Make them print less, or be ready sooner; a larger `ready_timeout_secs` gives the VM's log more room."
    );
    match log {
        Some(log) => not_ready(text, log, project),
        None => InfraError::new(InfraKind::Compose, text),
    }
}

/// What a run says while it waits, which can take minutes.
pub(crate) fn waiting_text(elapsed_secs: u64, limit_secs: u64) -> String {
    format!("waiting for the services to be ready: {elapsed_secs} s so far, up to {limit_secs} s")
}

#[cfg(test)]
#[path = "compose_errors_tests.rs"]
mod tests;
