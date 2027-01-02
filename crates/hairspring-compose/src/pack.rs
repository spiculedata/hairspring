//! `hairspring compose pack`: puts a project that can be taken into one file. The order is chosen so that a project that cannot
//! be packed is refused before a container is created, and so that nothing is left behind.
use crate::container;
use crate::docker::{self, Request};
use crate::engine;
use crate::export::{self, Contents};
use crate::folder::{self, Listing};
use crate::image::{self, Image, Wanted};
use crate::near::near;
use crate::owners::give_to_services;
use crate::parts::Packer;
use crate::report::clean;
use crate::room::{self, Count, Part, Room};
use crate::services::{self, Bind, Built, Source};
use crate::user;
use crate::work::{new_file, Work};
use hairspring_core::environment::sha256_file;
use hairspring_pack::image_member;
use hairspring_pack::manifest::{Manifest, ServiceImage};
use hairspring_pack::plan::{self, Plan};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const SHOWN_NAMES: usize = 5;

/// What to pack and where to.
pub struct Order<'a> {
    pub request: &'a Request,
    /// The project as Docker printed it, with no key refused by [`crate::check`].
    pub project: &'a Value,
    /// The service that is the test.
    pub test: &'a str,
    /// The file to write. It must not exist.
    pub output: &'a Path,
    /// What the user was told already. It goes into the pack, before what is found here.
    pub notices: Vec<String>,
}

/// What was packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    pub services: usize,
    pub images: usize,
    /// The files as the guest holds them, in whole pages.
    pub bytes: u64,
    /// The least `memory_mib` that holds the files.
    pub memory: u32,
    /// The parts that take the most, with what they take.
    pub largest: String,
    /// What was found while packing.
    pub notices: Vec<String>,
}

/// One image, and its files once they are in the work folder.
struct Exported {
    member: String,
    path: PathBuf,
    contents: Contents,
}

pub(crate) fn io(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

pub(crate) fn go_on(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::SeqCst) {
        return Err("interrupted".into());
    }
    Ok(())
}

/// The folder to work in, which is that of the pack. An error when the pack is there already.
fn folder_for(output: &Path) -> Result<PathBuf, String> {
    let shown = clean(&output.display().to_string());
    if output.symlink_metadata().is_ok() {
        return Err(format!(
            "{shown} is there already, and this command does not write over a file"
        ));
    }
    let folder = match output.parent() {
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
        None => return Err(format!("{shown} is not a name for a file")),
    };
    folder
        .canonicalize()
        .map_err(|e| format!("the folder of {shown} cannot be used: {e}"))
}

/// The images of all services, each once. The number is its place among the images. Every image that is missing is named.
fn find_images(
    order: &Order,
    stop: &AtomicBool,
) -> Result<BTreeMap<String, (usize, Image)>, String> {
    let services = order.project["services"].as_object();
    let mut wanted: BTreeMap<Wanted, Vec<&str>> = BTreeMap::new();
    for (name, service) in services.into_iter().flatten() {
        let image = image::wanted(order.project, name, service);
        let image = image.map_err(|why| format!("service {}: {why}", clean(name)))?;
        wanted.entry(image).or_default().push(name);
    }
    let (mut images, mut ids, mut missing) = (BTreeMap::new(), Vec::new(), Vec::new());
    for (wanted, names) in &wanted {
        go_on(stop)?;
        let image = match image::find(wanted, stop) {
            Ok(image) => image,
            Err(why) => {
                let services = if names.len() == 1 {
                    "service"
                } else {
                    "services"
                };
                missing.push(format!("{services} {}: {why}", names.join(", ")));
                continue;
            }
        };
        let place = ids.iter().position(|id| *id == image.id);
        let place = place.unwrap_or(ids.len());
        if place == ids.len() {
            ids.push(image.id.clone());
        }
        for name in names {
            images.insert((*name).to_string(), (place, image.clone()));
        }
    }
    if !missing.is_empty() {
        return Err(missing.join("\nerror: "));
    }
    Ok(images)
}

/// Reads the files of one image into the work folder.
fn export_image(
    image: &Image,
    number: usize,
    work: &Work,
    room: &mut Room,
    stop: &AtomicBool,
) -> Result<Exported, String> {
    let named = |why: String| format!("the image {}: {why}", image.reference);
    let path = work.path(&format!("image-{number}"));
    let out = new_file(&path).map_err(io("cannot write"))?;
    let contents = container::with(image, &work.mark, number, |id| {
        engine::stream("export", &["export", "--", id], stop, |pipe| {
            export::convert(pipe, &out, image.created, &image.config.working_dir, room)
        })
    })
    .map_err(named)?;
    let sha256 = sha256_file(&path).map_err(io("cannot read back an image"))?;
    Ok(Exported {
        member: image_member(&sha256),
        path,
        contents,
    })
}

