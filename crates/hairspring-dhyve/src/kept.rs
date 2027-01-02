//! Saves kept for later runs of the same input (`HAIRSPRING_DHYVE_KEEP_SAVES`, off by default). A prepare is the same for every
//! run of one input, so a run that finds the save of an earlier one starts its trials from it.
//!
//! ```text
//! <state>/kept/<input id>/boot, boot.kern, boot.meta   the checkpoint, as the prepare left it
//! <state>/kept/<input id>/record                       what a restore needs, with a checksum of its own
//! <state>/kept/<input id>/in-use                       locked by every run that uses the save; its time is the last use
//! ```
//!
//! A save is used only when its input id is the same and has no unknown part, the loaded module and its version, the CPU, the host's release and
//! the time the host was started are those it was made with, and all three files are what they were (each restore checks the files
//! again, as always). Anything else is said, and the run prepares as if nothing had been kept. The id is worked out again after
//! the prepare, so that a file replaced meanwhile cannot put a save under the id of another input. A save from which a run could
//! not judge a single seed because of host errors is removed; a machine that did not stop where it was told to is no such error.
//! Finding, adding and removing are done under the host lock.
use crate::checkpoint::{CheckpointRecord, RestoreKeys};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::host::ENV_KEEP_SAVES;
use crate::image_info::{parse_image_line, GuestImage};
use crate::input_id::{InputId, UNKNOWN};
use crate::judge::Judged;
use crate::prepare::{Prepared, PREPARE_RUN};
use crate::safe_open::open_regular;
use crate::session::Session;
use crate::vmname::{Stamp, VmName};
use crate::wire::Kind;
use hairspring_core::point::encoding::sha256_hex;
use hairspring_engine::verdict::Verdict;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

/// The first line of a record. From `v2` on it says that the start of the save was checked (see `start_order`).
const VERSION: &str = "hairspring-dhyve-kept v2";
const UNCHECKED_VERSION: &str = "hairspring-dhyve-kept v1";
const RECORD: &str = "record";
const IN_USE: &str = "in-use";
const MAX_RECORD_BYTES: u64 = 64 * 1024;
/// The seed a prepare is given when its save may be kept, so that the save does not depend on which seeds a run asks for.
pub(crate) const PREPARE_SEED: u64 = 0;

/// Held by a run for as long as it uses a kept save: a save that is held is never removed.
struct Lease {
    file: File,
}

impl Drop for Lease {
    /// Unlocked by name, not only by closing the file: a process that another thread is starting can hold a copy of the open file
    /// for a moment, and the lock would last as long as the copy.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// The kept save a run uses, and whether it has proved good. Dropped at the end of the run, on every path: a save from which
/// nothing could be judged because of a host error is then removed, so that the next run prepares again.
pub(crate) struct InUse<'a> {
    session: &'a Session,
    dir: PathBuf,
    lease: Option<Lease>,
    judged: bool,
    failed: bool,
    undecided: bool,
    unusable: bool,
    wrong_stop: bool,
}

