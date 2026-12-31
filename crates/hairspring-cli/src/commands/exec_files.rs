//! The files of `hairspring exec` and `hairspring copy`: the log of every use, and the one local file a copy writes. Neither is ever
//! written through a link.
use crate::ctx::CmdResult;
use hairspring_store::{new_id, now_ms};
use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const LOG_NAME: &str = "exec.log";
const PRIVATE: u32 = 0o600;

/// `exec.log` in the folder of the local results database, also when the results are kept in PostgreSQL.
pub fn log_path(db: &Path) -> PathBuf {
    let text = db.to_string_lossy();
    let is_url = text.starts_with("postgres://") || text.starts_with("postgresql://");
    let folder = db.parent().filter(|_| !is_url);
    folder.unwrap_or(Path::new(".hairspring")).join(LOG_NAME)
}

fn open_new(path: &Path) -> std::io::Result<File> {
    // `create_new` fails when anything has the name, a link too.
    OpenOptions::new()
        .append(true)
        .create_new(true)
        .mode(PRIVATE)
        .open(path)
}

/// Opens a file that is there, for writing at its end. It must be a regular file with this one name.
fn open_there(path: &Path) -> CmdResult<File> {
    let not = |what: &str| format!("{} is {what}: it is left alone", path.display());
    let named = std::fs::symlink_metadata(path)?;
    if !named.is_file() {
        return Err(not("not a regular file").into());
    }
    if named.nlink() != 1 {
        return Err(not("a file with another name too").into());
    }
    let file = OpenOptions::new().append(true).open(path)?;
    let opened = file.metadata()?;
    if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
        return Err(not("being changed by something else").into());
    }
    Ok(file)
}

/// One use, in the log. Lines are only added.
pub struct Entry {
    file: File,
    id: String,
}

impl Entry {
    /// Writes that something is about to be done. When this fails, nothing may be done.
    pub fn start(path: &Path, what: Value) -> CmdResult<Entry> {
        let open = || -> CmdResult<Entry> {
            if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(folder)?;
            }
            let file = match open_new(path) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => open_there(path)?,
                other => other?,
            };
            file.set_permissions(std::fs::Permissions::from_mode(PRIVATE))?;
            Entry::begin(file, what)
        };
        open().map_err(|e| {
            format!(
                "nothing was run, because its use could not be written to {}: {e}",
                path.display()
            )
            .into()
        })
    }

    fn begin(file: File, what: Value) -> CmdResult<Entry> {
        let id = new_id("exec");
        let mut entry = Entry { file, id };
        entry.line("start", what)?;
        Ok(entry)
    }

    /// Writes how it ended. A start without an end is one that was stopped from outside.
    pub fn end(mut self, how: Value) -> CmdResult<()> {
        self.line("end", how)
    }

    fn line(&mut self, event: &str, more: Value) -> CmdResult<()> {
        let mut line = json!({"at_ms": now_ms(), "event": event, "id": self.id});
        if let (Some(line), Value::Object(more)) = (line.as_object_mut(), more) {
            line.extend(more);
        }
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()?;
        Ok(())
    }
}

/// Refuses a local file that could not be written, before a machine is started for it.
pub fn check_target(path: &Path, overwrite: bool) -> CmdResult<()> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match path.parent() {
            Some(p) if !p.as_os_str().is_empty() && !p.is_dir() => {
                Err(format!("there is no folder {}", p.display()).into())
            }
            _ => Ok(()),
        },
        Err(e) => Err(format!("cannot look at {}: {e}", path.display()).into()),
        Ok(_) if overwrite => open_there(path).map(|_| ()),
        Ok(_) => Err(format!(
            "{} exists already: name another file, or give --overwrite",
            path.display()
        )
        .into()),
    }
}

