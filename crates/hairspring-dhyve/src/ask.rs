//! One command, or one file read out, in a copy of a trial's machine at a point (experimental). The point is reached and checked as
//! for a branch (see `branch`), and one more machine is started from its save, with the request beside its other inputs. That
//! machine ends after the answer. It is not judged and not counted.
use crate::branch::{NoPoint, Reached, RunFiles};
use crate::error::{InfraError, InfraKind};
use crate::frames::{self, frame_of};
use crate::fwcfg::Inputs;
use crate::ready_errors::{holds, image_holds};
use crate::session::{Ended, Session};
use crate::user_judge::safe_chars;
use hairspring_engine::ask::{Answer, AnswerLine, Ask, End, What};
use std::path::Path;
use std::sync::Arc;

const DONE: &[u8] = b"HS_ASK_END ";
const NOT_DONE: &[u8] = b"HS_ASK_FAIL ";
const FILE_LINE: &[u8] = b"F ";
const OLD_IMAGE: &str = "this guest image's launcher cannot run a command at a chosen moment. Build an image with this version's `guest/dhyve/build_image.sh --branch-points`, use that one, and run the trial again with it";
const NO_ANSWER: &str =
    "the machine ended, or its time, its branch limit or the room for its logs ran out, before there was a whole answer";
const NOT_TAKEN: &str = "the program's launcher did not say that it saw the request";

/// Refuses, before any VM starts, a guest image whose launcher does not know what a command is.
pub(crate) fn check_image(base: &Path) -> Result<(), InfraError> {
    if image_holds(base, |bytes| holds(bytes, DONE))? {
        return Ok(());
    }
    Err(InfraError::new(InfraKind::Settings, OLD_IMAGE))
}

/// Starts one machine from the point, with the seed of the trial, and reads its answer.
pub(crate) fn answer(reached: &Reached, inputs: Inputs, ask: &Ask) -> Result<Answer, NoPoint> {
    let field = ask.field().map_err(NoPoint::Because)?;
    let session = Session {
        ask: Some(Arc::from(field)),
        ..reached.session.with_keep_all()
    };
    let seed = reached.receipt.steps.last().map_or(0, |s| s.seed);
    let inputs = inputs.with_seed(seed).with_look(reached.next_look());
    let _files = RunFiles::before(&session, &reached.base, reached.first_run)?;
    let trial = session.restore_at(&reached.base, reached.first_run, 0, inputs, reached.limit)?;
    // It ends by itself and with a status too, so this is said first.
    if let Some(e) = &trial.wrong_stop {
        return Err(e.clone().into());
    }
    if trial.new_seeds != [seed.to_string()] {
        return Err(NoPoint::Because(NOT_TAKEN.into()));
    }
    // Of a machine that was stopped from outside, or a console that was cut, it is not known what else would have come. The VM
    // program ends every guest that ends itself with an exit status, so one without a status was ended by a signal.
    let whole = matches!(trial.ended, Ended::Exited(Some(_)));
    let serial = trial.serial.as_ref().filter(|s| whole && !s.truncated);
    let lines = serial.map_or(&[][..], |s| &s.lines);
    read(lines, ask).map_err(NoPoint::Because)
}

/// The answer among the lines of the console. The program and the command run as root and could write to the console themselves, so
/// this is what the guest said, and nothing more is claimed for it.
fn read(lines: &[Vec<u8>], ask: &Ask) -> Result<Answer, String> {
    let is_end = |l: &&Vec<u8>| l.starts_with(DONE) || l.starts_with(NOT_DONE);
    let mut ends = lines.iter().filter(is_end);
    let end = match (ends.next(), ends.next()) {
        (Some(end), None) => {
            parse_end(end).ok_or("the guest's last line about it is not in the known form")?
        }
        (None, _) => return Err(NO_ANSWER.into()),
        _ => return Err("the guest said more than once how it ended".into()),
    };
    let mut answer = Answer {
        end,
        lines: Vec::new(),
        file: Vec::new(),
    };
    let End::Done { bytes, .. } = answer.end else {
        return Ok(answer);
    };
    if bytes > ask.limit {
        return Err("the guest said that there is more than the limit".into());
    }
    match ask.what {
        What::Run(_) => {
            answer.lines = output(lines);
            let shown: usize = answer.lines.iter().map(|l| l.text.len()).sum();
            if shown > bytes as usize {
                return Err("the guest sent more output than it said".into());
            }
        }
        What::Copy(_) => {
            for line in lines.iter().filter_map(|l| l.strip_prefix(FILE_LINE)) {
                let part = base64(line).ok_or("a part of the file did not arrive whole")?;
                answer.file.extend(part);
            }
            if answer.file.len() != bytes as usize {
                return Err(format!(
                    "{} bytes of the file arrived, and the guest said it has {bytes}",
                    answer.file.len()
                ));
            }
        }
    }
    Ok(answer)
}