impl InUse<'_> {
    /// A seed was judged from the save, so it can be restored.
    pub(crate) fn judged(&mut self) {
        self.judged = true;
    }

    /// A trial that was started from the save ended in an error of the host.
    pub(crate) fn failed(&mut self) {
        self.failed = true;
    }

    /// A trial from the save could not be judged, for `why`. A machine that did not stop where it was told to says nothing of the
    /// save, whose files are checked before every restore: such a trial counts neither for it nor against it.
    pub(crate) fn errored(&mut self, why: &InfraError) {
        if why.kind == InfraKind::WrongStop {
            self.wrong_stop = true;
        } else {
            self.failed();
        }
    }

    /// A trial from the save gave no answer. One whose program came to its end shows that the save can be restored, and the run says
    /// itself why there is no answer. Any other, such as one that used all its time or its branches, can be the program's own doing or the save's.
    pub(crate) fn no_answer(&mut self, judged: &Judged) {
        let has_ended = judged.exit_code.is_some() || judged.signal.is_some();
        match judged.verdict {
            Verdict::Inconclusive(_) if has_ended => self.unusable = true,
            _ => self.undecided = true,
        }
    }
}

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        if self.judged {
            return;
        }
        if self.undecided {
            self.session.say(format!(
                "no seed gave an answer from the kept save {}; if this program does not usually hang, delete that directory and run again",
                self.dir.display()
            ));
            return;
        }
        if !self.failed || self.unusable {
            if self.wrong_stop {
                self.session.say(format!(
                    "no seed gave an answer from the kept save {}: the machine did not stop at the count it was told to, so the save was left; if this happens again, delete that directory and run again",
                    self.dir.display()
                ));
            }
            return;
        }
        self.lease = None;
        let removed = match self.session.lock() {
            Ok(_lock) => remove_unused(&self.dir),
            Err(e) => Err(e.to_string()),
        };
        self.session.say(match removed {
            Ok(true) => "no seed could be judged from the kept save because of a host error or a failed start of the program, so it was removed; the next run prepares again".to_string(),
            Ok(false) => "no seed could be judged from the kept save because of a host error or a failed start of the program; another run is using it, so it was left".to_string(),
            Err(why) => format!(
                "no seed could be judged from the kept save because of a host error or a failed start of the program, and it could not be removed ({why}); delete {} before the next run",
                self.dir.display()
            ),
        });
    }
}

/// Where the save of one input is kept.
pub(crate) struct Store {
    root: PathBuf,
    id: String,
    host: String,
    limit: usize,
}

impl Store {
    /// The store for a run of `input`, or `None` when nothing is to be kept; a reason that is not the user's own setting is said.
    pub(crate) fn for_run(session: &Session, input: &InputId) -> Option<Store> {
        let limit = session.host.keep_saves as usize;
        if limit == 0 || session.keep_all {
            return None;
        }
        if session.host.session_stamp.is_some() {
            session.say(format!(
                "{ENV_KEEP_SAVES} has no effect with HAIRSPRING_DHYVE_STAMP: a session with its own stamp makes its own save"
            ));
            return None;
        }
        if let Some((name, _)) = input.parts.iter().find(|(_, v)| v.contains(UNKNOWN)) {
            session.say(format!(
                "no save is kept or used again: `{name}` of this run's input is not known"
            ));
            return None;
        }
        let started = session
            .spawner(&Stamp::from_counter(1))
            .sysctl_line("kern.boottime")
            .unwrap_or_else(|| UNKNOWN.to_string());
        let mut facts = input.info.clone();
        facts.push(("host_started", started));
        if let Some((name, _)) = facts.iter().find(|(_, v)| v.contains(UNKNOWN)) {
            session.say(format!(
                "no save is kept or used again: `{name}` of this host is not known"
            ));
            return None;
        }
        let host: Vec<String> = facts.iter().map(|(k, v)| format!("{k}={v}")).collect();
        Some(Store {
            root: session.host.state_dir.join("kept"),
            id: input.id.clone(),
            host: host.join("; "),
            limit,
        })
    }

    fn dir(&self) -> PathBuf {
        self.root.join(&self.id)
    }

