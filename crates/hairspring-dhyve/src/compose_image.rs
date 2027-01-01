//! The guest's initial RAM disk for a Compose project: the base image for such projects, then one archive made from
//! the project's pack (see `hairspring-pack`), as for a single program (see `crate::image`).
//!
//! ```text
//! hs/plan.txt                 the plan, as it is in the pack
//! hs/ready                    the word `compose`
//! hs/branch                   only with `branch_points`: the supervisor takes a new seed when it finds one
//! hs/faults                   the word `schedule`, only for a target with faults
//! hs/tree                     the totals the guest counts again
//! hs/root/images/<k>/...      the files of image k
//! hs/root/binds/<k>[/...]     a mounted file or folder
//! hs/root/files/<k>           a secret or config
//! ```
//!
//! The archive is not compressed: that is the quickest to write, the least work for the guest, and the same bytes on every host.
//! It costs memory while the guest unpacks it.
//!
//! The pack is read twice from one open file. The first reading checks all of it and counts what it takes; only then is an
//! image written, from the second reading, which checks it all again and must find the same file. An image that was begun is
//! removed when anything is wrong.
use crate::cpio::{Meta, Writer, S_IFDIR, S_IFREG};
use crate::error::{InfraError, InfraKind};
use crate::image::write_after_base;
use crate::safe_open::open_regular;
use crate::shape::{write_room_bytes, Load, TreeLimits};
use crate::userdata::BRANCH_FILE_TEXT;
use hairspring_engine::backend_info::{TargetService, WaitUntil, WaitsFor};
use hairspring_engine::config::DHYVE_MAX_MEMORY_MIB;
use hairspring_pack::cpio::read::{Head, What};
use hairspring_pack::manifest::Manifest;
use hairspring_pack::plan::{Plan, Role, Service, Until, MAX_NAME_BYTES};
use hairspring_pack::read::{read, read_plan, Tree, Visit};
use hairspring_pack::{BIND_ENTRY, MAX_ALL_NAMES_BYTES};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const PAGE: u64 = 4096;
const MIB: u64 = 1024 * 1024;
/// What `hs/ready` holds: the guest starts the supervisor of services, and not one program.
const READY_TEXT: &[u8] = b"compose\n";
/// What `hs/faults` holds: a schedule comes with every seed, and a guest that does not find it stops.
const FAULTS_TEXT: &[u8] = b"schedule\n";
const ROOT: &str = "hs/root";
const DIR_META: Meta = Meta {
    mode: S_IFDIR | 0o755,
    uid: 0,
    gid: 0,
    mtime: 0,
};
/// The plan holds the services' environment and the files can be secrets: nobody but root reads them where they are kept. The
/// guest gives each file the mode of the plan where it mounts it.
const DATA_META: Meta = Meta {
    mode: S_IFREG | 0o600,
    ..DIR_META
};

fn pages(size: u64) -> u64 {
    size.div_ceil(PAGE).saturating_mul(PAGE)
}

/// Files and folders, in whole pages, as the guest counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Totals {
    entries: u64,
    bytes: u64,
}

impl Totals {
    fn add(&mut self, bytes: u64) {
        self.entries += 1;
        self.bytes = self.bytes.saturating_add(pages(bytes));
    }
}

/// What an entry takes: a link takes a page, and only the first name of a file takes the file's bytes.
fn bytes_of(what: &What) -> u64 {
    match what {
        What::Dir | What::Again { .. } => 0,
        What::Symlink { .. } => PAGE,
        What::File { size, .. } => *size,
    }
}

/// A pack that has been checked in full.
pub(crate) struct Pack {
    file: File,
    pub(crate) sha256: String,
    pub(crate) plan: Plan,
    pub(crate) notices: Vec<String>,
    /// Set for a target with faults.
    pub(crate) has_faults: bool,
    tree: Totals,
    /// What the volumes start with: a copy of what the image has at that place. The guest makes it before the save.
    volumes: Totals,
    /// The bytes of all files. The archive is a little larger.
    content: u64,
    /// The supervisor looks at its seed again while the services run.
    pub(crate) branch_points: bool,
}