/// Names a few files and counts the rest.
fn some_of(names: &[String]) -> String {
    let shown = names[..names.len().min(SHOWN_NAMES)].join(", ");
    match names.len().saturating_sub(SHOWN_NAMES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

fn image_notices(image: &Image, contents: &Contents) -> Vec<String> {
    let mut notices = Vec::new();
    if !contents.left_out.is_empty() {
        notices.push(format!(
            "image {}: left out, because a device or FIFO cannot be packed (the guest makes its own /dev): {}",
            image.reference,
            some_of(&contents.left_out)
        ));
    }
    if !contents.capabilities.is_empty() {
        notices.push(format!(
            "image {}: these files lose their file capabilities, so a service that is not root may not be able to do what they allow, such as send raw network packets: {}",
            image.reference,
            some_of(&contents.capabilities)
        ));
    }
    notices
}

/// Fills in who each service runs as, which needs the accounts of its image.
fn find_users(built: &mut Built, exported: &[Exported]) -> Result<(), String> {
    for (service, user) in built.plan.services.iter_mut().zip(&built.users) {
        let named = |why| format!("service {}: {why}", service.name);
        let image = &exported[service.image];
        let read = |name| image.contents.text(&image.path, name).map_err(named);
        let who = user::who(user, &read("etc/passwd")?, &read("etc/group")?).map_err(named)?;
        (service.uid, service.gid, service.groups) = (who.uid, who.gid, who.groups);
        // An empty one counts as none.
        service.env.retain(|v| v != "HOME=");
        if !service.env.iter().any(|v| v.starts_with("HOME=")) {
            service.env.push(format!("HOME={}", who.home));
        }
    }
    Ok(())
}

/// The secrets and configs that their service cannot read. With Docker a file has the owner that it has on this computer.
fn unreadable_files(plan: &Plan, sources: &[Source]) -> Vec<String> {
    let mut notices = Vec::new();
    for service in plan.services.iter().filter(|s| s.uid != 0) {
        for file in &service.files {
            let is_group = service.gid == file.gid || service.groups.contains(&file.gid);
            let bit = match (service.uid == file.uid, is_group) {
                (true, _) => 0o400,
                (_, true) => 0o040,
                _ => 0o004,
            };
            if file.mode & bit == 0 && matches!(sources[file.index], Source::File(_)) {
                notices.push(format!(
                    "service {}: runs as user {}, which may not read {}: its file has the mode {:04o}, and in the service it belongs to user {}. Make the file readable for all",
                    service.name, service.uid, file.path, file.mode, file.uid
                ));
            }
        }
    }
    notices
}

/// A pack that is written into a folder that a service mounts is in the next pack.
fn output_inside(folder: &Path, project_dir: &Path, binds: &[Bind]) -> Option<String> {
    let bind = binds.iter().find(|b| folder.starts_with(b.path()))?;
    Some(format!(
        "the pack is written into {}, which a service mounts, so the next pack will hold this one. Write it to a folder that no service mounts",
        near(project_dir, bind.path())
    ))
}

/// What the volumes hold at the start: a copy of what their image has at that place. It takes room of its own in the guest.
fn volume_room(plan: &Plan, exported: &[Exported]) -> Count {
    let mut seen = BTreeSet::new();
    let mut count = Count::default();
    for service in &plan.services {
        for volume in service.volumes.iter().filter(|v| seen.insert(v.index)) {
            let (bytes, entries) = exported[service.image].contents.below(&volume.path);
            count.bytes += bytes;
            count.entries += entries;
        }
    }
    count
}

fn list_binds(binds: &[Bind], room: &mut Room, stop: &AtomicBool) -> Result<Vec<Listing>, String> {
    let list = |bind: &Bind| match bind {
        Bind::Path(path) => folder::list(path, room, stop),
        Bind::Missing(_) => folder::empty(room),
    };
    binds.iter().map(list).collect()
}

fn check_test(order: &Order) -> Result<(), String> {
    let services = order.project["services"].as_object();
    if services.is_some_and(|s| s.contains_key(order.test)) {
        return Ok(());
    }
    let names: Vec<String> = services
        .into_iter()
        .flatten()
        .map(|(n, _)| clean(n))
        .collect();
    Err(format!(
        "there is no service {} for --test. The services are: {}. One that has a profile needs --profile too",
        clean(order.test),
        names.join(", ")
    ))
}

/// The images in the order of their numbers, each number once.
fn by_number(images: &BTreeMap<String, (usize, Image)>) -> Vec<&Image> {
    let once: BTreeMap<usize, &Image> = images.values().map(|(n, image)| (*n, image)).collect();
    once.into_values().collect()
}

/// Packs the project. `progress` is told what is being done, one line at a time.
pub fn pack(
    order: &Order,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(&str),
) -> Result<Packed, String> {
    let folder = folder_for(order.output)?;
    check_test(order)?;
    let project_dir = docker::project_dir(order.request);
    let project_dir = project_dir.canonicalize().unwrap_or(project_dir);
    let images = find_images(order, stop)?;
    let mut built = services::build(order.project, &project_dir, order.test, &images)?;
    let mut room = Room::default();
    let mut listings = list_binds(&built.binds, &mut room, stop)?;
    let work = Work::new(&folder).map_err(io("cannot make a folder beside the pack"))?;
    let images = by_number(&images);
    let mut exported = Vec::new();
    let mut parts = vec![("the mounted folders".to_string(), room.count().bytes)];
    for (number, image) in images.iter().enumerate() {
        go_on(stop)?;
        let (at, of) = (number + 1, images.len());
        progress(&format!("reading image {at} of {of}: {}", image.reference));
        let before = room.count().bytes;
        let read = export_image(image, number, &work, &mut room, stop);
        exported.push(read.map_err(|why| room::explained(why, &room, &parts))?);
        parts.push((clean(&image.reference), room.count().bytes - before));
    }
    find_users(&mut built, &exported)?;
    if cfg!(target_os = "macos") {
        // The folder that this command has just made belongs to the user who runs it.
        let user = work.path("").metadata();
        let user = user
            .map_err(io("cannot look at the folder beside the pack"))?
            .uid();
        let given = give_to_services(&built.plan, &built.binds, &mut listings, user, &project_dir);
        built.notices.extend(given);
    }
    let unreadable = unreadable_files(&built.plan, &built.files);
    built.notices.extend(unreadable);
    built
        .notices
        .extend(output_inside(&folder, &project_dir, &built.binds));
    let read = WasRead {
        project_dir,
        built,
        images,
        exported,
        listings,
        room,
        parts,
    };
    finish(order, stop, &work, read)
}

/// All that was read from the images and folders.
struct WasRead<'a> {
    project_dir: PathBuf,
    built: Built,
    images: Vec<&'a Image>,
    exported: Vec<Exported>,
    listings: Vec<Listing>,
    room: Room,
    /// What the mounted folders and each image take.
    parts: Vec<Part>,
}

impl WasRead<'_> {
    fn notices(&self) -> Vec<String> {
        let mut notices = self.built.notices.clone();
        for (image, exported) in self.images.iter().zip(&self.exported) {
            notices.extend(image_notices(image, &exported.contents));
        }
        let left_out = self.listings.iter().flat_map(|l| &l.left_out);
        let left_out: Vec<String> = left_out.map(|p| near(&self.project_dir, p)).collect();
        if !left_out.is_empty() {
            notices.push(format!(
                "left out of a mounted folder, because a socket, device or FIFO cannot be packed: {}",
                some_of(&left_out)
            ));
        }
        notices
    }
}