    /// The kept save of this input, ready for trials under a stamp of its own. `None` when there is none that can be used.
    pub(crate) fn find<'a>(
        &self,
        session: &'a Session,
        inputs: Inputs,
    ) -> Result<Option<(Prepared, InUse<'a>)>, InfraError> {
        let started = Instant::now();
        session.check_access()?;
        let lock = session.lock()?;
        let dir = self.dir();
        if std::fs::symlink_metadata(&dir).is_err() {
            return Ok(None);
        }
        let vmm = session.spawner(&Stamp::from_counter(1)).vmm_identity()?;
        let read = read_record(&dir).and_then(|kept| {
            if kept.vmm != vmm.line || kept.host != self.host {
                return Err("the module or the host is not the one it was made with".to_string());
            }
            if !kept.record.unchanged() {
                return Err("its files are not as they were written".to_string());
            }
            if kept.record.check_version(vmm.saves).is_err() {
                return Err("it was made by another version of the vmm module".to_string());
            }
            Ok((kept, lease(&dir)?))
        });
        let (kept, lease) = match read {
            Ok(found) => found,
            Err(why) => {
                session.say(format!(
                    "the save kept for this input was not used: {why}; preparing again"
                ));
                return Ok(None);
            }
        };
        let stamp = lock
            .allocate_stamp()
            .map_err(|e| InfraError::new(InfraKind::FileOperation, e.to_string()))?;
        let name = VmName::new(&stamp, PREPARE_RUN)
            .map_err(|e| InfraError::new(InfraKind::Settings, e.to_string()))?;
        session.say(
            "starting from the save kept from an earlier run of the same input; nothing is prepared"
                .to_string(),
        );
        Ok(Some((
            Prepared {
                record: CheckpointRecord {
                    stamp: stamp.clone(),
                    ..kept.record
                },
                inputs,
                input_hashes: Vec::new(),
                prepare_run: session.layout.run_paths(&stamp, &name),
                stamp,
                name,
                elapsed: started.elapsed(),
                vmm,
                argv_masked_sha256: String::new(),
                rdrand_warning: Some(false),
                image: kept.image,
            },
            self.in_use(session, lease),
        )))
    }

    fn in_use<'a>(&self, session: &'a Session, lease: Lease) -> InUse<'a> {
        InUse {
            session,
            dir: self.dir(),
            lease: Some(lease),
            judged: false,
            failed: false,
            undecided: false,
            unusable: false,
            wrong_stop: false,
        }
    }

    /// Moves the save of `prepared` into the store and removes the saves used longest ago above the limit. `now` is the input as it
    /// is after the prepare. `Ok(None)` when another run holds the save of this input: this run's stays where it is. After an error
    /// `prepared` is as it was.
    pub(crate) fn keep<'a>(
        &self,
        session: &'a Session,
        prepared: &Prepared,
        now: &InputId,
    ) -> Result<Option<(Prepared, InUse<'a>)>, String> {
        if now.id != self.id {
            return Err("a file of this run's input changed while it prepared".to_string());
        }
        let _lock = session.lock().map_err(|e| e.to_string())?;
        let dir = self.dir();
        if !remove_unused(&dir)? {
            return Ok(None);
        }
        let text = |e: std::io::Error| e.kind().to_string();
        std::fs::create_dir_all(&self.root).map_err(text)?;
        let from = &prepared.record.dir;
        std::fs::write(from.join(RECORD), self.record_text(prepared)).map_err(text)?;
        File::create(from.join(IN_USE)).map_err(text)?;
        let lease = lease(from)?;
        std::fs::rename(from, &dir).map_err(text)?;
        let mut kept = prepared.clone();
        kept.record.dir = dir;
        // The save is kept whatever becomes of the older ones: one too many costs space and nothing else.
        if let Err(why) = self.remove_oldest() {
            session.warn(format!("an older kept save could not be removed: {why}"));
        }
        Ok(Some((kept, self.in_use(session, lease))))
    }

    fn remove_oldest(&self) -> Result<(), String> {
        let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&self.root)
            .map_err(|e| e.kind().to_string())?
            .flatten()
            .filter(|e| is_id(&e.file_name().to_string_lossy()))
            .map(|e| (last_use(&e.path()), e.path()))
            .collect();
        all.sort();
        let mut over = all.len().saturating_sub(self.limit);
        let mut stuck = Vec::new();
        for (_, dir) in all {
            if over == 0 {
                break;
            }
            if dir == self.dir() {
                continue;
            }
            match remove_unused(&dir) {
                Ok(true) => over -= 1,
                Ok(false) => {}
                // The others still go, so one directory that cannot be removed does not let the rest pile up.
                Err(why) => stuck.push(format!("{} ({why})", dir.display())),
            }
        }
        if stuck.is_empty() {
            Ok(())
        } else {
            Err(stuck.join(", "))
        }
    }

    fn record_text(&self, prepared: &Prepared) -> String {
        let r = &prepared.record;
        let image = prepared.image.as_ref().map_or("-".to_string(), |i| {
            format!(
                "HS_IMAGE features={} off={}",
                i.features.as_str(),
                i.off_text()
            )
        });
        let mut text = format!("{VERSION}\n");
        for (name, value) in [
            ("boot_sha256", r.hashes[0].clone()),
            ("kern_sha256", r.hashes[1].clone()),
            ("meta_sha256", r.hashes[2].clone()),
            ("memory_seal", r.memory_seal.clone()),
            ("stop_seq", r.keys.stop_seq.to_string()),
            ("branch_count", r.keys.branch_count.to_string()),
            ("vtime_ns", r.keys.vtime_ns.to_string()),
            ("probe_id", r.keys.probe_id.to_string()),
            ("probe_arg0", r.keys.probe_arg0.to_string()),
            ("vcpu_id", r.keys.vcpu_id.to_string()),
            ("rip", r.rip.to_string()),
            ("vmm", prepared.vmm.line.clone()),
            ("host", self.host.clone()),
            ("image", image),
        ] {
            text.push_str(&format!("{name}={value}\n"));
        }
        let sum = sha256_hex(text.as_bytes());
        format!("{text}{sum}\n")
    }
}

