//! The kept output of one trial, as lines that can be compared with those of other trials.
use hairspring_engine::output_record::{Gap, OutputRecord, Stream};
use hairspring_engine::triage::Place;
use std::borrow::Cow;

/// Whether output was lost that nobody can name: the lost part may have held any line. A cut in the middle of a long stream is
/// not that; it is counted, and the rest is used.
pub(super) fn may_have_held_any_line(record: &OutputRecord) -> bool {
    record.gap == Some(Gap::StreamMissing) || record.streams.iter().any(Stream::lost_output)
}

/// Every line.
pub(super) fn lines(record: &OutputRecord) -> Vec<Cow<'_, str>> {
    let streams = record.streams.iter();
    streams
        .flat_map(|s| s.lines().into_iter().map(|text| compared(s, text)))
        .collect()
}

/// The lines that are known to be whole, with where they are: half a line would look like one that nobody else printed.
pub(super) fn whole_lines(record: &OutputRecord, seq: u64) -> Vec<(Place, Cow<'_, str>)> {
    let streams = record.streams.iter();
    streams
        .flat_map(|s| {
            s.whole_lines().into_iter().map(move |line| {
                let place = Place {
                    seq,
                    service: s.service.clone(),
                    stream: s.name,
                    line: line.number,
                };
                (place, compared(s, line.text))
            })
        })
        .collect()
}

/// A line as it is compared and shown: another service's name goes before its lines.
fn compared<'a>(stream: &Stream, text: &'a str) -> Cow<'a, str> {
    match &stream.service {
        Some(service) => Cow::Owned(format!("{}: {text}", service.name)),
        None => Cow::Borrowed(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::output_record::{read, STREAMS};

    #[test]
    fn lines_of_other_services_carry_their_name_and_lost_output_is_told() {
        let record = serde_json::json!({
            "stdout": "checked\n", "stderr": "",
            "services": [
                { "name": "db", "stdout": "", "stderr": "FATAL: no room\nhalf a li\n[... some of this trial's output was lost, here or before ...]\n", "incomplete": true },
                { "name": "web", "stdout": "up\n", "stderr": "" },
            ],
        });
        let record = read(record.to_string().as_bytes(), &STREAMS).unwrap();
        assert!(may_have_held_any_line(&record));
        let whole = whole_lines(&record, 7);
        let text: Vec<&str> = whole.iter().map(|(_, l)| l.as_ref()).collect();
        assert_eq!(text, ["checked", "db: FATAL: no room", "web: up"]);
        let db = &whole[1].0;
        assert_eq!((db.seq, db.stream, db.line), (7, "stderr", 1));
        assert_eq!(db.service.as_ref().map(|s| s.number), Some(1));
    }

    #[test]
    fn a_cut_in_a_long_stream_is_not_lost_output() {
        let cut = br#"{"stdout":"a\n[... 9 bytes omitted ...]\nb\n","stderr":"c","stdout_omitted_bytes":9}"#;
        let record = read(cut, &STREAMS).unwrap();
        assert!(!may_have_held_any_line(&record));
        assert!(lines(&record).contains(&Cow::Borrowed("c")));
    }

    #[test]
    fn a_list_of_services_that_cannot_be_read_may_hide_any_line() {
        let odd = br#"{"stdout":"a\n","stderr":"","services":7}"#;
        assert!(may_have_held_any_line(&read(odd, &STREAMS).unwrap()));
    }
}