/// Writes the pack from what was read.
fn finish(
    order: &Order,
    stop: &AtomicBool,
    work: &Work,
    mut read: WasRead,
) -> Result<Packed, String> {
    let notices = read.notices();
    let of_volumes = volume_room(&read.built.plan, &read.exported);
    let members = one_member_each(&mut read.built.plan, &read.exported);
    let mut packer = Packer {
        order,
        work,
        stop,
        parts: Vec::new(),
    };
    let text = read.built.plan.to_text()?;
    packer.add_bytes(plan::NAME.into(), "plan", text.as_bytes())?;
    for image in &members {
        packer.add(image.member.clone(), image.path.clone())?;
    }
    packer.add_binds(&read.listings)?;
    packer.add_files(&read.built.files, &mut read.room)?;
    let copies = "the copies that volumes start with".to_string();
    read.parts.push((copies, of_volumes.bytes));
    let memory = room::memory(&read.room, of_volumes);
    let memory = memory.ok_or("the services' files, with the copies that their volumes start with, do not fit the largest `memory_mib`")
        .map_err(|why| format!("{why}. The largest: {}", room::largest(&read.parts)))?;
    let manifest = Manifest {
        members: packer.parts.iter().map(|p| p.member.clone()).collect(),
        notices: [order.notices.clone(), notices.clone()].concat(),
        services: service_images(order, &read.built.plan, &members),
        test: order.test.to_string(),
    };
    packer.write(&manifest.to_json())?;
    Ok(Packed {
        services: read.built.plan.services.len(),
        images: members.len(),
        bytes: read.room.count().bytes + of_volumes.bytes,
        memory,
        largest: room::largest(&read.parts),
        notices,
    })
}

/// Two images can have the same files and other settings. Such files are packed once, and the plan is changed to say so.
fn one_member_each<'a>(plan: &mut Plan, exported: &'a [Exported]) -> Vec<&'a Exported> {
    let mut members: Vec<&Exported> = Vec::new();
    let mut place = Vec::new();
    for image in exported {
        let found = members.iter().position(|m| m.member == image.member);
        place.push(found.unwrap_or(members.len()));
        if found.is_none() {
            members.push(image);
        }
    }
    for service in &mut plan.services {
        service.image = place[service.image];
    }
    members
}

fn service_images(order: &Order, plan: &Plan, members: &[&Exported]) -> Vec<ServiceImage> {
    let image = |name: &str| {
        let service = &order.project["services"][name];
        image::wanted(order.project, name, service).map_or_else(|_| String::new(), |w| w.reference)
    };
    plan.services
        .iter()
        .map(|service| ServiceImage {
            service: service.name.clone(),
            image: image(&service.name),
            member: members[service.image].member.clone(),
        })
        .collect()
}
