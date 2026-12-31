//! The frames a user program's output travels in. The guest's launcher reads the program's standard output and standard
//! error through pipes and writes each line to the serial console as a frame:
//!
//! ```text
//! O <text>    a whole line of standard output          E <text>    a whole line of standard error
//! O+ <text>   the first or middle part of a long line  E+ <text>   the same, for standard error
//! ```
//!
//! A line longer than a frame is sent as `O+`/`E+` frames and a last `O`/`E` one, which the reader joins. In `<text>` a
//! backslash is `\\`, every other byte that is not printable ASCII (a tab excepted) is `\xNN`, and the underscore of a
//! `HS_READY` is `\x5f`, so that program output can never end the VM or pass for one of the launcher's own lines. A line
//! with no frame mark is the launcher's or the guest's own. This module only reads frames; it decides nothing.

const STDOUT: u8 = b'O';
const STDERR: u8 = b'E';
const CONTINUES: u8 = b'+';
const SEPARATOR: u8 = b' ';

/// What a log's frames held.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decoded {
    pub stdout: Vec<Vec<u8>>,
    pub stderr: Vec<Vec<u8>>,
    /// Every line of both, in the order the frames were written.
    pub ordered: Vec<Vec<u8>>,
    /// Frames whose text was not valid, and lines that began but never ended.
    pub malformed: u32,
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `text` with its escapes undone, and whether every escape was valid. A bad one is kept as it was written.
pub fn unescape(text: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(text.len());
    let mut valid = true;
    let mut at = 0;
    while at < text.len() {
        if text[at] != b'\\' {
            out.push(text[at]);
            at += 1;
            continue;
        }
        match (text.get(at + 1), text.get(at + 2), text.get(at + 3)) {
            (Some(b'\\'), _, _) => {
                out.push(b'\\');
                at += 2;
            }
            (Some(b'x'), Some(&h), Some(&l)) if hex(h).is_some() && hex(l).is_some() => {
                out.push(hex(h).unwrap_or(0) << 4 | hex(l).unwrap_or(0));
                at += 4;
            }
            _ => {
                valid = false;
                out.push(b'\\');
                at += 1;
            }
        }
    }
    (out, valid)
}

/// A frame of one of `streams`: which one, whether the line continues, and the text after the mark.
pub(crate) fn frame_of(line: &[u8], streams: [u8; 2]) -> Option<(u8, bool, &[u8])> {
    let stream = *line.first().filter(|b| streams.contains(b))?;
    let (continues, rest) = match line.get(1) {
        Some(&CONTINUES) => (true, &line[2..]),
        _ => (false, &line[1..]),
    };
    match rest.split_first() {
        None => Some((stream, continues, &[])),
        Some((&SEPARATOR, text)) => Some((stream, continues, text)),
        Some(_) => None,
    }
}

/// Whether `line` is a frame of the program's output (and so not one of the launcher's or the guest's own lines).
pub fn is_frame(line: &[u8]) -> bool {
    frame_of(line, [STDOUT, STDERR]).is_some()
}

#[derive(Default)]
struct Stream {
    pending: Option<Vec<u8>>,
}

