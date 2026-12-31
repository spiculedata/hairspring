//! `kind = "compose"`: a Docker Compose project that `hairspring compose pack` put into one file, run as one target.
use super::{
    check_branch_limit, check_memory, check_ready_timeout_bounds, check_trial_timeout, ConfigError,
    RawTarget, TargetKind, DHYVE_BACKEND_ID,
};
use std::num::NonZeroU16;

/// The backends that can run a `compose` target, by id.
pub const COMPOSE_BACKENDS: [&str; 1] = [DHYVE_BACKEND_ID];

/// The first key in `raw` that a compose target does not take. The pack says what each service runs, so nothing here may say
/// it a second time.
fn foreign_key(raw: &RawTarget) -> Option<&'static str> {
    [
        (raw.sim.is_some(), "sim"),
        (raw.module.is_some(), "module"),
        (raw.command.is_some(), "command"),
        (!raw.env.is_empty(), "env"),
        (raw.cwd.is_some(), "cwd"),
        (raw.rootfs.is_some(), "rootfs"),
        (!raw.hermit_args.is_empty(), "hermit_args"),
        (raw.heuristic.is_some(), "heuristic"),
        (raw.sticky_permille.is_some(), "sticky_permille"),
        (raw.chaos, "chaos"),
        (raw.max_timeslice_ns.is_some(), "max_timeslice_ns"),
        (raw.skid_margin.is_some(), "skid_margin"),
        (raw.hang_is_violation.is_some(), "hang_is_violation"),
        (raw.parallelism.is_some_and(|n| n != 1), "parallelism"),
        (raw.pass_env.is_some(), "pass_env"),
        (raw.checkpoint_at.is_some(), "checkpoint_at"),
        (raw.branch_points.is_some(), "branch_points"),
    ]
    .into_iter()
    .find_map(|(is_set, key)| is_set.then_some(key))
}

/// Messages never repeat a value from the file.
pub(super) fn convert(name: &str, raw: RawTarget) -> Result<TargetKind, ConfigError> {
    let refuse = |why: String| ConfigError::Invalid(format!("target `{name}`: {why}"));
    let known = COMPOSE_BACKENDS.join(", ");
    let backend = match raw.backend.as_deref() {
        Some(id) if COMPOSE_BACKENDS.contains(&id) => id.to_string(),
        Some(_) => {
            return Err(refuse(format!(
                "this `backend` cannot run kind = \"compose\"; the backends that can: {known}"
            )))
        }
        None => {
            return Err(refuse(format!(
                "kind = \"compose\" needs `backend`; the backends that can run it: {known}"
            )))
        }
    };
    if let Some(key) = foreign_key(&raw) {
        return Err(refuse(match key {
            "checkpoint_at" => "`checkpoint_at` is not a choice for kind = \"compose\": every seed starts from the services once they are ready".into(),
            "branch_points" => "`branch_points` is not there yet for kind = \"compose\": no other seeds can be run from a moment inside one of its trials".into(),
            "parallelism" => "`parallelism` is not used by the `dhyve` backend, so it must be 1".into(),
            _ => format!("`{key}` is not used by kind = \"compose\"; the pack holds what each service runs"),
        }));
    }
    check_memory(name, raw.memory_mib)?;
    check_branch_limit(name, raw.branch_limit)?;
    check_trial_timeout(name, raw.trial_timeout_secs)?;
    check_ready_timeout_bounds(name, raw.ready_timeout_secs)?;
    let pack = raw.pack.filter(|pack| !pack.is_empty());
    let pack = pack.ok_or_else(|| {
        refuse(
            "kind = \"compose\" needs `pack`, the file that `hairspring compose pack` wrote".into(),
        )
    })?;
    Ok(TargetKind::Compose {
        backend,
        pack,
        memory_mib: raw.memory_mib,
        branch_limit: raw.branch_limit,
        trial_timeout_secs: raw.trial_timeout_secs,
        // Checked above to be from 1 to 3600, so it fits.
        ready_timeout_secs: raw
            .ready_timeout_secs
            .and_then(|s| u16::try_from(s).ok())
            .and_then(NonZeroU16::new),
    })
}
