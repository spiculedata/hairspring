//! The stand-in's part for a guest that runs a user's program (`user` in a start's words).
//!
//! On a make run the stand-in reads the initial RAM disk it was given, finds the archive appended after the base image,
//! and writes what it holds to `user_image.log`, one line per entry: `<name> mode=<octal> bytes=<n>`, and for the three
//! data files the text, with each NUL shown as `\0`. It then prints `HS_USER_GUEST 1`, as a guest that can run user
//! programs does. `launch_fail` prints the launcher's launch-failure line instead of reporting ready.
//!
//! What the program printed is scripted in the `events` file, one serial line each, already in frames (`O text`,
//! `E text`), and `exit=N` or `signal=N` gives the exit report as for any other guest.
//!
//! Ready mode (the image's archive holds `hs/ready`): the lines in the `pre_ready_events` file are the program's output before it
//! says `ready`, printed before `HS_READY`. The words `ready_fail=STAGE` (with `ready_fail_n=N`) end the start with the
//! launcher's failure line for that stage instead, and `never_ready` ends it with neither: the program never says it. After the
//! restore, the stand-in ends the trial with `HS_SEED_READ 1` before the exit report, or `0` for `seed_read=0`, or no line for
//! `no_seed_read_line`.
//!
//! A Compose project (the archive holds `hs/plan.txt`) is a start in ready mode whose `pre_ready_events` and `events` are the lines of the
//! guest's supervisor (`HS_SVC 0 db`, `O0 text`, `HS_SVC_END 0 1`); `ready_fail=STAGE` gives its failure line, and no `HS_SEED_READ`
//! line is printed.
use super::scenario::Fake;
use hairspring_dhyve::image::{archive_entries, plain_archive_entries};

const DATA_FILES: [&[u8]; 6] = [
    b"hs/argv",
    b"hs/env",
    b"hs/cwd",
    b"hs/ready",
    b"hs/branch",
    b"hs/plan.txt",
];

/// Whether the image is one of a Compose project: its archive holds a plan of services. Such a guest hands its test the seed
/// itself, and so has no line that says whether a program took it.
pub fn is_compose_image(fake: &Fake) -> bool {
    fake.read("user_image.log")
        .lines()
        .any(|l| l.starts_with("hs/plan.txt mode="))
}

/// Whether the image the stand-in was given asks for ready mode: its archive holds `hs/ready`, as the real guest's `init` looks
/// for. `user_image.log` is what [`log_image`] wrote.
pub fn is_ready_image(fake: &Fake) -> bool {
    fake.read("user_image.log")
        .lines()
        .any(|l| l.starts_with("hs/ready mode="))
}

fn shown(data: &[u8]) -> String {
    data.iter()
        .map(|b| match b {
            0 => "\\0".to_string(),
            0x20..=0x7e => char::from(*b).to_string(),
            other => format!("\\x{other:02x}"),
        })
        .collect()
}

/// Writes what the image's appended archive holds to `user_image.log`.
pub fn log_image(fake: &Fake, initrd: &str) {
    let Ok(bytes) = std::fs::read(initrd) else {
        fake.append("user_image.log", "unreadable");
        return;
    };
    let entries = archive_entries(&bytes).or_else(|_| plain_archive_entries(&bytes));
    let Ok(entries) = entries else {
        fake.append("user_image.log", "no archive");
        return;
    };
    for entry in entries {
        let name = String::from_utf8_lossy(&entry.name).into_owned();
        fake.append(
            "user_image.log",
            &format!("{name} mode={:o} bytes={}", entry.mode, entry.data.len()),
        );
        if DATA_FILES.contains(&entry.name.as_slice()) {
            fake.append("user_image.log", &format!("{name}: {}", shown(&entry.data)));
        }
    }
}

/// The image line a guest of the words prints: `features=1a off=-` unless the words say otherwise.
pub fn image_line(words: &[String]) -> String {
    let value = |key: &str, default: &str| {
        words
            .iter()
            .find_map(|w| w.strip_prefix(&format!("{key}=")))
            .unwrap_or(default)
            .to_string()
    };
    format!(
        "HS_IMAGE features={} off={}",
        value("img_features", "1a"),
        value("img_off", "-")
    )
}
