//! The socket a VM leaves behind. Each VM makes a socket named for it in the socket directory (`/var/run/bhyve`) and does
//! not remove it when it is destroyed. After a VM is destroyed the socket of that exact name is removed, when it is a
//! socket and belongs to this user. Nothing else in the directory is ever touched, whatever it is called, and the
//! directory is never listed: the one path is built from a name that has passed the VM name grammar.
use crate::vmname::VmName;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

/// What became of the socket of a destroyed VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    Removed,
    /// There was nothing of that name.
    Absent,
    /// Something of that name is there and is not a socket (a link included); it was left.
    NotASocket,
    /// A socket of that name belongs to another user; it was left.
    NotOurs,
    /// The socket is ours and could not be removed.
    Failed(std::io::ErrorKind),
}

impl Cleanup {
    /// The warning to give, when the outcome is one to warn of.
    pub fn warning(self, name: &VmName, dir: &Path) -> Option<String> {
        let path = dir.join(name.as_str()).display().to_string();
        match self {
            Cleanup::Removed | Cleanup::Absent => None,
            Cleanup::NotASocket => Some(format!("{path} is not a socket and was left in place")),
            Cleanup::NotOurs => Some(format!(
                "{path} belongs to another user and was left in place"
            )),
            Cleanup::Failed(kind) => Some(format!(
                "{path} could not be removed after the VM was destroyed ({kind})"
            )),
        }
    }
}

/// Removes the socket `dir/<name>` if it is a socket owned by `uid`.
pub fn remove_own_socket(dir: &Path, name: &VmName, uid: u32) -> Cleanup {
    let path = dir.join(name.as_str());
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Cleanup::Absent,
        Err(e) => return Cleanup::Failed(e.kind()),
    };
    if !meta.file_type().is_socket() {
        return Cleanup::NotASocket;
    }
    if meta.uid() != uid {
        return Cleanup::NotOurs;
    }
    match std::fs::remove_file(&path) {
        Ok(()) => Cleanup::Removed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Cleanup::Absent,
        Err(e) => Cleanup::Failed(e.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::effective_uid;
    use crate::vmname::Stamp;
    use std::os::unix::net::UnixListener;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hs-leftover-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn name(run: u32) -> VmName {
        VmName::new(&Stamp::parse("20250101T0000Z").unwrap(), run).unwrap()
    }

    fn socket_at(dir: &Path, name: &VmName) {
        // The listener is dropped at once; the socket file stays, as a VM's does.
        drop(UnixListener::bind(dir.join(name.as_str())).unwrap());
    }

    #[test]
    fn our_own_socket_of_that_exact_name_is_removed_and_no_other_entry_is() {
        let dir = scratch("exact");
        let (mine, other) = (name(1), name(2));
        socket_at(&dir, &mine);
        socket_at(&dir, &other);
        std::fs::write(dir.join("notes"), b"x").unwrap();
        assert_eq!(
            remove_own_socket(&dir, &mine, effective_uid()),
            Cleanup::Removed
        );
        assert!(!dir.join(mine.as_str()).exists());
        assert!(dir.join(other.as_str()).exists(), "another VM's socket");
        assert!(dir.join("notes").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_with_nothing_behind_it_is_absent() {
        let dir = scratch("absent");
        assert_eq!(
            remove_own_socket(&dir, &name(1), effective_uid()),
            Cleanup::Absent
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_regular_file_a_directory_and_a_link_of_that_name_are_left() {
        let dir = scratch("kinds");
        let n = name(1);
        let path = dir.join(n.as_str());
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(
            remove_own_socket(&dir, &n, effective_uid()),
            Cleanup::NotASocket
        );
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(
            remove_own_socket(&dir, &n, effective_uid()),
            Cleanup::NotASocket
        );
        assert!(path.is_dir());
        std::fs::remove_dir(&path).unwrap();
        // A link to a real socket of ours is still a link: it is not followed and not removed.
        let target = dir.join("target.sock");
        drop(UnixListener::bind(&target).unwrap());
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert_eq!(
            remove_own_socket(&dir, &n, effective_uid()),
            Cleanup::NotASocket
        );
        assert!(target.exists());
        assert!(std::fs::symlink_metadata(&path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_socket_that_belongs_to_another_user_is_left() {
        let dir = scratch("foreign");
        let n = name(1);
        socket_at(&dir, &n);
        let not_me = effective_uid().wrapping_add(1);
        assert_eq!(remove_own_socket(&dir, &n, not_me), Cleanup::NotOurs);
        assert!(dir.join(n.as_str()).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_socket_that_cannot_be_removed_is_a_failure_with_a_warning_naming_the_path() {
        use std::os::unix::fs::PermissionsExt;
        if effective_uid() == 0 {
            return;
        }
        let dir = scratch("stuck");
        let n = name(1);
        socket_at(&dir, &n);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = remove_own_socket(&dir, &n, effective_uid());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(outcome, Cleanup::Failed(_)), "{outcome:?}");
        let warning = outcome.warning(&n, &dir).unwrap();
        assert!(warning.contains(n.as_str()), "{warning}");
        assert!(Cleanup::Removed.warning(&n, &dir).is_none());
        assert!(Cleanup::Absent.warning(&n, &dir).is_none());
        assert!(Cleanup::NotOurs.warning(&n, &dir).is_some());
        assert!(Cleanup::NotASocket.warning(&n, &dir).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
