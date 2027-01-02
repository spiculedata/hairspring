//! The record of a checkpoint: the three files' hashes, the keys a restore must be given, and the instruction pointer the
//! restored CPU resumes at. The files themselves stay in the state directory.
use crate::ckptmeta::{self, SaveForm};
use crate::seal::seal_file;
use crate::vmname::Stamp;
use crate::wire::{Kind, Message};
use hairspring_core::environment::sha256_file;
use std::path::{Path, PathBuf};

/// The values of the stop the checkpoint was taken at, which a restore must be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoreKeys {
    /// `Ready` for a save at the guest's own stop, `Stopped` for one at a branch count (see `middle_stop`).
    pub kind: Kind,
    pub stop_seq: u64,
    pub branch_count: u64,
    pub vtime_ns: u64,
    pub probe_id: u64,
    pub probe_arg0: u64,
    pub vcpu_id: u32,
}

impl RestoreKeys {
    pub fn from_event(event: &Message) -> RestoreKeys {
        RestoreKeys {
            kind: if event.kind() == Some(Kind::Stopped) {
                Kind::Stopped
            } else {
                Kind::Ready
            },
            stop_seq: event.stop_seq,
            branch_count: event.branch_count,
            vtime_ns: event.vtime_ns,
            probe_id: event.probe_id,
            probe_arg0: event.arg0,
            vcpu_id: event.vcpu_id,
        }
    }

    /// The `(option, value)` pairs a restore is started with, in order.
    pub fn options(&self) -> Vec<(&'static str, String)> {
        vec![
            (
                "kind",
                if self.kind == Kind::Stopped {
                    "fence"
                } else {
                    "ready"
                }
                .to_string(),
            ),
            ("stop_seq", self.stop_seq.to_string()),
            ("branch_count", self.branch_count.to_string()),
            ("vtime_ns", self.vtime_ns.to_string()),
            ("probe_id", self.probe_id.to_string()),
            ("probe_arg0", self.probe_arg0.to_string()),
            ("vcpu_id", self.vcpu_id.to_string()),
        ]
    }
}

/// Why a checkpoint could not be recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordError {
    Io(String),
    Rip(ckptmeta::MetaError),
    /// The checkpoint was not made by a version of the module that is known, or not by the loaded one.
    Module(ckptmeta::MetaError),
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecordError::Io(m) => write!(f, "a checkpoint file could not be read: {m}"),
            RecordError::Rip(e) | RecordError::Module(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RecordError {}

/// What was checkpointed and what a restore needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRecord {
    pub stamp: Stamp,
    pub dir: PathBuf,
    /// SHA-256 of `boot`, `boot.kern` and `boot.meta`, in that order.
    pub hashes: [String; 3],
    /// What the memory file, `boot`, is checked with before each restore (see [`crate::seal`]): it covers every byte of the
    /// file, as the SHA-256 in `hashes` does, in a small part of the time.
    pub memory_seal: String,
    pub keys: RestoreKeys,
    pub rip: u64,
}

/// The largest `.kern` or `.meta` file read whole.
const MAX_SMALL_FILE_BYTES: u64 = 64 * 1024 * 1024;

fn read_small(path: &Path) -> Result<Vec<u8>, RecordError> {
    let io = |e: std::io::Error| RecordError::Io(e.kind().to_string());
    let len = std::fs::metadata(path).map_err(io)?.len();
    if len > MAX_SMALL_FILE_BYTES {
        return Err(RecordError::Io("too large".to_string()));
    }
    std::fs::read(path).map_err(io)
}

/// The text of `boot.meta` and the bytes of `boot.kern`.
fn description(dir: &Path) -> Result<(String, Vec<u8>), RecordError> {
    let kern = read_small(&dir.join("boot.kern"))?;
    let meta = read_small(&dir.join("boot.meta"))?;
    Ok((String::from_utf8_lossy(&meta).into_owned(), kern))
}

/// Which version of the module made the checkpoint in `dir`.
pub(crate) fn form_in(dir: &Path) -> Result<SaveForm, RecordError> {
    let (meta, kern) = description(dir)?;
    ckptmeta::save_form(&meta, &kern).map_err(RecordError::Module)
}

fn hash_file(dir: &Path, name: &str) -> Result<String, RecordError> {
    sha256_file(&dir.join(name)).map_err(|e| RecordError::Io(e.kind().to_string()))
}

/// The SHA-256 of the three files of the checkpoint in `dir`.
pub fn hash_files(dir: &Path) -> Result<[String; 3], RecordError> {
    Ok([
        hash_file(dir, "boot")?,
        hash_file(dir, "boot.kern")?,
        hash_file(dir, "boot.meta")?,
    ])
}

fn seal_memory(dir: &Path) -> Result<String, RecordError> {
    seal_file(&dir.join("boot")).map_err(|e| RecordError::Io(e.kind().to_string()))
}

