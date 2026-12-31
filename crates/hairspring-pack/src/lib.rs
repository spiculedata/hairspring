//! The file that `hairspring compose pack` writes for a Docker Compose project: one uncompressed tar with a manifest, the plan
//! that the guest reads, and the files of the images. Experimental and off by default.
//!
//! This crate knows the formats and their limits. It runs nothing and opens no path of its own.
//!
//! Members, in this order:
//!
//! | Name | What it is |
//! |---|---|
//! | `manifest.json` | the version, and the name, size and SHA-256 of every other member ([`manifest`]) |
//! | `plan.txt` | what the guest starts, and how ([`plan`]) |
//! | `images/<sha256>.cpio` | the files of one image. Image `k` of the plan is the `k`-th of these, counted from 0 |
//! | `binds/<k>.cpio` | one mounted file or folder. Its first entry is [`BIND_ENTRY`]: the file, or the folder with all else below it |
//! | `files/<k>` | the bytes of one secret or config |
//!
//! The archives are `newc` cpio ([`cpio`]) with the owners, modes and times the files had. Several names of one file share
//! an inode number; the first of them holds the bytes and the others have a size of 0.
pub mod cpio;
pub mod manifest;
pub mod plan;
pub mod read;
pub mod tar;

/// The name of the first entry of `binds/<k>.cpio`.
pub const BIND_ENTRY: &str = "data";
/// The longest name or link target in an archive. The kernel drops an entry whose name is over 4095 bytes without a word, and
/// the host puts a folder of its own before each name.
pub const MAX_NAME_BYTES: usize = 4000;
/// The longest name of one file or folder. No Linux file system takes more.
pub const MAX_COMPONENT_BYTES: usize = 255;

/// The most that the names of all files in a pack may take.
pub const MAX_ALL_NAMES_BYTES: u64 = 64 * 1024 * 1024;

/// The largest secret or config. Docker's own limit for one is half of it.
pub const MAX_SECRET_BYTES: u64 = 1024 * 1024;

/// The name of an image's member.
pub fn image_member(sha256: &str) -> String {
    format!("images/{sha256}.cpio")
}

/// The name of a mounted file or folder's member.
pub fn bind_member(index: usize) -> String {
    format!("binds/{index}.cpio")
}

/// The name of a secret or config's member.
pub fn file_member(index: usize) -> String {
    format!("files/{index}")
}
