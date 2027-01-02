//! One command, or one file read out, in a copy of a trial's machine at a point (experimental). The point is reached and checked as
//! for a branch (see `branch`), and one more machine is started from its save, with the request beside its other inputs. That
//! machine ends after the answer. It is not judged and not counted.
use crate::branch::{NoPoint, Reached, RunFiles};
use crate::compose_log::frame_among;
use crate::error::{InfraError, InfraKind};
use crate::frames::{self, frame_of};
use crate::ready_errors::image_has;
use crate::session::{so_far, Ended, Session};
use crate::user_judge::safe_chars;
use hairspring_engine::ask::{Answer, AnswerLine, Ask, End, What};
use hairspring_engine::config::TargetKind;
use std::sync::Arc;
use std::time::Duration;

const DONE: &[u8] = b"HS_ASK_END ";
const NOT_DONE: &[u8] = b"HS_ASK_FAIL ";
const FILE_LINE: &[u8] = b"F ";
/// The supervisor of several services says it, with their number, before it answers. The launcher in the same image does not.
const SEVERAL: &[u8] = b"HS_ASK_OF ";
const OLD_IMAGE: &str = "this guest image's launcher cannot run a command at a chosen moment. Build an image with this version's `guest/dhyve/build_image.sh --branch-points`, use that one, and run the trial again with it";
const OLD_COMPOSE_IMAGE: &str = "this guest image's supervisor of services cannot run a command at a chosen moment. Build an image with this version's `guest/dhyve/build_image.sh --branch-points --compose MODULES`, use that one, and run the trial again with it";
const OTHER_SERVICES: &str = "the guest does not have the services of the target";
const NO_ANSWER: &str =
    "the machine ended, or its time, its branch limit or the room for its logs ran out, before there was a whole answer";
const NOT_TAKEN: &str = "the program's launcher did not say that it saw the request";

/// How long the one machine of a command may take, whatever a trial of its target may.
const LONGEST: Duration = Duration::from_secs(100);

/// Refuses, before any VM starts, a guest image whose launcher does not know what a command is. That no image is set for Compose
/// projects is said when the target is set up.
pub(crate) fn check_image(session: &Session, kind: &TargetKind) -> Result<(), InfraError> {
    let host = &session.host;
    let (base, mark, old) = match kind {
        TargetKind::Compose { .. } => match &host.compose_initrd {
            Some(base) => (base, SEVERAL, OLD_COMPOSE_IMAGE),
            None => return Ok(()),
        },
        _ => (&host.initrd, DONE, OLD_IMAGE),
    };
    match image_has(base, &[DONE, mark])? {
        true => Ok(()),
        false => Err(InfraError::new(InfraKind::Settings, old)),
    }
}

/// The service a request is for, among those of a target that has several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    number: usize,
    services: usize,
}

/// Where `ask` is to be done in the machine of `session`, or why the request does not fit it.
pub(crate) fn place(session: &Session, ask: &Ask) -> Result<Option<Place>, String> {
    let names = session.project.as_ref().map_or(&[][..], |p| &p.names);
    let services = names.len();
    Ok(ask.place(names)?.map(|number| Place { number, services }))
}

/// `session` for the machine that does what `field` says.
fn session_for(session: &Session, field: String) -> Session {
    Session {
        ask: Some(Arc::from(field)),
        ..session
            .with_keep_all()
            .with_trial_cap(session.timings.trial_cap.min(LONGEST))
    }
}

