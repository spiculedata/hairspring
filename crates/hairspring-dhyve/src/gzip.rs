//! A gzip stream that is the same bytes for the same input on every machine: the program's archive is compressed with it, so
//! that the image, and the id of the input it goes into, do not depend on the host.
//!
//! What makes it so: one compressor, `miniz_oxide`, pure Rust, at a pinned level and with no threads (`flate2` is not used
//! because it picks its engine by the build's features, and another crate in the same build can change the choice); a header
//! with no time, no name and no host byte; and input fed to the compressor in blocks of one fixed size, whatever size the
//! caller wrote in. The trailer is the CRC-32 and the length of the input. The kernel's decoder does not check them (images with a flipped bit
//! booted), so this module's own [`gunzip`] is where they are checked.
use miniz_oxide::deflate::core::CompressorOxide;
use miniz_oxide::deflate::stream::deflate;
use miniz_oxide::deflate::CompressionLevel;
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use std::io::{self, Write};

/// The level, fixed. Changing it changes every image.
const LEVEL: CompressionLevel = CompressionLevel::DefaultLevel;
/// The label of the encoding in a bundle: what the format, the level and the compressor's version are called. A test holds the
/// version to the one in `Cargo.lock`, so a new compressor cannot go unlabelled.
pub const ENCODING: &str = "gzip, deflate level 6, miniz_oxide 0.9.1";
/// Gzip's magic, the method (deflate), no flags, no time, no extra flags and the operating system byte for Unix.
const HEADER: [u8; 10] = [0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03];
const TRAILER_BYTES: usize = 8;
/// How much input the compressor is given at a time, and how much output room it has.
const BLOCK: usize = 64 * 1024;

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

/// Writes `W` a gzip stream of everything written to it. `finish` must be called to end the stream.
pub struct GzipWriter<W: Write> {
    out: W,
    compressor: Box<CompressorOxide>,
    block: Vec<u8>,
    crc: crc32fast::Hasher,
    length: u64,
    started: bool,
}

impl<W: Write> GzipWriter<W> {
    pub fn new(out: W) -> GzipWriter<W> {
        GzipWriter {
            out,
            compressor: Box::new(CompressorOxide::with_format_and_level(
                DataFormat::Raw,
                LEVEL,
            )),
            block: Vec::with_capacity(BLOCK),
            crc: crc32fast::Hasher::new(),
            length: 0,
            started: false,
        }
    }

    fn start(&mut self) -> io::Result<()> {
        if !self.started {
            self.started = true;
            self.out.write_all(&HEADER)?;
        }
        Ok(())
    }

    /// Gives the compressor `input`, and writes out what it produces. With `MZFlush::Finish` it runs to the end of the stream.
    fn feed(&mut self, mut input: &[u8], flush: MZFlush) -> io::Result<()> {
        self.start()?;
        let mut room = vec![0u8; BLOCK];
        loop {
            let step = deflate(&mut self.compressor, input, &mut room, flush);
            self.out.write_all(&room[..step.bytes_written])?;
            input = &input[step.bytes_consumed..];
            match step.status {
                Ok(MZStatus::StreamEnd) => return Ok(()),
                Ok(_) | Err(MZError::Buf) => {}
                Err(_) => return Err(broken("the compressor failed")),
            }
            let room_left = step.bytes_written < room.len();
            if flush != MZFlush::Finish && input.is_empty() && room_left {
                return Ok(());
            }
            if step.bytes_consumed == 0 && step.bytes_written == 0 {
                return Err(broken("the compressor made no progress"));
            }
        }
    }

    fn feed_block(&mut self) -> io::Result<()> {
        let block = std::mem::take(&mut self.block);
        let fed = self.feed(&block, MZFlush::None);
        self.block = block;
        self.block.clear();
        fed
    }

    /// Ends the stream and returns the writer's output.
    pub fn finish(mut self) -> io::Result<W> {
        let last = std::mem::take(&mut self.block);
        self.feed(&last, MZFlush::Finish)?;
        let mut trailer = Vec::with_capacity(TRAILER_BYTES);
        trailer.extend_from_slice(&self.crc.clone().finalize().to_le_bytes());
        trailer.extend_from_slice(&(self.length as u32).to_le_bytes());
        self.out.write_all(&trailer)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for GzipWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.crc.update(bytes);
        self.length += bytes.len() as u64;
        let mut rest = bytes;
        while !rest.is_empty() {
            let take = (BLOCK - self.block.len()).min(rest.len());
            self.block.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.block.len() == BLOCK {
                self.feed_block()?;
            }
        }
        Ok(bytes.len())
    }

