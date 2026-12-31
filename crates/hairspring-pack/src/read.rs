//! Reads a pack and checks all of it: the manifest, the plan, the hash of every member and every entry of every archive. A pack
//! comes from another computer, so nothing in it is believed. What is found is handed on as it is read; nobody may use it
//! before [`read`] has returned without an error.
use crate::cpio::read::{Head, Reader as Archive};
use crate::manifest::{self, Manifest, Member};
use crate::plan::{self, Plan, Role, Service, MAX_PLAN_BYTES};
use crate::{bind_member, file_member, image_member, tar, BIND_ENTRY, MAX_SECRET_BYTES};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Read;

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Which archive an entry is in. The number is the one the plan has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tree {
    Image(usize),
    Bind(usize),
}

/// Told of everything in a pack, in the order of the pack. An error ends the reading.
pub trait Visit {
    fn plan(&mut self, manifest: &Manifest, plan: &Plan, text: &str) -> Result<(), String>;
    /// `data` holds the bytes of a file. They need not be read.
    fn entry(&mut self, tree: Tree, head: &Head, data: &mut dyn Read) -> Result<(), String>;
    /// A secret or config.
    fn file(&mut self, index: usize, bytes: &[u8]) -> Result<(), String>;
}

/// Works out the hash and the length of what is read through it.
struct Hashed<R> {
    source: R,
    hash: Sha256,
    bytes: u64,
}

impl<R: Read> Read for Hashed<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let got = self.source.read(buffer)?;
        self.hash.update(&buffer[..got]);
        self.bytes += got as u64;
        Ok(got)
    }
}

fn io(e: std::io::Error) -> String {
    format!("it could not be read: {e}")
}

/// The bytes of the member `name`, which must be the next one and of at most `most` bytes.
fn small<R: Read>(pack: &mut tar::Reader<R>, name: &str, most: u64) -> Result<Vec<u8>, String> {
    let size = open(pack, name)?;
    if size > most {
        return Err(format!("{name} in it is too long"));
    }
    let mut bytes = Vec::new();
    pack.take(size).read_to_end(&mut bytes).map_err(io)?;
    Ok(bytes)
}

/// Goes to the next member, which must be the file `name`. Its size.
fn open<R: Read>(pack: &mut tar::Reader<R>, name: &str) -> Result<u64, String> {
    match pack.next_entry()? {
        Some(entry) if entry.name == name.as_bytes() => match entry.kind {
            tar::Kind::File { size } => Ok(size),
            _ => Err(format!("{name} in it is not a file")),
        },
        _ => Err(format!("{name} is not where it should be in it")),
    }
}

/// Reads the member with `use_it` and compares it with the manifest.
fn member<R: Read>(
    pack: &mut tar::Reader<R>,
    listed: &Member,
    use_it: impl FnOnce(&mut dyn Read) -> Result<(), String>,
) -> Result<(), String> {
    let size = open(pack, &listed.name)?;
    let mut hashed = Hashed {
        source: pack.take(size),
        hash: Sha256::new(),
        bytes: 0,
    };
    use_it(&mut hashed)?;
    std::io::copy(&mut hashed, &mut std::io::sink()).map_err(io)?;
    is_listed(listed, hashed.bytes, hashed.hash)
}

fn is_listed(listed: &Member, bytes: u64, hash: Sha256) -> Result<(), String> {
    if (bytes, hex(hash).as_str()) != (listed.size, listed.sha256.as_str()) {
        return Err(format!(
            "{} in it is not what the manifest says",
            listed.name
        ));
    }
    Ok(())
}

/// How many images, binds and files there are. The names of the members say so, and must be the ones the packer gives.
fn count_members(manifest: &Manifest) -> Result<[usize; 3], String> {
    let mut members = manifest.members.iter().skip(1).peekable();
    let is_plan_first = manifest
        .members
        .first()
        .is_some_and(|m| m.name == plan::NAME);
    let mut counts = [0; 3];
    for (kind, count) in counts.iter_mut().enumerate() {
        while members
            .next_if(|member| {
                member.name
                    == match kind {
                        0 => image_member(&member.sha256),
                        1 => bind_member(*count),
                        _ => file_member(*count),
                    }
            })
            .is_some()
        {
            *count += 1;
        }
    }
    if !is_plan_first || members.next().is_some() {
        return Err("its manifest names a member that this version does not know".into());
    }
    Ok(counts)
}