/// Starts one machine from the point, with the seed of the trial, and reads its answer. `say` is told what is being done and how
/// long it has taken; its `false` ends the machine.
pub(crate) fn answer(
    reached: &Reached,
    ask: &Ask,
    say: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, NoPoint> {
    const DOING: &str = "running the command from the point";
    let place = place(&reached.session, ask).map_err(NoPoint::Because)?;
    let field = ask
        .field(place.map(|p| p.number))
        .map_err(NoPoint::Because)?;
    let session = session_for(&reached.session, field);
    let seed = reached.receipt.steps.last().map_or(0, |s| s.seed);
    let inputs = session.inputs_of(seed)?.with_look(reached.next_look());
    let _files = RunFiles::before(&session, &reached.base, reached.first_run)?;
    if !say(DOING) {
        return Err(NoPoint::Cancelled);
    }
    let mut is_wanted = true;
    let trial = session.heard(
        &mut |t| {
            is_wanted = say(&format!("{DOING}{}", so_far(t)));
            is_wanted
        },
        || session.restore_at(&reached.base, reached.first_run, 0, inputs, reached.limit),
    );
    if !is_wanted {
        return Err(NoPoint::Cancelled);
    }
    let trial = trial?;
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
    read(lines, ask, place).map_err(NoPoint::Because)
}

/// The answer among the lines of the console. The program and the command run as root and could write to the console themselves, so
/// this is what the guest said, and nothing more is claimed for it.
fn read(lines: &[Vec<u8>], ask: &Ask, place: Option<Place>) -> Result<Answer, String> {
    let is_end = |l: &&Vec<u8>| l.starts_with(DONE) || l.starts_with(NOT_DONE);
    let mut ends = lines.iter().filter(is_end);
    let end = match (ends.next(), ends.next()) {
        (Some(end), None) => {
            parse_end(end).ok_or("the guest's last line about it is not in the known form")?
        }
        (None, _) => return Err(NO_ANSWER.into()),
        _ => return Err("the guest said more than once how it ended".into()),
    };
    if let Some(place) = place {
        let wanted = [SEVERAL, place.services.to_string().as_bytes()].concat();
        let mut said = lines.iter().filter(|l| l.starts_with(SEVERAL));
        if (said.next(), said.next()) != (Some(&wanted), None) {
            return Err(OTHER_SERVICES.into());
        }
    }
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
            answer.lines = output(lines, place);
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

/// A frame of the command's: which stream, whether the line goes on in the next one, and the text. In a machine with several services it
/// has the number of the service too.
fn frame(line: &[u8], place: Option<Place>) -> Option<(u8, bool, &[u8])> {
    let Some(place) = place else {
        return frame_of(line, *b"AB");
    };
    let (stream, number, continues, text) = frame_among(line, b"AB", place.services)?;
    (number == place.number).then_some((stream, continues, text))
}

/// The lines the command wrote, of both streams in the order they came, long ones joined from their parts.
fn output(lines: &[Vec<u8>], place: Option<Place>) -> Vec<AnswerLine> {
    let mut out = Vec::new();
    let mut open: [Option<Vec<u8>>; 2] = [None, None];
    for line in lines {
        let Some((stream, continues, text)) = frame(line, place) else {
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

    #[test]
    fn a_command_has_100_seconds_also_where_a_trial_may_take_longer_and_never_more_than_a_trial() {
        let path = || std::path::PathBuf::from("/x");
        let host = crate::host::HostConfig::new(path(), path(), path(), path(), path(), path());
        let bounds = crate::logs::Bounds::interim();
        let session = Session::new(host, crate::host::Timings::standard(), bounds);
        for (trial, given) in [(600, 100), (100, 100), (30, 30)] {
            let of_target = session.with_trial_cap(Duration::from_secs(trial));
            let own = session_for(&of_target, "x".to_string());
            assert_eq!(own.timings.trial_cap, Duration::from_secs(given));
            assert_eq!(own.trial_bounds(), bounds);
        }
    }

    fn lines(items: &[&str]) -> Vec<Vec<u8>> {
        items.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    fn ask(what: What, limit: u32) -> Ask {
        Ask {
            what,
            service: None,
            time_ms: 1,
            limit,
        }
    }

    fn run(items: &[&str]) -> Result<Answer, String> {
        read(&lines(items), &ask(What::Run(vec!["a".into()]), 100), None)
    }

    fn copy(items: &[&str]) -> Result<Answer, String> {
        read(&lines(items), &ask(What::Copy("/a".into()), 100), None)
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
    fn in_a_project_only_the_lines_of_the_named_service_are_the_answer() {
        let place = Some(Place {
            number: 1,
            services: 12,
        });
        let run = |items: &[&str]| {
            let ask = ask(What::Run(vec!["a".into()]), 100);
            read(&lines(items), &ask, place)
        };
        let end = "HS_ASK_END 0 0 20 0 0";
        let said = [
            "HS_ASK_OF 12",
            "O1 the service's",
            "A1+ one ",
            "B1 careful",
            "A11 of another",
            "A no number",
            "A1 line",
            end,
        ];
        let got = run(&said).unwrap();
        let texts: Vec<_> = got.lines.iter().map(|l| (l.stderr, &l.text[..])).collect();
        assert_eq!(texts, [(true, &b"careful"[..]), (false, b"one line")]);
        for wrong in [
            &[end][..],
            &["HS_ASK_OF 1", end],
            &["HS_ASK_OF 12", "HS_ASK_OF 12", end],
        ] {
            assert_eq!(run(wrong).unwrap_err(), OTHER_SERVICES);
        }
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
