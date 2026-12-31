//! What a run says when a program that is saved once it is ready does not get that far, and the check that the guest image can
//! do it at all (the experimental ready mode, see `docs/experimental-dhyve-backend.md`).
//!
//! Every message is a few plain sentences: what happened, what to do, and the end of the program's own output, so that the
//! reason is in the message and the log need not be opened. They are errors of the run, never findings: no trial has run.
use crate::error::{InfraError, InfraKind};
use crate::frames::decode;
use crate::logs::Bounds;
use crate::safe_open::open_regular;
use crate::user_judge::{first_launch_failure, safe_chars};
use hairspring_engine::config::DHYVE_MAX_READY_TIMEOUT_SECS;
use std::io::Read;
use std::path::Path;

/// How many of the program's last lines a message shows, at most, and how many characters of each.
const TAIL_LINES: usize = 8;
const TAIL_LINE_CHARS: usize = 300;
/// Shown where text was left out: the end of a cut line, a run of stack frames, or the lines before the ones shown.
const CUT_MARK: &str = "…";
/// A message is at most this long, the longest an error text is kept whole (see `RunOutcome::with_texts_fitted`), so that the
/// end of the program's output is never the part that is cut off.
const MESSAGE_CHARS: usize = hairspring_engine::trial_log::MAX_REASON_CHARS;
/// The most bytes of a guest image that are looked at for the marks below.
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

/// A string only a launcher that has ready mode holds: the line it writes at the end of a trial.
pub(crate) const LAUNCHER_MARK: &[u8] = b"HS_SEED_READ";
/// A string only an `init` that starts ready mode holds: the name of the file that asks for it.
pub(crate) const INIT_MARK: &[u8] = b"HS_READY_FILE";

const OLD_IMAGE: &str = "This guest image was built before ready mode existed, so it would start the program from the beginning in every trial and ignore `checkpoint_at = \"ready\"`. Fetch the current guest kit (get_guest_image.sh) and use the image it builds, or set `checkpoint_at = \"start\"`.";

/// The end of the program's own output as lines of text that fit what is left of the message after `used` characters, or a
/// plain sentence when it printed nothing. The last lines are the ones kept.
fn output_tail(lines: &[Vec<u8>], used: usize) -> String {
    tail_of(&decode(lines).ordered, used, " The end of its output: ")
        .unwrap_or_else(|| " The program printed nothing.".to_string())
}

/// The end of `output`, lines without their frames, after `heading`. None when nothing was printed.
pub(crate) fn tail_of(output: &[Vec<u8>], used: usize, heading: &str) -> Option<String> {
    const SEPARATOR: &str = " | ";
    let mut entries: Vec<String> = Vec::new();
    for raw in output.iter().filter(|l| !l.is_empty()) {
        let text = String::from_utf8_lossy(raw);
        if is_stack_frame(&text) {
            // A run of frames ("at pkg.Class.method(File.java:12)") is one mark: the exception's own lines are what is read.
            if entries.last().map(String::as_str) != Some(CUT_MARK) {
                entries.push(CUT_MARK.to_string());
            }
            continue;
        }
        entries.push(cut_to(&safe_chars(&text), TAIL_LINE_CHARS));
    }
    if entries.is_empty() {
        return None;
    }
    let mut room = MESSAGE_CHARS.saturating_sub(used + heading.chars().count());
    let mut kept: Vec<String> = Vec::new();
    let mut left_out = false;
    for line in entries.iter().rev().take(TAIL_LINES) {
        let sep = SEPARATOR.chars().count();
        if room <= sep {
            left_out = true;
            break;
        }
        let cost = sep + line.chars().count();
        if cost > room {
            // The newest line is shown even when only part of it fits; an older one that does not fit ends the list.
            if kept.is_empty() {
                kept.push(cut_to(line, room - sep));
                room = 0;
            }
            left_out = true;
            break;
        }
        room -= cost;
        kept.push(line.clone());
    }
    left_out |= entries.len() > kept.len();
    if kept.is_empty() {
        return Some(String::new());
    }
    kept.reverse();
    // The server keeps an error as one line, so the lines of the output are told apart by a visible mark.
    let lead = if left_out && room >= CUT_MARK.chars().count() + SEPARATOR.chars().count() {
        format!("{CUT_MARK}{SEPARATOR}")
    } else {
        String::new()
    };
    Some(format!("{heading}{lead}{}", kept.join(SEPARATOR)))
}

