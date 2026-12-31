//! The folder that a pack is put together in, beside the pack, and removed whichever way the command ends.
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const ONLY_OWNER: u32 = 0o600;
const ONLY_OWNER_FOLDER: u32 = 0o700;
const MARK_BYTES: usize = 16;

/// A random text that marks what this run of the command makes.
fn mark() -> std::io::Result<String> {
    let mut bytes = [0u8; MARK_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) struct Work {
    folder: PathBuf,
    pub(crate) mark: String,
}

impl Work {
    /// Makes a new folder in `beside` that only this user can look into.
    pub(crate) fn new(beside: &Path) -> std::io::Result<Work> {
        let mark = mark()?;
        let folder = beside.join(format!(".hairspring-pack-{mark}"));
        DirBuilder::new().mode(ONLY_OWNER_FOLDER).create(&folder)?;
        Ok(Work { folder, mark })
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub(crate) fn file(&self, name: &str) -> std::io::Result<File> {
        new_file(&self.path(name))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        // Made by `new` under a random name, so all that is in it is ours. There is nobody left to tell when it fails.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A file that did not exist and that only this user can read.
pub(crate) fn new_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(ONLY_OWNER)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_folder_is_private_and_goes_with_what_is_in_it() {
        let work = Work::new(&std::env::temp_dir()).unwrap();
        let folder = work.folder.clone();
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        work.file("a").unwrap();
        assert_eq!((mode(&folder), mode(&work.path("a"))), (0o700, 0o600));
        assert!(work.file("a").is_err(), "never a file that is there");
        drop(work);
        assert!(!folder.exists());
    }
}