fn parse_end(line: &[u8]) -> Option<End> {
    let text = std::str::from_utf8(line).ok()?;
    let words: Vec<&str> = text.split(' ').skip(1).collect();
    let number = |w: &str| w.parse::<u32>().ok();
    let yes = |w: &str| match w {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    match (line.starts_with(DONE), words.as_slice()) {
        (true, [code, signal, bytes, cut, late]) => Some(End::Done {
            code: code.parse().ok()?,
            signal: signal.parse().ok()?,
            bytes: number(bytes)?,
            cut: yes(cut)?,
            late: yes(late)?,
        }),
        (false, [step, errno]) => Some(End::NotDone {
            step: safe_chars(step),
            errno: number(errno)?,
        }),
        _ => None,
    }
}

/// The lines the command wrote, of both streams in the order they came, long ones joined from their parts.
fn output(lines: &[Vec<u8>]) -> Vec<AnswerLine> {
    let mut out = Vec::new();
    let mut open: [Option<Vec<u8>>; 2] = [None, None];
    for line in lines {
        let Some((stream, continues, text)) = frame_of(line, *b"AB") else {
            continue;
        };
        let stderr = stream == b'B';
        let mut whole = open[usize::from(stderr)].take().unwrap_or_default();
        whole.extend(frames::unescape(text).0);
        if continues {
            open[usize::from(stderr)] = Some(whole);
        } else {
            out.push(AnswerLine {
                stderr,
                text: whole,
            });
        }
    }
    for (i, rest) in open.into_iter().enumerate() {
        out.extend(rest.map(|text| AnswerLine {
            stderr: i == 1,
            text,
        }));
    }
    out
}

fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let digits = match text {
        [.., b'=', b'='] => &text[..text.len() - 2],
        [.., b'='] => &text[..text.len() - 1],
        _ => text,
    };
    let mut out = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    for group in digits.chunks(4) {
        let mut v = 0u32;
        for b in group {
            v = v << 6 | u32::from(digit(*b)?);
        }
        let bytes = (v << (6 * (4 - group.len()))).to_be_bytes();
        out.extend_from_slice(&bytes[1..group.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[&str]) -> Vec<Vec<u8>> {
        items.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    fn ask(what: What, limit: u32) -> Ask {
        Ask {
            what,
            time_ms: 1,
            limit,
        }
    }

    fn run(items: &[&str]) -> Result<Answer, String> {
        read(&lines(items), &ask(What::Run(vec!["a".into()]), 100))
    }

    fn copy(items: &[&str]) -> Result<Answer, String> {
        read(&lines(items), &ask(What::Copy("/a".into()), 100))
    }

    #[test]
    fn the_output_of_the_command_is_told_from_the_programs() {
        let got = run(&[
            "O the program's",
            "A+ one ",
            "B to\\x1b stderr",
            "A line",
            "E the program's",
            "HS_ASK_END 3 0 40 1 0",
        ])
        .unwrap();
        let line = |stderr, text: &[u8]| AnswerLine {
            stderr,
            text: text.to_vec(),
        };
        assert_eq!(
            got.lines,
            [line(true, b"to\x1b stderr"), line(false, b"one line")]
        );
        assert_eq!(
            got.end,
            End::Done {
                code: 3,
                signal: 0,
                bytes: 40,
                cut: true,
                late: false
            }
        );
        assert!(got.file.is_empty());
    }

    #[test]
    fn a_command_that_was_not_started_says_why() {
        let end = run(&["HS_ASK_FAIL exec 2"]).unwrap().end;
        let (step, errno) = ("exec".to_string(), 2);
        assert_eq!(end, End::NotDone { step, errno });
    }

    #[test]
    fn an_answer_that_cannot_be_right_is_an_error() {
        for (items, part) in [
            (&["A text"][..], "before there was a whole answer"),
            (
                &["HS_ASK_END 0 0 1 0 0", "HS_ASK_FAIL exec 2"],
                "more than once",
            ),
            (&["HS_ASK_END 0 0 101 0 0"], "more than the limit"),
            (&["A text", "HS_ASK_END 0 0 3 0 0"], "than it said"),
            (&["HS_ASK_END 0 0 1 0"], "known form"),
            (&["HS_ASK_END 0 0 1 0 2"], "known form"),
            (&["HS_ASK_END 256 0 1 0 0"], "known form"),
            (&["HS_ASK_END 0 0 -1 0 0"], "known form"),
            (&["HS_ASK_FAIL exec"], "known form"),
        ] {
            let why = run(items).unwrap_err();
            assert!(why.contains(part), "{items:?}: {why}");
        }
    }

    #[test]
    fn a_file_comes_whole_or_not_at_all() {
        let got = copy(&["O F x", "F AP/+", "F Zg==", "HS_ASK_END 0 0 4 0 0"]).unwrap();
        assert_eq!(got.file, b"\x00\xff\xfef");
        assert_eq!(copy(&["HS_ASK_END 0 0 0 0 0"]).unwrap().file, b"");
        for bad in ["F Zg=", "F Zg", "F Z===", "F Z*==", "F ====", "F Zg==Zg=="] {
            let why = copy(&[bad, "HS_ASK_END 0 0 1 0 0"]).unwrap_err();
            assert!(why.contains("arrive"), "{bad}: {why}");
        }
        assert!(copy(&["F Zg==", "HS_ASK_END 0 0 2 0 0"])
            .unwrap_err()
            .contains("1 bytes of the file arrived"));
        let end = copy(&["F Zg==", "HS_ASK_FAIL size 27"]).unwrap();
        assert!(end.file.is_empty(), "a part of a file is not given");
    }
}