fn unusable(why: impl std::fmt::Display) -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The pack of this target cannot be used: {why}. No service was started."),
    )
}

/// The first reading.
#[derive(Default)]
struct Count {
    plan: Option<Plan>,
    notices: Vec<String>,
    tree: Totals,
    volumes: Totals,
    /// The image and the folder in it of each volume, by the first service that has the volume.
    volume_folders: BTreeSet<(usize, usize, Vec<u8>)>,
    kinds: [bool; 2],
    content: u64,
    /// Bytes of all names.
    names: u64,
}

impl Visit for Count {
    fn plan(&mut self, manifest: &Manifest, plan: &Plan, _: &str) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for service in &plan.services {
            for volume in service.volumes.iter().filter(|v| seen.insert(v.index)) {
                let folder = format!("{}/", volume.path.trim_matches('/'));
                self.volume_folders
                    .insert((service.image, volume.index, folder.into_bytes()));
            }
        }
        self.notices = manifest.notices.clone();
        self.plan = Some(plan.clone());
        // The folder `images` and one in it for each image. An image without files has its folder too.
        let images = manifest.members.iter();
        let images = images.filter(|m| m.name.starts_with("images/")).count();
        self.tree.entries = 1 + images as u64;
        Ok(())
    }

    fn entry(&mut self, tree: Tree, head: &Head, _: &mut dyn Read) -> Result<(), String> {
        let bytes = bytes_of(&head.what);
        self.tree.add(bytes);
        self.names += head.name.len() as u64;
        if let What::File { size, .. } = head.what {
            self.content = self.content.saturating_add(size);
        }
        // The packer has the same limits. They are here so that no pack keeps a host busy for long.
        let most = TreeLimits::for_memory(DHYVE_MAX_MEMORY_MIB).entries as u64;
        if self.tree.entries > most || self.names > MAX_ALL_NAMES_BYTES {
            return Err(format!(
                "it has more than {most} files, or {} MiB of names, which is the most that the largest `memory_mib` holds",
                MAX_ALL_NAMES_BYTES / MIB
            ));
        }
        match tree {
            Tree::Image(image) => {
                let is_below = |(of, _, folder): &&(usize, usize, Vec<u8>)| {
                    *of == image && head.name.starts_with(folder)
                };
                for _ in self.volume_folders.iter().filter(is_below) {
                    self.volumes.add(bytes);
                }
            }
            Tree::Bind(_) => self.kinds[0] = true,
        }
        Ok(())
    }

    fn file(&mut self, _: usize, bytes: &[u8]) -> Result<(), String> {
        self.tree.add(bytes.len() as u64);
        self.kinds[1] = true;
        Ok(())
    }
}

/// Reads and checks all of the pack at `path`.
pub(crate) fn check(path: &Path) -> Result<Pack, InfraError> {
    let file = open_regular(path).map_err(|e| {
        unusable(format!(
            "the file could not be opened ({}); `pack` names the file that `hairspring compose pack` wrote",
            e.kind()
        ))
    })?;
    let mut count = Count::default();
    let sha256 = read(BufReader::new(&file), &mut count).map_err(unusable)?;
    // `read` hands the plan on before anything else, and has returned without an error.
    let plan = count.plan.ok_or_else(|| unusable("it has no plan"))?;
    // The folders `binds` and `files`, when there is anything in them.
    count.tree.entries += count.kinds.iter().filter(|is_there| **is_there).count() as u64;
    Ok(Pack {
        file,
        sha256,
        plan,
        notices: count.notices,
        has_faults: false,
        tree: count.tree,
        volumes: count.volumes,
        content: count.content,
        branch_points: false,
    })
}