/// The manifest and the plan say the same, and the plan names nothing that is not there.
fn compare(manifest: &Manifest, plan: &Plan, counts: [usize; 3]) -> Result<(), String> {
    let [images, binds, files] = counts;
    let is_there = |place: usize| {
        let service = &plan.services[place];
        service.image < images
            && service.binds.iter().all(|b| b.index < binds)
            && service.files.iter().all(|f| f.index < files)
    };
    let used = |indexes: fn(&Service) -> Vec<usize>| -> BTreeSet<usize> {
        plan.services.iter().flat_map(indexes).collect()
    };
    let is_said = |place: usize| {
        let (service, said) = (&plan.services[place], &manifest.services[place]);
        service.name == said.service
            && manifest.members[1 + service.image].name == said.member
            && (service.role == Role::Test) == (service.name == manifest.test)
    };
    let places = 0..plan.services.len();
    if manifest.services.len() != plan.services.len()
        || !places.clone().all(is_there)
        || !places.clone().all(is_said)
    {
        return Err("its plan and its manifest do not say the same".into());
    }
    let counts_used = [
        used(|s| vec![s.image]).len(),
        used(|s| s.binds.iter().map(|b| b.index).collect()).len(),
        used(|s| s.files.iter().map(|f| f.index).collect()).len(),
    ];
    if counts_used != counts {
        return Err("it has an image, folder or file that no service uses".into());
    }
    Ok(())
}

fn archive(source: &mut dyn Read, tree: Tree, visit: &mut dyn Visit) -> Result<(), String> {
    let mut archive = Archive::new(source);
    let mut first = true;
    while let Some(head) = archive.next_entry()? {
        let is_below = |name: &[u8]| name.starts_with(format!("{BIND_ENTRY}/").as_bytes());
        let is_right = match (tree, first) {
            (Tree::Image(_), _) => true,
            (Tree::Bind(_), true) => head.name == BIND_ENTRY.as_bytes(),
            (Tree::Bind(_), false) => is_below(&head.name),
        };
        if !is_right {
            return Err("a mounted file or folder in it is not in its place".into());
        }
        first = false;
        visit.entry(tree, &head, &mut archive)?;
    }
    if first && matches!(tree, Tree::Bind(_)) {
        return Err("a mounted file or folder in it is missing".into());
    }
    Ok(())
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads all of a pack, to the end of the file, and returns the SHA-256 of the file. The error says what is wrong with "it",
/// the pack.
pub fn read(source: impl Read, visit: &mut dyn Visit) -> Result<String, String> {
    let mut file = Hashed {
        source,
        hash: Sha256::new(),
        bytes: 0,
    };
    read_members(&mut file, visit)?;
    let mut buffer = [0; 4096];
    loop {
        match file.read(&mut buffer).map_err(io)? {
            0 => return Ok(hex(file.hash)),
            got if buffer[..got].iter().all(|b| *b == 0) => {}
            _ => return Err("it goes on after its end".into()),
        }
    }
}

/// What is before the files of a pack, checked against each other.
struct Start {
    manifest: Manifest,
    counts: [usize; 3],
    plan: Plan,
    text: String,
}

fn start<R: Read>(pack: &mut tar::Reader<R>) -> Result<Start, String> {
    let manifest = small(pack, manifest::NAME, MAX_MANIFEST_BYTES)?;
    let manifest = Manifest::parse(&manifest)?;
    let counts = count_members(&manifest)?;
    let listed = manifest.members.first().ok_or("it has no plan")?;
    // Refused by its size: a listing reads this too, and must not read all of a file that says it is a long plan.
    let text = small(pack, &listed.name, MAX_PLAN_BYTES as u64)?;
    is_listed(listed, text.len() as u64, Sha256::new_with_prefix(&text))?;
    let text = String::from_utf8(text).map_err(|_| "its plan is not text")?;
    let plan = Plan::parse(&text).map_err(|why| format!("its plan cannot be used: {why}"))?;
    compare(&manifest, &plan, counts)?;
    Ok(Start {
        manifest,
        counts,
        plan,
        text,
    })
}

/// The plan of a pack, without reading the files after it. Enough to say what a pack is of; to use one, [`read`] all of it.
pub fn read_plan(source: impl Read) -> Result<Plan, String> {
    Ok(start(&mut tar::Reader::new(source))?.plan)
}

fn read_members(source: impl Read, visit: &mut dyn Visit) -> Result<(), String> {
    let mut pack = tar::Reader::new(source);
    let Start {
        manifest,
        counts,
        plan,
        text,
    } = start(&mut pack)?;
    visit.plan(&manifest, &plan, &text)?;
    let [images, binds, _] = counts;
    for (place, listed) in manifest.members.iter().skip(1).enumerate() {
        member(&mut pack, listed, |data| match place {
            _ if place < images => archive(data, Tree::Image(place), visit),
            _ if place < images + binds => archive(data, Tree::Bind(place - images), visit),
            _ => {
                let mut bytes = Vec::new();
                data.take(MAX_SECRET_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(io)?;
                if bytes.len() as u64 > MAX_SECRET_BYTES {
                    return Err("a secret or config in it is too long".into());
                }
                visit.file(place - images - binds, &bytes)
            }
        })?;
    }
    match pack.next_entry()? {
        None => Ok(()),
        Some(_) => Err("it has a member that its manifest does not name".into()),
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