/// At most `max` characters of `text`; a longer text ends in the mark, which counts towards `max`.
fn cut_to(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(CUT_MARK.chars().count());
    format!("{}{CUT_MARK}", text.chars().take(keep).collect::<String>())
}

/// A line of a Java-style stack trace: `at pkg.Class.method(File.java:12)` (the name has no space in it, and the line ends in the
/// closing bracket), or `... 23 more`. A line of the program's own that merely starts with "at" or "..." is not one.
fn is_stack_frame(raw: &str) -> bool {
    let line = raw.trim();
    if let Some(rest) = line.strip_prefix("at ") {
        return match rest.split_once('(') {
            Some((name, _)) => {
                !name.is_empty() && !name.contains(char::is_whitespace) && line.ends_with(')')
            }
            None => false,
        };
    }
    line.strip_prefix("... ")
        .and_then(|r| r.strip_suffix(" more"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// What happened and what to do for a stage of the launcher's failure line before the program said `ready`. `n` is the number
/// the line carries (the program's exit status for the two stages that say it ended).
fn sentence_of(stage: &str, n: &str) -> Option<String> {
    Some(match stage {
        "ended-before-ready" => format!("The program ended (exit status {n}) before it said `ready`, so there was nothing to save. Make it keep running until it has written `ready` to /dev/hs/ready."),
        "ended-at-ready" => format!("The program ended (exit status {n}) at the moment it said `ready`, so it was not left running to be saved. Make it keep running after it writes `ready`."),
        "oom-before-ready" => "The guest ran out of memory before the program said `ready`; the program, or a process it started, was killed. Raise `memory_mib`, or make its start use less memory.".to_string(),
        "seed-before-ready" => "The program opened /dev/hs/seed before it said `ready`, and the seed does not exist until a trial starts. Open and read /dev/hs/seed only after writing `ready`.".to_string(),
        "ready-word" => "The program wrote something other than the word `ready` to /dev/hs/ready. Write exactly `ready` and a new line, once.".to_string(),
        "ready-twice" => "The program said `ready` more than once. Say it once, when it can take its work.".to_string(),
        "ready-mode" | "ready-pipes" => "The guest could not set up ready mode, and its image may be too old or damaged. Fetch the current guest kit (get_guest_image.sh).".to_string(),
        _ => return None,
    })
}

/// The error for a launcher failure line seen in the console of a prepare in ready mode, when there is one: a sentence for the
/// stages ready mode adds, the usual one for the others, and the end of the program's output in both.
pub(crate) fn launch_failure(lines: &[Vec<u8>]) -> Option<InfraError> {
    let (stage, n) = first_launch_failure(lines)?;
    let text = match sentence_of(&stage, &n) {
        Some(sentence) => sentence,
        None => format!(
            "The program could not be started in the guest (stage {stage}, error {n}). Its own output may say why."
        ),
    };
    let tail = output_tail(lines, text.chars().count());
    Some(InfraError::new(
        InfraKind::ReadyMode,
        format!("{text}{tail}"),
    ))
}

/// The error for a program that did not say `ready` before the time ran out.
pub(crate) fn not_ready_in_time(secs: u64, lines: &[Vec<u8>]) -> InfraError {
    let text = format!(
        "The program did not say `ready` within {secs} seconds from power-on, so nothing was saved. If it is only slow, raise `ready_timeout_secs` (at most 3600). Otherwise make it write `ready` to /dev/hs/ready when it can take its work."
    );
    let tail = output_tail(lines, text.chars().count());
    InfraError::new(InfraKind::ReadyMode, format!("{text}{tail}"))
}

/// The error for a program that had not said `ready` when a log of the VM was full. The VM's own log has room for a program that only
/// waits for all of `limit` seconds, going by the one machine measured (`Bounds::for_ready`), so most likely the program printed much. `lines` is `None` when
/// the console itself is the log that is full: it is then too long to read back, and its bound does not grow with `limit`.
pub(crate) fn not_ready_log_full(waited: u64, limit: u64, lines: Option<&[Vec<u8>]>) -> InfraError {
    let start = format!("The program did not say `ready` within {waited} seconds, when");
    let advice = "Make it print less, or write `ready` to /dev/hs/ready sooner";
    let Some(lines) = lines else {
        return InfraError::new(
            InfraKind::ReadyMode,
            format!("{start} the console log was full, so nothing was saved. {advice}."),
        );
    };
    let next = Bounds::next_ready_step(limit);
    let more = if next <= DHYVE_MAX_READY_TIMEOUT_SECS {
        format!(" A `ready_timeout_secs` of {next} or more (now {limit}, at most {DHYVE_MAX_READY_TIMEOUT_SECS}) also gives the log more room.")
    } else {
        String::new()
    };
    let text = format!(
        "{start} the VM's log was full, so nothing was saved. The log fills while a program waits, and faster when it prints. {advice}.{more}"
    );
    let tail = output_tail(lines, text.chars().count());
    InfraError::new(InfraKind::ReadyMode, format!("{text}{tail}"))
}

/// What a run says while it waits for the program to say `ready`, which can take minutes: that it is waiting, for what, how long it
/// has waited and how long it will.
pub(crate) fn waiting_text(elapsed_secs: u64, limit_secs: u64) -> String {
    format!("waiting for the program to say `ready`: {elapsed_secs} s so far, up to {limit_secs} s")
}

/// What an image that can run ready mode holds.
const READY_MARKS: [&[u8]; 2] = [LAUNCHER_MARK, INIT_MARK];

fn holds_all(bytes: &[u8], marks: &[&[u8]]) -> bool {
    let holds = |mark: &&[u8]| bytes.windows(mark.len()).any(|w| w == *mark);
    marks.iter().all(holds)
}

/// Refuses, before any VM starts, a guest image that was built before ready mode: it would ignore the mode and start the
/// program from the beginning in each trial.
pub(crate) fn check_image(base: &Path) -> Result<(), InfraError> {
    match image_has(base, &READY_MARKS)? {
        true => Ok(()),
        false => Err(InfraError::new(InfraKind::ReadyMode, OLD_IMAGE)),
    }
}

/// Whether the guest image at `base` holds each of `marks`. The images are plain archives, so the launcher's and `init`'s own text
/// is in the file and is what is looked for, not a guess from the file's name or size.
pub(crate) fn image_has(base: &Path, marks: &[&[u8]]) -> Result<bool, InfraError> {
    let file = open_regular(base).map_err(|e| InfraError::io("read the guest image", &e))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| InfraError::io("read the guest image", &e))?;
    Ok(bytes.len() as u64 <= MAX_IMAGE_BYTES && holds_all(&bytes, marks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_ready_marks(bytes: &[u8]) -> bool {
        holds_all(bytes, &READY_MARKS)
    }

    fn lines(items: &[&str]) -> Vec<Vec<u8>> {
        items.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    #[test]
    fn every_stage_ready_mode_adds_says_what_happened_and_what_to_do() {
        for (stage, n, must) in [
            ("ended-before-ready", "3", "exit status 3"),
            ("ended-at-ready", "0", "exit status 0"),
            ("oom-before-ready", "0", "memory_mib"),
            ("seed-before-ready", "0", "only after writing `ready`"),
            ("ready-word", "22", "exactly `ready`"),
            ("ready-twice", "0", "once"),
            ("ready-mode", "22", "guest kit"),
            ("ready-pipes", "2", "guest kit"),
        ] {
            let line = format!("HS_LAUNCH_FAIL {stage} {n}");
            let e = launch_failure(&lines(&[&line])).unwrap();
            assert_eq!(e.kind, InfraKind::ReadyMode, "{stage}");
            let text = e.to_string();
            assert!(text.contains(must), "{stage}: {text}");
            assert!(!text.contains("stage "), "{stage}: {text}");
        }
    }

    #[test]
    fn another_stage_keeps_its_name_and_number_and_gets_the_programs_output_too() {
        let e = launch_failure(&lines(&["O starting", "HS_LAUNCH_FAIL sched 1"])).unwrap();
        let text = e.to_string();
        assert!(text.contains("stage sched, error 1"), "{text}");
        assert!(text.contains("starting"), "{text}");
    }

    #[test]
    fn no_failure_line_is_no_error_and_a_framed_line_is_not_a_failure_line() {
        assert!(launch_failure(&lines(&["HS_READY", "O HS_LAUNCH_FAIL ready-twice 0"])).is_none());
        assert!(launch_failure(&lines(&["HS_LAUNCH_FAIL ready-twice"])).is_none());
    }

    #[test]
    fn the_end_of_the_programs_output_is_shown_and_only_the_end() {
        let mut all: Vec<String> = (1..=20).map(|i| format!("O line {i}")).collect();
        all.push("HS_LAUNCH_FAIL ended-before-ready 1".to_string());
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let text = launch_failure(&lines(&refs)).unwrap().to_string();
        assert!(
            text.contains("line 20") && text.contains("line 13"),
            "{text}"
        );
        assert!(
            !text.contains("line 12\n") && !text.ends_with("line 12"),
            "{text}"
        );
        assert_eq!(text.matches("line ").count(), TAIL_LINES, "{text}");
        assert_eq!(text.matches(" | ").count(), TAIL_LINES, "{text}"); // the first is the mark for the lines left out
        assert!(!text.contains('\n'), "{text}");
    }

    #[test]
    fn a_java_stack_trace_keeps_its_message_and_marks_every_cut() {
        let mut all: Vec<String> = vec![
            "O starting the price service".to_string(),
            "E Exception in thread \"main\" java.lang.IllegalStateException: the price list is damaged".to_string(),
        ];
        all.extend(
            (1..=16).map(|i| format!("E \tat com.example.prices.Loader.step{i}(Loader.java:{i})")),
        );
        all.push("E Caused by: java.io.IOException: unexpected end of file".to_string());
        all.push("E \t... 3 more".to_string());
        all.push("HS_LAUNCH_FAIL ended-before-ready 1".to_string());
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let text = launch_failure(&lines(&refs)).unwrap().to_string();
        assert!(text.contains("the price list is damaged"), "{text}");
        assert!(
            text.contains("Caused by: java.io.IOException: unexpected end of file"),
            "{text}"
        );
        assert!(text.contains(" | … | "), "{text}");
        assert!(!text.contains("step7"), "{text}");
        assert!(
            text.chars().count() <= MESSAGE_CHARS,
            "{}",
            text.chars().count()
        );
    }

    #[test]
    fn lines_that_only_look_like_frames_are_kept_and_real_frames_fold() {
        for real in [
            "at startup cannot bind (port 80 is in use)",
            "at least one shard is missing (shard 3)",
            "... 4 checks failed, no more",
        ] {
            let text = launch_failure(&lines(&[
                &format!("E {real}"),
                "HS_LAUNCH_FAIL ended-before-ready 1",
            ]))
            .unwrap()
            .to_string();
            assert!(text.contains(real), "{real}: {text}");
        }
        for frame in [
            "\tat java.base/java.net.Socket.bind(Socket.java:1)",
            "\tat com.example.Main.lambda$run$0(Main.java:3)",
            "\tat com.example.Main.<init>(Main.java:9)",
            "\tat java.base/java.io.FileInputStream.open0(Native Method)",
            "\tat com.example.Gen.call(Unknown Source)",
            "\t... 23 more",
        ] {
            let text = launch_failure(&lines(&[
                &format!("E {frame}"),
                "HS_LAUNCH_FAIL ended-before-ready 1",
            ]))
            .unwrap()
            .to_string();
            assert!(
                text.ends_with("output:  … ") || text.ends_with(" … ") || text.ends_with('…'),
                "{frame}: {text}"
            );
            assert!(
                !text.contains("Socket.java") && !text.contains("more"),
                "{frame}: {text}"
            );
        }
    }

    #[test]
    fn a_long_line_is_cut_at_a_mark_and_never_without_one() {
        let long = format!("E {}END", "w".repeat(600));
        let text = launch_failure(&lines(&[&long, "HS_LAUNCH_FAIL ended-before-ready 1"]))
            .unwrap()
            .to_string();
        assert!(text.ends_with('…'), "{text}");
        assert!(
            text.contains(&"w".repeat(100)),
            "a line is allowed far more than 80 characters: {text}"
        );
        assert!(text.chars().count() <= MESSAGE_CHARS);
        let fits = launch_failure(&lines(&[
            "E short message",
            "HS_LAUNCH_FAIL ended-before-ready 1",
        ]))
        .unwrap()
        .to_string();
        assert!(!fits.contains('…'), "{fits}");
    }

    #[test]
    fn no_message_is_longer_than_an_error_text_may_be_kept_whole() {
        let long = "x".repeat(400);
        let mut all: Vec<String> = (0..20).map(|_| format!("O {long}")).collect();
        all.push("HS_LAUNCH_FAIL ended-before-ready 255".to_string());
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let a = launch_failure(&lines(&refs)).unwrap().to_string();
        let b = not_ready_in_time(3600, &lines(&refs[..20])).to_string();
        for text in [a, b] {
            assert!(
                text.chars().count() <= MESSAGE_CHARS,
                "{}",
                text.chars().count()
            );
            assert!(
                text.contains("xxxx"),
                "some of the output is still shown: {text}"
            );
        }
    }

    #[test]
    fn a_program_that_printed_nothing_is_told_so() {
        let text = launch_failure(&lines(&["HS_LAUNCH_FAIL ended-before-ready 1"]))
            .unwrap()
            .to_string();
        assert!(text.ends_with("The program printed nothing."), "{text}");
    }

    #[test]
    fn what_the_program_printed_is_made_safe_to_show() {
        let text = launch_failure(&lines(&[
            "E bad \\x1b[31mred",
            "HS_LAUNCH_FAIL ended-before-ready 1",
        ]))
        .unwrap()
        .to_string();
        assert!(!text.contains('\u{1b}'), "{text}");
    }

    #[test]
    fn a_program_that_never_says_ready_gets_an_error_that_names_the_key() {
        let text = not_ready_in_time(900, &lines(&["O listening on 8080"])).to_string();
        assert!(text.contains("900 seconds") && text.contains("`ready_timeout_secs`"));
        assert!(text.contains("3600") && text.contains("/dev/hs/ready"));
        assert!(text.contains("listening on 8080"), "{text}");
    }

    #[test]
    fn a_full_log_names_a_time_that_gives_more_room_only_when_there_is_one() {
        let text = |limit| not_ready_log_full(80, limit, Some(&[])).to_string();
        assert!(text(100).contains("`ready_timeout_secs` of 151 or more (now 100"));
        assert!(text(900).contains("`ready_timeout_secs` of 901 or more (now 900"));
        for limit in [3451, 3600] {
            assert!(!text(limit).contains("more room"), "{}", text(limit));
            assert!(text(limit).contains("print less"));
        }
    }

    #[test]
    fn the_wait_says_what_it_waits_for_and_for_how_long() {
        assert_eq!(
            waiting_text(35, 900),
            "waiting for the program to say `ready`: 35 s so far, up to 900 s"
        );
    }

    /// The marks are text the guest's own sources hold, so a guest image that has ready mode has them and an older one does not.
    #[test]
    fn the_marks_are_in_the_guests_sources_that_have_ready_mode() {
        let guest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guest/dhyve");
        let read = |file: &str| std::fs::read_to_string(guest.join(file)).unwrap();
        let mark = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
        assert!(read("src/hs_launch.c").contains(&mark(LAUNCHER_MARK)));
        assert!(read("init/init.sh").contains(&mark(INIT_MARK)));
    }

    #[test]
    fn an_image_is_ready_capable_only_when_it_holds_both_marks() {
        let both = [b"xx".as_slice(), LAUNCHER_MARK, b"yy", INIT_MARK].concat();
        assert!(has_ready_marks(&both));
        assert!(!has_ready_marks(
            &[b"xx".as_slice(), LAUNCHER_MARK].concat()
        ));
        assert!(!has_ready_marks(&[b"xx".as_slice(), INIT_MARK].concat()));
        assert!(!has_ready_marks(b"an image from before ready mode"));
    }

    #[test]
    fn an_older_image_is_refused_with_what_to_do_and_a_current_one_is_not() {
        let dir = std::env::temp_dir().join(format!("hs-ready-image-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.cpio");
        std::fs::write(&old, b"busybox and an older launcher").unwrap();
        let err = check_image(&old).unwrap_err();
        assert_eq!(err.kind, InfraKind::ReadyMode);
        assert!(err.to_string().contains("get_guest_image.sh"), "{err}");
        assert!(
            err.to_string().contains("checkpoint_at = \"start\""),
            "{err}"
        );
        let new = dir.join("new.cpio");
        std::fs::write(&new, [LAUNCHER_MARK, b"\0", INIT_MARK].concat()).unwrap();
        assert!(check_image(&new).is_ok());
        assert_eq!(
            check_image(&dir.join("missing")).unwrap_err().kind,
            InfraKind::FileOperation
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
