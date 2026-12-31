//! Who owns the files of a mounted folder. On Linux that is a number, the same in and out of a container. On a Mac, Docker shows
//! each container the files of the user as its own, and a pack can only say it once for all services.
use crate::folder::Listing;
use crate::near::near;
use crate::services::Bind;
use hairspring_pack::plan::{Mount, Plan, Service};
use std::path::Path;

/// The service that gets the files of a mounted folder: the first that can write to it, or else the first that has it.
fn owner(plan: &Plan, index: usize) -> Option<&Service> {
    let has = |service: &&Service, is_good: fn(&Mount) -> bool| {
        let mut binds = service.binds.iter();
        binds.any(|b| b.index == index && is_good(b))
    };
    let mut services = plan.services.iter();
    let writer = services.find(|s| has(s, |b| !b.read_only));
    writer.or_else(|| plan.services.iter().find(|s| has(s, |_| true)))
}

/// Gives the files that belong to `user`, who packs them, to the service that uses them, and says which other service gets
/// less than it has with Docker on a Mac.
pub(crate) fn give_to_services(
    plan: &Plan,
    binds: &[Bind],
    listings: &mut [Listing],
    user: u32,
    project_dir: &Path,
) -> Vec<String> {
    let mut notices = Vec::new();
    for (index, (bind, listing)) in binds.iter().zip(listings).enumerate() {
        let Some(owner) = owner(plan, index) else {
            continue;
        };
        listing.give(user, owner.uid, owner.gid);
        let has_it = |s: &&Service| s.binds.iter().any(|b| b.index == index);
        let is_other = |s: &&Service| s.uid != owner.uid && s.uid != 0;
        for other in plan.services.iter().filter(has_it).filter(is_other) {
            notices.push(format!(
                "service {}: runs as user {}, but the files in {} belong to user {} here, for service {}. With Docker on a Mac they belong to both, so it may not be able to read or write all of them here",
                other.name,
                other.uid,
                near(project_dir, bind.path()),
                owner.uid,
                owner.name
            ));
        }
    }
    notices
}

#[cfg(test)]
#[path = "owners_tests.rs"]
mod tests;
