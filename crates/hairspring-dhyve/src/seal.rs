//! A digest of a whole file that is quick to take again: what a checkpoint's memory file is checked with before every restore.
//!
//! Every byte of the file is read, and any change to its content or its length gives another seal, as with a plain SHA-256 of
//! the file. Two things make it quicker. Most of a small guest's memory is zeros, so a page of zeros is recognised by comparing it
//! and is left out of what is hashed; and the file is taken in segments on several threads.
//!
//! Leaving the zeros out loses nothing. A segment's digest is over a list of its other pages, each after a header that holds
//! its place, so a page that is not in the list is known to be zeros. The seal is over the file's length and the segments'
//! digests in order. The length and the place together say how long a page is (only the file's last page can be short), so the
//! header does not repeat it. Two different files therefore give two different texts to SHA-256.
//!
//! A seal is compared with one taken by the same process or, for a kept save, with the one in its record (see `kept`). It is not the
//! file's SHA-256. A change to how it is made must change the version of that record.
use crate::safe_open::open_regular;
use hairspring_core::point::encoding::sha256_hex;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::Builder;

const PAGE_BYTES: usize = 4096;
/// What one thread reads and hashes at a time.
const SEGMENT_BYTES: usize = 4 * 1024 * 1024;
/// One SHA-256 block, so that the pages after it stay aligned to blocks.
const HEADER_BYTES: usize = 64;
/// More threads than this gain little: the reads share one memory bus.
const MAX_WORKERS: usize = 4;
const ZERO_PAGE: [u8; PAGE_BYTES] = [0; PAGE_BYTES];

/// The seal of the file at `path`, which must be a regular file and not a link.
pub(crate) fn seal_file(path: &Path) -> Result<String> {
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    seal_with(path, workers.min(MAX_WORKERS), Builder::new)
}

/// [`seal_file`] on `workers` threads, this one included; `builder` makes the others. How many there are does not change the
/// seal.
fn seal_with(path: &Path, workers: usize, builder: fn() -> Builder) -> Result<String> {
    let file = open_regular(path)?;
    let len = file.metadata()?.len();
    seal_of_length(&file, len, workers, builder)
}

/// The seal of `file`, which had `len` bytes when it was opened.
fn seal_of_length(
    file: &File,
    len: u64,
    workers: usize,
    builder: fn() -> Builder,
) -> Result<String> {
    let segments = len.div_ceil(SEGMENT_BYTES as u64);
    let next = AtomicU64::new(0);
    let work = || seal_segments(file, len, segments, &next);
    let parts = std::thread::scope(|scope| {
        // This thread takes segments too, so a thread that the system does not give costs time and nothing else.
        let others: Vec<_> = (1..workers)
            .filter_map(|_| builder().spawn_scoped(scope, work).ok())
            .collect();
        let mine = work();
        let joined = others.into_iter().map(|other| {
            other
                .join()
                .unwrap_or_else(|_| Err(Error::other("a thread that reads the file ended early")))
        });
        std::iter::once(mine).chain(joined).collect::<Vec<_>>()
    });
    let parts: Vec<Vec<(u64, String)>> = parts.into_iter().collect::<Result<_>>()?;
    same_length(file, len)?;
    let mut digests = parts.concat();
    digests.sort_unstable();
    let mut text = format!("{len}\n");
    for (_, digest) in &digests {
        text.push_str(digest);
        text.push('\n');
    }
    Ok(sha256_hex(text.as_bytes()))
}

/// Refuses a file that no longer has `len` bytes: one that grew while it was read has bytes that nobody looked at.
fn same_length(file: &File, len: u64) -> Result<()> {
    if file.metadata()?.len() == len {
        return Ok(());
    }
    Err(Error::new(
        ErrorKind::InvalidData,
        "the file's length changed while it was read",
    ))
}

/// Takes segments from `next` until there are none left; gives each one's number and digest.
fn seal_segments(
    file: &File,
    len: u64,
    segments: u64,
    next: &AtomicU64,
) -> Result<Vec<(u64, String)>> {
    let mut bytes = vec![0; SEGMENT_BYTES];
    let mut listed = Vec::new();
    let mut digests = Vec::new();
    loop {
        let number = next.fetch_add(1, Ordering::Relaxed);
        if number >= segments {
            return Ok(digests);
        }
        let start = number * SEGMENT_BYTES as u64;
        let size = (len - start).min(SEGMENT_BYTES as u64) as usize;
        // A file that got shorter is an error here, not a shorter segment.
        file.read_exact_at(&mut bytes[..size], start)?;
        list_pages(&bytes[..size], &mut listed);
        digests.push((number, sha256_hex(&listed)));
    }
}

/// Writes into `listed` every page of `segment` that is not all zeros, each after its header.
fn list_pages(segment: &[u8], listed: &mut Vec<u8>) {
    listed.clear();
    for (place, page) in segment.chunks(PAGE_BYTES).enumerate() {
        if *page == ZERO_PAGE[..page.len()] {
            continue;
        }
        let mut header = [0; HEADER_BYTES];
        header[..8].copy_from_slice(&(place as u64).to_le_bytes());
        listed.extend_from_slice(&header);
        listed.extend_from_slice(page);
    }
}

#[cfg(test)]
#[path = "seal_tests.rs"]
mod tests;