struct Kept {
    record: CheckpointRecord,
    vmm: String,
    host: String,
    image: Option<GuestImage>,
}

fn read_record(dir: &Path) -> Result<Kept, String> {
    let mut text = String::new();
    open_regular(&dir.join(RECORD))
        .and_then(|f| f.take(MAX_RECORD_BYTES).read_to_string(&mut text))
        .map_err(|e| format!("its record could not be read ({})", e.kind()))?;
    if text.lines().next() == Some(UNCHECKED_VERSION) {
        return Err("it was made before the start of a save was checked".to_string());
    }
    parse_record(dir, &text).ok_or_else(|| "its record is damaged".to_string())
}

fn parse_record(dir: &Path, text: &str) -> Option<Kept> {
    let (body, sum) = text.strip_suffix('\n')?.rsplit_once('\n')?;
    if sha256_hex(format!("{body}\n").as_bytes()) != sum {
        return None;
    }
    let mut lines = body.lines();
    if lines.next()? != VERSION {
        return None;
    }
    let fields: BTreeMap<&str, &str> = lines.map(|l| l.split_once('=')).collect::<Option<_>>()?;
    let get = |name: &str| fields.get(name).map(|v| v.to_string());
    let number = |name: &str| fields.get(name)?.parse::<u64>().ok();
    let image = match *fields.get("image")? {
        "-" => None,
        line => Some(parse_image_line(line)?),
    };
    Some(Kept {
        record: CheckpointRecord {
            // Replaced by the stamp of the run that uses the save.
            stamp: Stamp::from_counter(1),
            dir: dir.to_path_buf(),
            hashes: [
                get("boot_sha256")?,
                get("kern_sha256")?,
                get("meta_sha256")?,
            ],
            memory_seal: get("memory_seal")?,
            keys: RestoreKeys {
                kind: Kind::Ready,
                stop_seq: number("stop_seq")?,
                branch_count: number("branch_count")?,
                vtime_ns: number("vtime_ns")?,
                probe_id: number("probe_id")?,
                probe_arg0: number("probe_arg0")?,
                vcpu_id: number("vcpu_id")?.try_into().ok()?,
            },
            rip: number("rip")?,
        },
        vmm: get("vmm")?,
        host: get("host")?,
        image,
    })
}

/// Holds the save in `dir` for this run, and notes that it was used now.
fn lease(dir: &Path) -> Result<Lease, String> {
    let file = OpenOptions::new()
        .write(true)
        .open(dir.join(IN_USE))
        .map_err(|e| format!("it could not be held ({})", e.kind()))?;
    file.try_lock_shared()
        .map_err(|_| "it could not be held".to_string())?;
    let _ = file.set_modified(SystemTime::now());
    Ok(Lease { file })
}

