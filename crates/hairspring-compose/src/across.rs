//! What can only be said of a project once all its services are known.
use crate::near::near;
use crate::services::Bind;
use hairspring_pack::plan::{Plan, Role, Until};
use std::collections::BTreeMap;
use std::path::Path;

/// Refuses what cannot work, and notes what works in another way than a user would expect.
pub(crate) fn look(
    plan: &Plan,
    binds: &[Bind],
    project_dir: &Path,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    look_at_health(plan, notices)?;
    look_at_names(plan, notices);
    look_at_memory(plan, notices);
    look_at_binds(plan, binds, project_dir, notices);
    Ok(())
}

fn look_at_health(plan: &Plan, notices: &mut Vec<String>) -> Result<(), String> {
    let waited: Vec<(usize, Until)> = plan.services.iter().flat_map(|s| s.after.clone()).collect();
    for (place, service) in plan.services.iter().enumerate() {
        if service.role == Role::Test || service.health.is_some() {
            continue;
        }
        if waited.contains(&(place, Until::Healthy)) {
            return Err(format!(
                "service {}: another service waits until it is healthy, and it has no health check",
                service.name
            ));
        }
        if !waited.contains(&(place, Until::Completed)) {
            notices.push(format!(
                "service {}: has no health check, so it counts as ready as soon as it has started. The machine may then be saved too early",
                service.name
            ));
        }
    }
    Ok(())
}

fn look_at_names(plan: &Plan, notices: &mut Vec<String>) {
    let mut names: BTreeMap<(usize, &str), usize> = BTreeMap::new();
    for net in plan.services.iter().flat_map(|s| &s.nets) {
        for name in &net.names {
            *names.entry((net.network, name)).or_default() += 1;
        }
    }
    for ((network, name), _) in names.iter().filter(|(_, count)| **count > 1) {
        notices.push(format!(
            "several services are called {name} on the network {}: only one of them is found by that name",
            plan.networks[*network]
        ));
    }
}

/// There is no disk, so a limit that is enough with Docker may not be enough here.
fn look_at_memory(plan: &Plan, notices: &mut Vec<String>) {
    for service in plan.services.iter().filter(|s| s.memory.is_some()) {
        notices.push(format!(
            "service {}: has a limit of its memory, and the files it writes count towards it, because all files are in memory. It may need a higher limit than with Docker",
            service.name
        ));
    }
}

/// Two folders of which one is in the other are one set of files for Docker, and two copies here.
fn look_at_binds(plan: &Plan, binds: &[Bind], project_dir: &Path, notices: &mut Vec<String>) {
    let mounts = || plan.services.iter().flat_map(|s| &s.binds);
    let is_written = |index| mounts().any(|m| m.index == index && !m.read_only);
    for (outer, bind) in binds.iter().enumerate() {
        for (inner, other) in binds.iter().enumerate() {
            let is_inside = inner != outer && other.path().starts_with(bind.path());
            if is_inside && (is_written(inner) || is_written(outer)) {
                notices.push(format!(
                    "{} is mounted by itself and as a part of {}. These are separate copies: what a service writes to one is not seen in the other, as it is with Docker",
                    near(project_dir, other.path()),
                    near(project_dir, bind.path())
                ));
            }
        }
    }
}