    /// Does not end a block: where the compressor's blocks end must not depend on when a caller flushes.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Where a gzip stream written by [`GzipWriter`] starts in `bytes`, looking at four-byte aligned places only (which is where
/// the kernel looks after the first archive).
pub fn find_stream(bytes: &[u8]) -> Option<usize> {
    (0..bytes.len().saturating_sub(HEADER.len() - 1))
        .step_by(4)
        .find(|at| bytes[*at..].starts_with(&HEADER))
}

/// What the stream that starts at `bytes[0]` and runs to the end of `bytes` holds (an image ends with its stream). The
/// trailer's CRC-32 and length are checked (the kernel does not check them).
pub fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, io::Error> {
    let body = bytes
        .strip_prefix(&HEADER)
        .filter(|body| body.len() >= TRAILER_BYTES)
        .ok_or_else(|| broken("not a stream this module wrote"))?;
    let (deflated, trailer) = body.split_at(body.len() - TRAILER_BYTES);
    let data = miniz_oxide::inflate::decompress_to_vec(deflated)
        .map_err(|_| broken("the compressed data is damaged"))?;
    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let length = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    if crc != crc32fast::hash(&data) || length != data.len() as u32 {
        return Err(broken("the trailer does not match the data"));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(chunks: &[&[u8]]) -> Vec<u8> {
        let mut w = GzipWriter::new(Vec::new());
        for c in chunks {
            w.write_all(c).unwrap();
        }
        w.finish().unwrap()
    }

    /// Input that neither repeats nor is random: some of it compresses, some does not.
    fn mixed(len: usize) -> Vec<u8> {
        let mut x = 0x2545_f491u32;
        (0..len)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                if (i / 5000) % 2 == 0 {
                    (i % 251) as u8
                } else {
                    x as u8
                }
            })
            .collect()
    }

    #[test]
    fn what_is_written_comes_back_whole() {
        for len in [0usize, 1, 4095, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK + 17] {
            let data = mixed(len);
            assert_eq!(gunzip(&pack(&[&data])).unwrap(), data, "{len}");
        }
    }

    #[test]
    fn the_same_bytes_come_out_however_the_caller_cut_the_input() {
        let data = mixed(2 * BLOCK + 999);
        let whole = pack(&[&data]);
        let ones: Vec<&[u8]> = data.chunks(1).collect();
        assert_eq!(pack(&ones), whole);
        let odd: Vec<&[u8]> = data.chunks(7919).collect();
        assert_eq!(pack(&odd), whole);
    }

    #[test]
    fn a_flush_by_the_caller_changes_nothing() {
        let data = mixed(BLOCK + 5);
        let mut w = GzipWriter::new(Vec::new());
        w.write_all(&data[..100]).unwrap();
        w.flush().unwrap();
        w.write_all(&data[100..]).unwrap();
        assert_eq!(w.finish().unwrap(), pack(&[&data]));
    }

    #[test]
    fn the_header_has_no_time_name_or_host_and_the_trailer_is_the_crc_and_length() {
        let bytes = pack(&[b"hello hello hello hello"]);
        assert_eq!(&bytes[..10], &HEADER);
        let n = bytes.len();
        assert_eq!(
            &bytes[n - 8..n - 4],
            &crc32fast::hash(b"hello hello hello hello").to_le_bytes()
        );
        assert_eq!(&bytes[n - 4..], &23u32.to_le_bytes());
    }

    /// The compressor and its level are part of what an id means. If this fails after an update of `miniz_oxide`, every image
    /// has changed: say so in the change log, and do not bump the number here without it.
    #[test]
    fn the_bytes_for_a_fixed_input_are_pinned() {
        let bytes = pack(&[&mixed(200_000)]);
        assert_eq!(
            hairspring_core::point::encoding::sha256_hex(&bytes),
            "95b44080c031435670702e741fb41af4e7355438b67b2e64b385b96030c667ab"
        );
    }

    #[test]
    fn a_stream_with_a_damaged_trailer_or_data_is_refused() {
        let mut bytes = pack(&[&mixed(10_000)]);
        let n = bytes.len();
        bytes[n - 5] ^= 1;
        assert!(gunzip(&bytes).is_err());
        let mut bytes = pack(&[&mixed(10_000)]);
        bytes[20] ^= 0xff;
        assert!(gunzip(&bytes).is_err());
        assert!(gunzip(b"not a stream at all").is_err());
    }

    #[test]
    fn a_stream_is_found_only_at_an_aligned_place() {
        let mut image = b"base".to_vec();
        let at = image.len();
        image.extend(pack(&[b"x"]));
        assert_eq!(find_stream(&image), Some(at));
        let mut odd = b"bas".to_vec();
        odd.extend(pack(&[b"x"]));
        assert_eq!(find_stream(&odd), None);
    }

    #[test]
    fn a_failing_writer_is_an_error_not_a_panic() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("full"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut w = GzipWriter::new(Full);
        let wrote = w.write_all(&mixed(3 * BLOCK));
        assert!(wrote.is_err() || w.finish().is_err());
    }

    #[test]
    fn the_encoding_names_the_compressor_version_that_cargo_lock_pins() {
        let lock =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
                .expect("Cargo.lock");
        let (_, after) = lock
            .split_once("name = \"miniz_oxide\"\nversion = \"")
            .expect("miniz_oxide in Cargo.lock");
        let version = after.split('"').next().unwrap();
        assert!(
            ENCODING.ends_with(&format!("miniz_oxide {version}")),
            "{ENCODING} against {version}"
        );
    }
}