fn last_use(dir: &Path) -> SystemTime {
    std::fs::metadata(dir.join(IN_USE))
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

const FILES: [&str; 5] = ["boot", "boot.kern", "boot.meta", RECORD, IN_USE];

/// Removes the save in `dir` unless a run holds it; true when there is none there now. A directory that holds anything a save is
/// not made of is an error and is left whole.
fn remove_unused(dir: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e.kind().to_string()),
        Ok(m) if !m.is_dir() => return Err("it is not a directory".to_string()),
        Ok(_) => {}
    }
    for entry in std::fs::read_dir(dir).map_err(|e| e.kind().to_string())? {
        let name = entry.map_err(|e| e.kind().to_string())?.file_name();
        if !FILES.iter().any(|f| name == *f) {
            return Err("it holds a file that is not part of a save".to_string());
        }
    }
    let held = match OpenOptions::new().write(true).open(dir.join(IN_USE)) {
        Ok(file) if file.try_lock().is_err() => return Ok(false),
        Ok(file) => Some(file),
        Err(_) => None,
    };
    for name in FILES {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.kind().to_string()),
            _ => {}
        }
    }
    drop(held);
    std::fs::remove_dir(dir).map_err(|e| e.kind().to_string())?;
    Ok(true)
}

fn is_id(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-dhyve-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, digit: char) -> PathBuf {
        let dir = root.join(digit.to_string().repeat(64));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["boot", IN_USE] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        dir
    }

    #[test]
    fn a_save_that_a_run_holds_is_not_removed_and_one_nobody_holds_is() {
        let root = scratch("held");
        let dir = put(&root, 'a');
        let held = lease(&dir).unwrap();
        assert_eq!(remove_unused(&dir), Ok(false));
        assert!(dir.join("boot").exists());
        drop(held);
        assert_eq!(remove_unused(&dir), Ok(true));
        assert!(!dir.exists());
    }

    #[test]
    fn the_saves_used_longest_ago_go_first_and_other_entries_are_left() {
        let root = scratch("oldest");
        let (old, new, own) = (put(&root, 'a'), put(&root, 'b'), put(&root, 'c'));
        std::fs::create_dir_all(root.join("notes")).unwrap();
        for (dir, secs) in [(&old, 10), (&new, 20), (&own, 5)] {
            let f = OpenOptions::new()
                .write(true)
                .open(dir.join(IN_USE))
                .unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
                .unwrap();
        }
        let store = Store {
            root: root.clone(),
            id: "c".repeat(64),
            host: String::new(),
            limit: 2,
        };
        store.remove_oldest().unwrap();
        assert!(!old.exists() && new.exists() && own.exists());
        assert!(root.join("notes").exists());
    }

    #[test]
    fn a_directory_with_something_else_in_it_keeps_that() {
        let root = scratch("else");
        let dir = put(&root, 'a');
        std::fs::write(dir.join("mine"), b"x").unwrap();
        assert!(remove_unused(&dir).is_err());
        assert!(dir.join("mine").exists());
    }

    #[test]
    fn a_directory_that_cannot_be_removed_does_not_stop_the_others_from_going() {
        let root = scratch("stuck");
        let (stuck, old, new, own) = (
            put(&root, 'a'),
            put(&root, 'b'),
            put(&root, 'd'),
            put(&root, 'c'),
        );
        std::fs::write(stuck.join("mine"), b"x").unwrap();
        for (dir, secs) in [(&stuck, 1), (&old, 10), (&new, 20)] {
            let f = OpenOptions::new()
                .write(true)
                .open(dir.join(IN_USE))
                .unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
                .unwrap();
        }
        let store = Store {
            root,
            id: "c".repeat(64),
            host: String::new(),
            limit: 2,
        };
        let said = store.remove_oldest().unwrap_err();
        assert!(said.contains(&"a".repeat(64)), "{said}");
        assert!(!old.exists() && !new.exists() && own.exists());
        assert!(stuck.join("mine").exists() && stuck.join("boot").exists());
    }
}