/// The services of the pack at `path`, from its plan alone: the files are not read, so this is no check of the pack. None too
/// when a network has a name longer than a service may have: each service repeats the names, and a listing must stay short.
pub(crate) fn services(path: &Path) -> Option<Vec<TargetService>> {
    let plan = read_plan(BufReader::new(open_regular(path).ok()?)).ok()?;
    if plan.networks.iter().any(|n| n.len() > MAX_NAME_BYTES) {
        return None;
    }
    let service = |s: &Service| {
        let networks = s.nets.iter().map(|n| plan.networks.get(n.network).cloned());
        let after = s.after.iter().map(|(place, until)| {
            Some(WaitsFor {
                service: plan.services.get(*place)?.name.clone(),
                until: match until {
                    Until::Started => WaitUntil::Started,
                    Until::Healthy => WaitUntil::Healthy,
                    Until::Completed => WaitUntil::Completed,
                },
            })
        });
        Some(TargetService {
            name: s.name.clone(),
            test: s.role == Role::Test,
            networks: networks.collect::<Option<_>>()?,
            after: after.collect::<Option<_>>()?,
        })
    };
    plan.services.iter().map(service).collect()
}

/// The second reading: writes the entries of the guest's archive.
struct Build<'a, W: Write> {
    out: &'a mut Writer<W>,
    branch_points: bool,
    has_faults: bool,
    tree: Totals,
    /// The folders below `hs/root` that were written.
    folders: BTreeSet<String>,
    /// The inode in the archive, and the number of names, of each file that has several. Those of two trees are never one.
    shared: BTreeMap<(Tree, u32), (u32, u32)>,
}

fn unwritten(e: std::io::Error) -> String {
    format!("the image could not be written ({})", e.kind())
}

impl<W: Write> Build<'_, W> {
    fn folder(&mut self, name: String) -> Result<(), String> {
        if !self.folders.contains(&name) {
            let written = self.out.entry_as(name.as_bytes(), &DIR_META, b"");
            written.map_err(unwritten)?;
            self.folders.insert(name);
        }
        Ok(())
    }

    /// The name in the guest's archive, once the folders of ours that it is in are there.
    fn place(&mut self, tree: Tree, name: &[u8]) -> Result<Vec<u8>, String> {
        Ok(match tree {
            Tree::Image(k) => {
                self.image_folders(k)?;
                [format!("{ROOT}/images/{k}/").as_bytes(), name].concat()
            }
            Tree::Bind(k) => {
                self.folder(format!("{ROOT}/binds"))?;
                let below = &name[BIND_ENTRY.len()..];
                [format!("{ROOT}/binds/{k}").as_bytes(), below].concat()
            }
        })
    }

    fn image_folders(&mut self, last: usize) -> Result<(), String> {
        self.folder(format!("{ROOT}/images"))?;
        (0..=last).try_for_each(|k| self.folder(format!("{ROOT}/images/{k}")))
    }
}

impl<W: Write> Visit for Build<'_, W> {
    fn plan(&mut self, manifest: &Manifest, _: &Plan, text: &str) -> Result<(), String> {
        let totals = format!("entries={} bytes={}\n", self.tree.entries, self.tree.bytes);
        let branch = self
            .branch_points
            .then_some(("hs/branch", &DATA_META, BRANCH_FILE_TEXT));
        let faults = self
            .has_faults
            .then_some(("hs/faults", &DATA_META, FAULTS_TEXT));
        let first = [
            ("hs", &DIR_META, &b""[..]),
            ("hs/plan.txt", &DATA_META, text.as_bytes()),
            ("hs/ready", &DATA_META, READY_TEXT),
        ];
        let last = [
            // Before the trees, so an archive the kernel stops unpacking part way has no totals to match.
            ("hs/tree", &DATA_META, totals.as_bytes()),
            (ROOT, &DIR_META, &b""[..]),
        ];
        let entries = first.into_iter().chain(branch).chain(faults).chain(last);
        for (name, meta, data) in entries {
            let written = self.out.entry_as(name.as_bytes(), meta, data);
            written.map_err(unwritten)?;
        }
        let images = manifest.members.iter();
        let images = images.filter(|m| m.name.starts_with("images/")).count();
        self.image_folders(images.saturating_sub(1))
    }

    fn entry(&mut self, tree: Tree, head: &Head, data: &mut dyn Read) -> Result<(), String> {
        let name = self.place(tree, &head.name)?;
        let written = match &head.what {
            What::Dir => self.out.entry_as(&name, &head.meta, b"").map(drop),
            What::Symlink { target } => self.out.entry_as(&name, &head.meta, target).map(drop),
            What::File { size, links, inode } => self
                .out
                .entry_with_links(&name, &head.meta, *size, *links, data)
                .map(|placed| {
                    if *links > 1 {
                        self.shared.insert((tree, *inode), (placed.inode, *links));
                    }
                }),
            What::Again { inode } => {
                let first = self.shared.get(&(tree, *inode));
                let (inode, links) = first.ok_or("a link in it has no file")?;
                let again = self.out.another_of(&name, &head.meta, *inode, *links);
                again.map(drop)
            }
        };
        written.map_err(unwritten)
    }

    fn file(&mut self, index: usize, bytes: &[u8]) -> Result<(), String> {
        self.folder(format!("{ROOT}/files"))?;
        let name = format!("{ROOT}/files/{index}");
        let written = self.out.entry_as(name.as_bytes(), &DATA_META, bytes);
        written.map(drop).map_err(unwritten)
    }
}