/// Reads the frames among `lines`. Lines that are not frames are left out.
pub fn decode(lines: &[Vec<u8>]) -> Decoded {
    let mut out = Decoded::default();
    let (mut o, mut e) = (Stream::default(), Stream::default());
    for line in lines {
        let Some((stream, continues, text)) = frame_of(line, [STDOUT, STDERR]) else {
            continue;
        };
        let state = if stream == STDOUT { &mut o } else { &mut e };
        let (bytes, valid) = unescape(text);
        out.malformed += u32::from(!valid);
        let mut whole = state.pending.take().unwrap_or_default();
        whole.extend_from_slice(&bytes);
        if continues {
            state.pending = Some(whole);
            continue;
        }
        out.ordered.push(whole.clone());
        if stream == STDOUT {
            out.stdout.push(whole);
        } else {
            out.stderr.push(whole);
        }
    }
    for (state, is_stdout) in [(o, true), (e, false)] {
        if let Some(whole) = state.pending {
            out.malformed += 1;
            out.ordered.push(whole.clone());
            if is_stdout {
                out.stdout.push(whole);
            } else {
                out.stderr.push(whole);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[&str]) -> Vec<Vec<u8>> {
        items.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    #[test]
    fn whole_lines_are_split_by_stream_and_kept_in_order() {
        let d = decode(&lines(&["O one", "E two", "O three", "boot noise"]));
        assert_eq!(d.stdout, lines(&["one", "three"]));
        assert_eq!(d.stderr, lines(&["two"]));
        assert_eq!(d.ordered, lines(&["one", "two", "three"]));
        assert_eq!(d.malformed, 0);
    }

    #[test]
    fn a_line_with_no_text_is_an_empty_line_with_or_without_the_space() {
        let d = decode(&lines(&["O ", "O", "E "]));
        assert_eq!(d.stdout, lines(&["", ""]));
        assert_eq!(d.stderr, lines(&[""]));
    }

    #[test]
    fn continued_frames_are_joined_and_streams_do_not_mix() {
        let d = decode(&lines(&[
            "O+ aaa", "E whole", "O+ bbb", "O ccc", "E+ x", "E y",
        ]));
        assert_eq!(d.stdout, lines(&["aaabbbccc"]));
        assert_eq!(d.stderr, lines(&["whole", "xy"]));
    }

    #[test]
    fn a_line_that_never_ends_is_kept_and_counted_as_malformed() {
        let d = decode(&lines(&["O+ half"]));
        assert_eq!(d.stdout, lines(&["half"]));
        assert_eq!(d.malformed, 1);
    }

    #[test]
    fn escapes_are_undone() {
        let d = decode(&lines(&[r"O a\\b\x1b[0m\xff\x5f"]));
        assert_eq!(d.stdout, vec![b"a\\b\x1b[0m\xff_".to_vec()]);
        assert_eq!(unescape(br"\x5F\x5f").0, b"__");
    }

    #[test]
    fn a_bad_escape_is_kept_as_written_and_counted() {
        for bad in [r"O a\qb", r"O a\x1", r"O a\xzz", r"O trailing\"] {
            let d = decode(&lines(&[bad]));
            assert_eq!(d.malformed, 1, "{bad}");
            assert_eq!(d.stdout.len(), 1, "{bad}");
        }
        assert_eq!(unescape(br"a\qb").0, b"a\\qb");
    }

    #[test]
    fn a_line_that_only_starts_like_a_frame_is_not_one() {
        for not in [
            "Ox",
            "Ex",
            "O+x",
            "Output",
            "Error: boom",
            "HS_EXIT 0 0",
            "o x",
            "",
        ] {
            assert_eq!(decode(&lines(&[not])), Decoded::default(), "{not}");
        }
    }

    #[test]
    fn a_program_cannot_forge_a_launcher_line() {
        let d = decode(&lines(&[
            "O HS_EXIT 0 0",
            "O HS_CUT",
            "E HS_LAUNCH_FAIL exec 2",
        ]));
        assert_eq!(d.stdout, lines(&["HS_EXIT 0 0", "HS_CUT"]));
        assert_eq!(d.stderr, lines(&["HS_LAUNCH_FAIL exec 2"]));
    }

    #[test]
    fn a_4096_byte_event_line_survives_being_split_into_frames() {
        let event = format!("HAIRSPRING_EVENT {}", "e".repeat(4096 - 17));
        assert_eq!(event.len(), 4096);
        let framed: Vec<Vec<u8>> = event
            .as_bytes()
            .chunks(2000)
            .enumerate()
            .map(|(i, part)| {
                let last = (i + 1) * 2000 >= event.len();
                let mark = if last { "E " } else { "E+ " };
                [mark.as_bytes(), part].concat()
            })
            .collect();
        assert_eq!(framed.len(), 3);
        let d = decode(&framed);
        assert_eq!(d.stderr, vec![event.into_bytes()]);
    }
}
