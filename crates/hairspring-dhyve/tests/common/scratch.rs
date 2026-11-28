//! Scratch directories for tests that bind a Unix socket. A socket path must fit the platform's address (about 100 bytes), so
//! a build whose target directory is long falls back to a short directory under `/tmp` instead of failing.
use std::path::{Path, PathBuf};

/// The most a socket path inside a scratch directory may take.
pub const MAX_SOCKET: usize = 100;
/// The longest name a test puts in a scratch directory (`/s123`, `/fake/...` are shorter than the sockets here).
const SOCKET_ROOM: usize = 16;
const FALLBACK: &str = "/tmp";

/// `<base>/<name>` if a socket inside it fits, otherwise `/tmp/<name>`.
pub fn scratch_dir(base: &Path, name: &str) -> PathBuf {
    let wanted = base.join(name);
    if wanted.as_os_str().len() + SOCKET_ROOM <= MAX_SOCKET {
        wanted
    } else {
        Path::new(FALLBACK).join(name)
    }
}
