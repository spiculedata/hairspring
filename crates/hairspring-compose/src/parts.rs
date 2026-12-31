//! The members of a pack, put together in the work folder, and the file they are written to.
use crate::docker;
use crate::folder::{self, Listing};
use crate::pack::{go_on, io, Order};
use crate::report::clean;
use crate::room::Room;
use crate::runner::Limits;
use crate::services::Source;
use crate::work::{publish, Work};
use hairspring_core::environment::sha256_file;
use hairspring_dhyve::safe_open::open_regular;
use hairspring_pack::manifest::{self, Member};
use hairspring_pack::{bind_member, file_member, tar};
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// A member of the pack and the file it is copied from.
pub(crate) struct Part {
    pub(crate) member: Member,
    pub(crate) path: PathBuf,
}

/// Reads until the user stops the command.
struct Stoppable<'a, R>(R, &'a AtomicBool);

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        go_on(self.1).map_err(std::io::Error::other)?;
        self.0.read(buffer)
    }
}

pub(crate) struct Packer<'a> {
    pub(crate) order: &'a Order<'a>,
    pub(crate) work: &'a Work,
    pub(crate) stop: &'a AtomicBool,
    pub(crate) parts: Vec<Part>,
}

impl Packer<'_> {
    pub(crate) fn add(&mut self, name: String, path: PathBuf) -> Result<(), String> {
        let read_back = io("cannot read back a part of the pack");
        let size = path.metadata().map_err(&read_back)?.len();
        let sha256 = sha256_file(&path).map_err(&read_back)?;
        self.parts.push(Part {
            member: Member { name, size, sha256 },
            path,
        });
        Ok(())
    }

    pub(crate) fn add_bytes(
        &mut self,
        name: String,
        file: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        let written = self.work.file(file).and_then(|mut f| f.write_all(bytes));
        written.map_err(io("cannot write"))?;
        self.add(name, self.work.path(file))
    }

    pub(crate) fn add_binds(&mut self, listings: &[Listing]) -> Result<(), String> {
        for (index, listing) in listings.iter().enumerate() {
            let name = format!("bind-{index}");
            let out = self.work.file(&name).map_err(io("cannot write"))?;
            folder::write(listing, &out, self.stop)?;
            self.add(bind_member(index), self.work.path(&name))?;
        }
        Ok(())
    }

    pub(crate) fn add_files(&mut self, files: &[Source], room: &mut Room) -> Result<(), String> {
        let variables = files.iter().filter_map(|source| match source {
            Source::Variable(name) => Some(name.clone()),
            Source::File(_) => None,
        });
        let request = self.order.request;
        let values = docker::values(request, variables.collect(), &Limits::default(), self.stop)?;
        for (index, source) in files.iter().enumerate() {
            let bytes = match source {
                Source::Variable(name) => values
                    .get(name)
                    .ok_or("a variable that a secret or config comes from has no value any more")?
                    .clone()
                    .into_bytes(),
                Source::File(path) => read_secret(path)?,
            };
            room.take(b"file", bytes.len() as u64)?;
            self.add_bytes(file_member(index), &format!("file-{index}"), &bytes)?;
        }
        Ok(())
    }

    /// Writes the pack: the manifest first, then every part.
    pub(crate) fn write(&self, manifest: &str) -> Result<(), String> {
        let output = self.order.output;
        let shown = clean(&output.display().to_string());
        // In the work folder, so that a command that is killed leaves no part of a pack under the name of a whole one.
        let written = self.work.file("pack").and_then(|out| {
            self.write_to(&out, manifest)?;
            publish(&self.work.path("pack"), output)
        });
        written.map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => {
                format!("{shown} is there now, and this command does not write over a file")
            }
            _ => format!("cannot write {shown}: {e}"),
        })
    }

    fn write_to(&self, out: &File, manifest: &str) -> std::io::Result<()> {
        let mut writer = tar::Writer::new(BufWriter::new(out));
        writer.file(
            manifest::NAME,
            manifest.len() as u64,
            &mut manifest.as_bytes(),
        )?;
        for part in &self.parts {
            let mut source = Stoppable(File::open(&part.path)?, self.stop);
            writer.file(&part.member.name, part.member.size, &mut source)?;
        }
        writer.finish()?;
        out.sync_all()
    }
}

/// The largest secret or config. Docker's own limit for one is half of it.
const MAX_SECRET_BYTES: u64 = 1024 * 1024;

fn read_secret(path: &Path) -> Result<Vec<u8>, String> {
    let shown = clean(&path.display().to_string());
    // A link is followed here, as `compose check` did: the file is named one by one.
    let read = || {
        let mut bytes = Vec::new();
        let file = open_regular(&path.canonicalize()?)?;
        file.take(MAX_SECRET_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|e: std::io::Error| format!("{shown} cannot be read: {e}"))?;
    if bytes.len() as u64 > MAX_SECRET_BYTES {
        return Err(format!(
            "{shown} is over 1 MiB, too large for a secret or config"
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
