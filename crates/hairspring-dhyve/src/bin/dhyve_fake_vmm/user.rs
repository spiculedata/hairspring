//! The stand-in's part for a guest that runs a user's program (`user` in a start's words).
//!
//! On a make run the stand-in reads the initial RAM disk it was given, finds the archive appended after the base image,
//! and writes what it holds to `user_image.log`, one line per entry: `<name> mode=<octal> bytes=<n>`, and for the three
//! data files the text, with each NUL shown as `\0`. It then prints `HS_USER_GUEST 1`, as a guest that can run user
//! programs does. `launch_fail` prints the launcher's launch-failure line instead of reporting ready.
//!
//! What the program printed is scripted in the `events` file, one serial line each, already in frames (`O text`,
//! `E text`), and `exit=N` or `signal=N` gives the exit report as for any other guest.
use super::scenario::Fake;
use hairspring_dhyve::cpio::{first_archive, read_entries};

const DATA_FILES: [&[u8]; 3] = [b"hs/argv", b"hs/env", b"hs/cwd"];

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
    let entries = first_archive(&bytes).and_then(|at| read_entries(&bytes[at..]).ok());
    let Some(entries) = entries else {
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
