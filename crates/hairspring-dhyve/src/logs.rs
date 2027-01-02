//! Bounds on what a VM may write. `run.log` and the serial log have no bound the VM itself keeps, so the sizes are looked
//! at while it runs and a trial that passes a bound is ended and counted as an infrastructure failure. Free space is
//! checked before a trial starts.
use std::path::Path;

const MIB: u64 = 1024 * 1024;
const GIB_KIB: u64 = 1024 * 1024;

/// How many seconds of waiting one `run_log_bytes` is given for. The VM logs its timer while a program only waits: on the one machine
/// measured, 256 MiB lasted 291 and 298 seconds, so this leaves about as much again for what the program prints.
const SECS_PER_RUN_LOG: u64 = 150;

/// The largest each log may grow, and the least free space a trial starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub run_log_bytes: u64,
    pub uart_log_bytes: u64,
    /// The floor of the free-space check, in KiB.
    pub min_free_kib: u64,
}

/// Which log passed its bound, and how large it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breach {
    RunLog(u64),
    UartLog(u64),
}

impl Bounds {
    /// Until a write rate has been measured on a host: 256 MiB for `run.log` (for a trial of up to 150 seconds; a
    /// longer one gets more, see [`Bounds::for_ready`]) and 16 MiB for the serial log, and at least 2 GiB free.
    pub fn interim() -> Bounds {
        Bounds {
            run_log_bytes: 256 * MIB,
            uart_log_bytes: 16 * MIB,
            min_free_kib: 2 * GIB_KIB,
        }
    }

    /// The bounds of a prepare that waits up to `secs` for a program to say `ready`: room in `run.log` for the whole wait, one
    /// trial's bound for each [`SECS_PER_RUN_LOG`] started. The console's bound stays as it is, so a program cannot print more.
    pub fn for_ready(self, secs: u64) -> Bounds {
        Bounds {
            run_log_bytes: self
                .run_log_bytes
                .saturating_mul(secs.div_ceil(SECS_PER_RUN_LOG).max(1)),
            ..self
        }
    }

    /// The shortest wait whose `run.log` may be larger than that of a wait of `secs`.
    pub fn next_ready_step(secs: u64) -> u64 {
        secs.div_ceil(SECS_PER_RUN_LOG)
            .max(1)
            .saturating_mul(SECS_PER_RUN_LOG)
            .saturating_add(1)
    }

    /// The first log past its bound, if any.
    pub fn breach(&self, run_log_len: u64, uart_log_len: u64) -> Option<Breach> {
        if run_log_len > self.run_log_bytes {
            Some(Breach::RunLog(run_log_len))
        } else if uart_log_len > self.uart_log_bytes {
            Some(Breach::UartLog(uart_log_len))
        } else {
            None
        }
    }

    /// What the bytes a prepare writes come to: the guest's memory twice (the memory file the run writes, and the checkpoint
    /// that is kept from it) and the image built for the run. The logs and the floor are added by `required_free_kib`.
    pub fn prepare_bytes(memory_bytes: u64, image_bytes: u64) -> u64 {
        memory_bytes.saturating_mul(2).saturating_add(image_bytes)
    }

    /// The free space `vms` trials at once need: for each, both logs at their bound and the copy of its memory that it writes at
    /// its end; once, the checkpoint; and the floor, which is left to the host.
    pub fn required_free_kib_at_once(
        &self,
        vms: u64,
        memory_bytes: u64,
        checkpoint_bytes: u64,
    ) -> u64 {
        let each = self
            .run_log_bytes
            .saturating_add(self.uart_log_bytes)
            .saturating_add(memory_bytes);
        let want = each.saturating_mul(vms).saturating_add(checkpoint_bytes);
        (want / 1024).saturating_add(self.min_free_kib)
    }

    /// The free space a trial needs: both bounds plus the checkpoint it restores, but never under the floor.
    pub fn required_free_kib(&self, checkpoint_bytes: u64) -> u64 {
        let want = self
            .run_log_bytes
            .saturating_add(self.uart_log_bytes)
            .saturating_add(checkpoint_bytes);
        (want / 1024).max(self.min_free_kib)
    }
}

/// The size of a file now; a file that is not there yet is empty.
pub fn len_now(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// The available space in KiB from the output of `df -Pk <dir>`.
pub fn parse_free_kib(text: &str) -> Option<u64> {
    let line = text.lines().rfind(|l| !l.trim().is_empty())?;
    let columns: Vec<&str> = line.split_whitespace().collect();
    columns.get(3)?.parse().ok()
}

/// How much of a log is kept when a trial or a prepare ends in a finding or an error.
pub const KEPT_TAIL_BYTES: u64 = 1024 * 1024;

/// Cuts the file at `path` down to its last [`KEPT_TAIL_BYTES`]. A file that is not there is left alone.
pub fn keep_tail(path: &Path) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = crate::safe_open::open_regular(path) else {
        return;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return;
    };
    if len <= KEPT_TAIL_BYTES {
        return;
    }
    let mut tail = Vec::new();
    let read = file
        .seek(SeekFrom::Start(len - KEPT_TAIL_BYTES))
        .and_then(|_| file.take(KEPT_TAIL_BYTES).read_to_end(&mut tail));
    if read.is_ok() {
        let _ = std::fs::write(path, tail);
    }
}