impl CheckpointRecord {
    /// Reads the checkpoint in `dir`: hashes its files and decodes the restored instruction pointer.
    pub fn read(
        stamp: &Stamp,
        dir: &Path,
        keys: RestoreKeys,
    ) -> Result<CheckpointRecord, RecordError> {
        let (meta, kern) = description(dir)?;
        let rip = ckptmeta::restored_rip(&meta, &kern).map_err(RecordError::Rip)?;
        ckptmeta::save_form(&meta, &kern).map_err(RecordError::Module)?;
        // The seal is taken before the hashes: a file that changes in between does not match it at the first restore.
        let memory_seal = seal_memory(dir)?;
        Ok(CheckpointRecord {
            stamp: stamp.clone(),
            dir: dir.to_path_buf(),
            hashes: hash_files(dir)?,
            memory_seal,
            keys,
            rip,
        })
    }

    /// Refuses a checkpoint that the `loaded` version of the module did not make: that version must never be given it.
    pub fn check_version(&self, loaded: SaveForm) -> Result<(), RecordError> {
        let (meta, kern) = description(&self.dir)?;
        ckptmeta::check_module(&meta, &kern, loaded).map_err(RecordError::Module)
    }

    /// Whether the files on disk are still the ones recorded. All three are read whole each time; one that cannot be read
    /// counts as changed.
    pub fn unchanged(&self) -> bool {
        let [_, kern, meta] = &self.hashes;
        let same = |name: &str, recorded: &String| {
            hash_file(&self.dir, name).is_ok_and(|now| now == *recorded)
        };
        // The memory takes the longest, so it goes first and the small files are read last, right before the restore.
        seal_memory(&self.dir).is_ok_and(|now| now == self.memory_seal)
            && same("boot.kern", kern)
            && same("boot.meta", meta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-dhyve-ck-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn keys() -> RestoreKeys {
        RestoreKeys::from_event(&Message {
            kind: 1,
            stop_seq: 3,
            branch_count: 1000,
            vtime_ns: 5,
            probe_id: 0,
            arg0: 9,
            vcpu_id: 0,
            ..Message::default()
        })
    }

    fn write_checkpoint(dir: &Path, rip: u64) {
        let (meta, kern) = ckptmeta::synthetic(rip);
        std::fs::write(dir.join("boot"), b"memory").unwrap();
        std::fs::write(dir.join("boot.kern"), kern).unwrap();
        std::fs::write(dir.join("boot.meta"), meta).unwrap();
    }

    #[test]
    fn the_keys_come_from_the_event_in_the_order_a_restore_is_given_them() {
        let names: Vec<_> = keys().options().into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            names,
            [
                "kind",
                "stop_seq",
                "branch_count",
                "vtime_ns",
                "probe_id",
                "probe_arg0",
                "vcpu_id"
            ]
        );
        assert_eq!(keys().options()[1].1, "3");
        assert_eq!(keys().options()[5].1, "9");
    }

    #[test]
    fn a_record_hashes_the_files_and_decodes_the_pointer() {
        let dir = scratch("read");
        write_checkpoint(&dir, 0xffff_ffff_8012_3456);
        let stamp = Stamp::from_counter(1);
        let record = CheckpointRecord::read(&stamp, &dir, keys()).unwrap();
        assert_eq!(record.rip, 0xffff_ffff_8012_3456);
        assert_eq!(record.hashes[0].len(), 64);
        assert!(record.unchanged());
        std::fs::write(dir.join("boot"), b"changed").unwrap();
        assert!(!record.unchanged());
    }

    #[test]
    fn a_change_to_any_one_of_the_three_files_is_seen_and_undoing_it_is_too() {
        let dir = scratch("each");
        write_checkpoint(&dir, 1);
        let record = CheckpointRecord::read(&Stamp::from_counter(1), &dir, keys()).unwrap();
        for name in ["boot", "boot.kern", "boot.meta"] {
            let path = dir.join(name);
            let was = std::fs::read(&path).unwrap();
            let mut one_bit = was.clone();
            *one_bit.last_mut().unwrap() ^= 1;
            std::fs::write(&path, &one_bit).unwrap();
            assert!(!record.unchanged(), "{name} with one bit changed");
            std::fs::remove_file(&path).unwrap();
            assert!(!record.unchanged(), "{name} missing");
            std::fs::write(&path, &was).unwrap();
            assert!(record.unchanged(), "{name} as it was");
        }
    }

    #[test]
    fn the_recorded_hash_of_the_memory_is_still_its_plain_sha256() {
        let dir = scratch("plain");
        write_checkpoint(&dir, 1);
        let record = CheckpointRecord::read(&Stamp::from_counter(1), &dir, keys()).unwrap();
        let plain = hairspring_core::point::encoding::sha256_hex(b"memory");
        assert_eq!(record.hashes[0], plain);
        assert_ne!(record.memory_seal, plain);
    }

    #[test]
    fn a_missing_file_or_an_undecodable_pointer_is_an_error() {
        let stamp = Stamp::from_counter(1);
        let dir = scratch("missing");
        let err = CheckpointRecord::read(&stamp, &dir, keys()).unwrap_err();
        assert!(matches!(err, RecordError::Io(_)));
        assert!(err.to_string().contains("could not be read"));
        write_checkpoint(&dir, 1);
        std::fs::write(dir.join("boot.meta"), b"{}").unwrap();
        let err = CheckpointRecord::read(&stamp, &dir, keys()).unwrap_err();
        assert!(matches!(err, RecordError::Rip(_)));
        assert!(err.to_string().contains("checkpoint"));
        std::fs::remove_file(dir.join("boot")).unwrap();
        assert!(hash_files(&dir).is_err());
    }
}