/// Writes `bytes` to `path` and to nothing else.
pub fn write_target(path: &Path, overwrite: bool, bytes: &[u8]) -> CmdResult<()> {
    let (mut file, new) = match open_new(path) {
        Ok(file) => (file, true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && overwrite => {
            let file = open_there(path)?;
            file.set_len(0)?;
            (file, false)
        }
        Err(e) => return Err(format!("cannot write {}: {e}", path.display()).into()),
    };
    file.write_all(bytes).map_err(|e| {
        if new {
            let _ = std::fs::remove_file(path);
        }
        format!("cannot write {}: {e}", path.display()).into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-exec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o777
    }

    #[test]
    fn the_log_is_beside_the_local_database() {
        for (db, log) in [
            (".hairspring/hairspring.db", ".hairspring/exec.log"),
            ("/x/y.db", "/x/exec.log"),
            ("y.db", "exec.log"),
            ("postgres://u:p@h/d", ".hairspring/exec.log"),
        ] {
            assert_eq!(log_path(Path::new(db)), Path::new(log), "{db}");
        }
    }

    #[test]
    fn the_log_is_private_and_only_grows() {
        let log = scratch("log").join("new/exec.log");
        for n in 0..2 {
            let entry = Entry::start(&log, json!({"n": n, "args": ["a\nb"]})).unwrap();
            entry.end(json!({"code": 0})).unwrap();
        }
        assert_eq!(mode(&log), 0o600);
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(
            (&lines[2]["event"], &lines[2]["n"]),
            (&json!("start"), &json!(1))
        );
        assert_eq!(lines[2]["id"], lines[3]["id"]);
        assert_ne!(lines[0]["id"], lines[2]["id"]);
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        Entry::start(&log, json!({})).unwrap();
        assert_eq!(mode(&log), 0o600);
    }

    #[test]
    fn a_log_that_is_a_link_is_not_written() {
        let dir = scratch("log-link");
        std::fs::write(dir.join("other"), "mine").unwrap();
        std::os::unix::fs::symlink(dir.join("other"), dir.join("exec.log")).unwrap();
        let why = Entry::start(&dir.join("exec.log"), json!({}))
            .err()
            .unwrap();
        assert!(why.to_string().contains("nothing was run"), "{why}");
        assert_eq!(std::fs::read(dir.join("other")).unwrap(), b"mine");
    }

    #[test]
    fn a_start_that_cannot_be_written_is_no_entry() {
        let log = scratch("log-unwritable").join("exec.log");
        std::fs::write(&log, "").unwrap();
        // Open, as on a full disk, and yet nothing can be written.
        let file = File::open(&log).unwrap();
        assert!(Entry::begin(file, json!({})).is_err());
    }

    #[test]
    fn a_copy_writes_only_the_file_it_was_given() {
        let dir = scratch("target");
        let path = |n: &str| dir.join(n);
        check_target(&path("new"), false).unwrap();
        write_target(&path("new"), false, b"one").unwrap();
        assert_eq!(mode(&path("new")), 0o600);
        for overwrite in [false, true] {
            assert_eq!(check_target(&path("new"), overwrite).is_ok(), overwrite);
        }
        assert!(write_target(&path("new"), false, b"two").is_err());
        assert_eq!(std::fs::read(path("new")).unwrap(), b"one");
        write_target(&path("new"), true, b"2").unwrap();
        assert_eq!(std::fs::read(path("new")).unwrap(), b"2");

        std::os::unix::fs::symlink(path("new"), path("link")).unwrap();
        std::os::unix::fs::symlink(path("nowhere"), path("dangling")).unwrap();
        std::fs::hard_link(path("new"), path("second name")).unwrap();
        for name in ["link", "dangling", "second name", "."] {
            for overwrite in [false, true] {
                assert!(check_target(&path(name), overwrite).is_err(), "{name}");
                assert!(
                    write_target(&path(name), overwrite, b"x").is_err(),
                    "{name}"
                );
            }
        }
        assert_eq!(std::fs::read(path("new")).unwrap(), b"2");
        assert!(!path("nowhere").exists());
        assert!(check_target(&path("none/new"), false).is_err());
    }
}