/// The size of the files directly in `dir`.
pub fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .fold(0u64, |sum, m| sum.saturating_add(m.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interim_bounds_are_256_mib_and_16_mib_and_a_2_gib_floor() {
        let b = Bounds::interim();
        assert_eq!(b.run_log_bytes, 268_435_456);
        assert_eq!(b.uart_log_bytes, 16 * 1024 * 1024);
        assert_eq!(b.min_free_kib, 2_097_152);
    }

    #[test]
    fn three_at_once_need_three_logs_and_three_memories_one_checkpoint_and_the_floor() {
        let b = Bounds::interim();
        let gib = 1024 * MIB;
        assert_eq!(
            b.required_free_kib_at_once(3, 3 * gib, 3 * gib),
            (3 * (256 + 16 + 3072) + 3072 + 2048) * 1024
        );
    }

    #[test]
    fn a_wait_for_ready_has_room_in_the_run_log_for_all_of_its_time() {
        let b = Bounds::interim();
        for (secs, times) in [(1, 1), (150, 1), (151, 2), (900, 6), (3600, 24)] {
            let ready = b.for_ready(secs);
            assert_eq!(ready.run_log_bytes, times * 256 * MIB, "{secs} s");
            assert_eq!(ready.uart_log_bytes, b.uart_log_bytes);
            assert_eq!(ready.min_free_kib, b.min_free_kib);
            // What the machine wrote while a server only waited: 256 MiB in 291 seconds.
            assert!(ready.run_log_bytes > secs * 256 * MIB / 291, "{secs} s");
        }
        assert_eq!(b.for_ready(u64::MAX).run_log_bytes, u64::MAX);
        for secs in [1, 149, 150, 151, 900, 3449] {
            let (now, next) = (b.for_ready(secs), Bounds::next_ready_step(secs));
            assert!(
                b.for_ready(next).run_log_bytes > now.run_log_bytes,
                "{secs}"
            );
            assert_eq!(b.for_ready(next - 1), now, "{secs}");
        }
    }

    #[test]
    fn a_log_past_its_bound_is_a_breach_and_one_at_it_is_not() {
        let b = Bounds {
            run_log_bytes: 100,
            uart_log_bytes: 10,
            min_free_kib: 1,
        };
        assert_eq!(b.breach(100, 10), None);
        assert_eq!(b.breach(101, 0), Some(Breach::RunLog(101)));
        assert_eq!(b.breach(0, 11), Some(Breach::UartLog(11)));
        assert_eq!(b.breach(200, 20), Some(Breach::RunLog(200)));
    }

    #[test]
    fn the_free_space_needed_is_the_larger_of_the_floor_and_the_bounds_plus_the_checkpoint() {
        let b = Bounds::interim();
        assert_eq!(b.required_free_kib(0), 2_097_152);
        let big = 4 * 1024 * MIB;
        assert_eq!(
            b.required_free_kib(big),
            (256 * MIB + 16 * MIB + big) / 1024
        );
        assert_eq!(b.required_free_kib(u64::MAX), u64::MAX / 1024);
    }

    #[test]
    fn a_prepare_needs_the_memory_twice_and_the_image_and_the_logs() {
        let b = Bounds::interim();
        let need = b.required_free_kib(Bounds::prepare_bytes(2048 * MIB, 300 * MIB));
        assert_eq!(
            need,
            (256 * MIB + 16 * MIB + 2 * 2048 * MIB + 300 * MIB) / 1024
        );
        // At the default memory the floor still decides.
        let small = b.required_free_kib(Bounds::prepare_bytes(256 * MIB, 48 * MIB));
        assert_eq!(small, 2_097_152);
        assert_eq!(Bounds::prepare_bytes(u64::MAX, 1), u64::MAX);
    }

    #[test]
    fn free_space_is_read_from_the_available_column_of_the_last_line() {
        let text = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/ada0p2 100000 40000 60000 40% /var\n";
        assert_eq!(parse_free_kib(text), Some(60_000));
        assert_eq!(parse_free_kib(""), None);
        assert_eq!(parse_free_kib("Filesystem\n"), None);
        assert_eq!(parse_free_kib("a b c x d e\n"), None);
    }

    #[test]
    fn a_long_log_is_cut_to_its_last_mebibyte_and_a_short_one_is_left() {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let long = dir.join("long");
        let mut bytes = vec![b'a'; KEPT_TAIL_BYTES as usize];
        bytes.extend_from_slice(b"END");
        std::fs::write(&long, &bytes).unwrap();
        keep_tail(&long);
        let kept = std::fs::read(&long).unwrap();
        assert_eq!(kept.len() as u64, KEPT_TAIL_BYTES);
        assert!(kept.ends_with(b"END"));
        let short = dir.join("short");
        std::fs::write(&short, b"abc").unwrap();
        keep_tail(&short);
        assert_eq!(std::fs::read(&short).unwrap(), b"abc");
        keep_tail(&dir.join("none"));
    }

    #[test]
    fn sizes_of_missing_files_and_directories_are_zero_and_files_are_summed() {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(len_now(&dir.join("none")), 0);
        assert_eq!(dir_bytes(&dir), 0);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("b"), [0u8; 5]).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        assert_eq!(len_now(&dir.join("a")), 10);
        assert_eq!(dir_bytes(&dir), 15);
    }
}