impl Pack {
    /// What the project asks of the guest. The copies in the volumes count: they are there before the save.
    pub(crate) fn load(&self, archive_bytes: u64) -> Load {
        Load {
            tree_bytes: self.tree.bytes.saturating_add(self.volumes.bytes),
            entries: self.tree.entries + self.volumes.entries,
            archive_bytes,
        }
    }

    /// Refuses a memory that is too small, and names one that would do.
    pub(crate) fn check_memory(
        &self,
        memory_mib: u32,
        archive_bytes: u64,
    ) -> Result<(), InfraError> {
        let load = self.load(archive_bytes);
        if TreeLimits::fits(memory_mib, load) {
            return Ok(());
        }
        let advice = match TreeLimits::memory_that_fits(load) {
            Some(mib) => format!(
                "`memory_mib` = {mib} {} hold them, and leave about {} MiB to write.",
                if archive_bytes == self.content {
                    "may"
                } else {
                    "would"
                },
                write_room_bytes(mib, load.tree_bytes) / MIB
            ),
            None => format!("No `memory_mib` up to {DHYVE_MAX_MEMORY_MIB} would hold them."),
        };
        let archive = archive_bytes.div_ceil(MIB);
        Err(InfraError::new(
            InfraKind::Compose,
            format!(
                "`memory_mib` = {memory_mib} is too small: the services' files take {} MiB in {} entries, and the archive that the guest unpacks them from takes {archive} MiB more until that is done. {advice}",
                load.tree_bytes.div_ceil(MIB),
                load.entries
            ),
        ))
    }

    /// Writes the image to `target`, which must not exist, and returns the size of its archive.
    pub(crate) fn build_image(
        &mut self,
        base: &Path,
        target: &Path,
        memory_mib: u32,
    ) -> Result<u64, InfraError> {
        // So that an image of a gigabyte is not written in vain; its true size is looked at once it is there.
        self.check_memory(memory_mib, self.content)?;
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|e| InfraError::io("read the pack", &e))?;
        let pack: &Pack = self;
        write_after_base(
            base,
            target,
            |out: &mut Writer<BufWriter<File>>| {
                let mut build = Build {
                    out,
                    branch_points: pack.branch_points,
                    has_faults: pack.has_faults,
                    tree: pack.tree,
                    folders: BTreeSet::new(),
                    shared: BTreeMap::new(),
                };
                let sha256 = read(BufReader::new(&pack.file), &mut build).map_err(unusable)?;
                if sha256 != pack.sha256 {
                    return Err(unusable("it changed while it was read"));
                }
                Ok(())
            },
            |archive_bytes| pack.check_memory(memory_mib, archive_bytes),
        )
    }
}

#[cfg(test)]
#[path = "compose_image_tests.rs"]
mod tests;
