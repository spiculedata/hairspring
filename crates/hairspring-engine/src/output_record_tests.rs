use super::*;
use serde_json::json;

fn gap(record: Value, wanted: &[&'static str]) -> Option<Gap> {
    read(record.to_string().as_bytes(), wanted).unwrap().gap
}

fn streams(record: &Value) -> Vec<Stream> {
    read(record.to_string().as_bytes(), &STREAMS)
        .unwrap()
        .streams
}

fn whole(record: &Value) -> Vec<(u64, String)> {
    streams(record)
        .iter()
        .flat_map(Stream::whole_lines)
        .map(|l| (l.number, l.text.to_owned()))
        .collect()
}

fn numbered(lines: &[(u64, &str)]) -> Vec<(u64, String)> {
    lines.iter().map(|(n, t)| (*n, (*t).to_owned())).collect()
}

#[test]
fn only_the_streams_asked_for_decide_whether_something_is_missing() {
    let record = json!({ "stdout": "a", "stderr": "b", "stderr_omitted_bytes": 5 });
    assert_eq!(gap(record.clone(), &["stdout"]), None);
    assert_eq!(gap(record.clone(), &["stderr"]), Some(Gap::Cut));
    assert_eq!(gap(record, &STREAMS), Some(Gap::Cut));
    let half = json!({ "stdout": "a" });
    assert_eq!(gap(half.clone(), &["stdout"]), None);
    assert_eq!(gap(half, &STREAMS), Some(Gap::StreamMissing));
}

#[test]
fn zero_bytes_left_out_is_nothing_left_out() {
    let record = json!({ "stdout": "a", "stdout_omitted_bytes": 0 });
    assert_eq!(gap(record, &["stdout"]), None);
}

#[test]
fn a_stream_of_exactly_a_keepers_limit_may_be_the_end_of_a_longer_one() {
    for len in [65536, 65533, 32768, 16384, 8191, 1024] {
        assert!(may_have_lost_its_beginning(len), "{len}");
    }
    for len in [0, 1, 1020, 1025, 40_000, 65_532, 65_537] {
        assert!(!may_have_lost_its_beginning(len), "{len}");
    }
}

#[test]
fn what_is_not_a_record_is_not_read_as_an_empty_one() {
    assert!(read(b"not json", &["stdout"]).is_none());
    assert!(read(b"[]", &["stdout"]).is_none());
}

#[test]
fn output_lost_before_the_host_had_it_is_a_gap_in_every_stream() {
    let record = json!({ "stdout": "", "stderr": "", "incomplete": true });
    assert_eq!(gap(record.clone(), &["stdout"]), Some(Gap::Lost));
    assert_eq!(gap(record, &["stderr"]), Some(Gap::Lost));
    let odd = json!({ "stdout": "", "stderr": "", "incomplete": "yes" });
    assert_eq!(gap(odd, &STREAMS), Some(Gap::Lost), "not taken for whole");
    let cut = json!({ "stdout": "", "stderr": "", "stderr_omitted_bytes": 1, "incomplete": true });
    assert_eq!(gap(cut, &STREAMS), Some(Gap::Cut));
}

#[test]
fn the_other_services_follow_the_test_service_in_the_records_order() {
    let record = json!({
        "stdout": "test\n", "stderr": "",
        "services": [
            { "name": "db", "stdout": "db\n", "stderr": "e\n" },
            { "name": "web", "stdout": "web\n", "stderr": "" },
        ],
    });
    let all = streams(&record);
    let said: Vec<_> = all
        .iter()
        .map(|s| {
            let service = s.service.as_ref().map(|s| (s.number, s.name.as_str()));
            (service, s.name, s.position())
        })
        .collect();
    assert_eq!(
        said,
        [
            (None, "stdout", 0),
            (None, "stderr", 1),
            (Some((1, "db")), "stdout", 2),
            (Some((1, "db")), "stderr", 3),
            (Some((2, "web")), "stdout", 4),
            (Some((2, "web")), "stderr", 5),
        ]
    );
    assert_eq!(gap(record, &STREAMS), None);
}

#[test]
fn a_gap_in_one_service_is_a_gap_of_the_trial() {
    let with = |service: Value| json!({ "stdout": "", "stderr": "", "services": [service] });
    let lost = with(json!({ "name": "db", "stdout": "", "stderr": "", "incomplete": true }));
    assert_eq!(gap(lost, &STREAMS), Some(Gap::Lost));
    let cut = with(json!({ "name": "db", "stdout": "", "stderr": "", "stdout_omitted_bytes": 3 }));
    assert_eq!(gap(cut.clone(), &STREAMS), Some(Gap::Cut));
    assert_eq!(gap(cut, &["stderr"]), None);
    let half = with(json!({ "name": "db", "stdout": "" }));
    assert_eq!(gap(half, &STREAMS), Some(Gap::StreamMissing));
}

#[test]
fn a_list_of_services_that_cannot_be_read_whole_is_a_gap_and_costs_nothing_else() {
    let one = json!({ "name": "db", "stdout": "x", "stderr": "" });
    for services in [
        json!({}),
        json!(null),
        json!([one, 5]),
        json!([one, { "stdout": "no name", "stderr": "" }]),
        Value::Array(vec![one.clone(); MAX_SERVICES + 1]),
    ] {
        let record = json!({ "stdout": "a", "stderr": "", "services": services });
        assert_eq!(gap(record.clone(), &STREAMS), Some(Gap::StreamMissing));
        assert_eq!(streams(&record)[0].text, "a");
        assert!(streams(&record).len() <= (MAX_SERVICES + 1) * STREAMS.len());
    }
}

#[test]
fn whole_lines_leave_out_the_note_of_a_cut_and_the_halves_beside_it() {
    let text = "started\nhal\n[... 900 bytes omitted ...]\nf a line\nend\n";
    let record = json!({ "stdout": text, "stderr": "", "stdout_omitted_bytes": 900 });
    assert_eq!(whole(&record), numbered(&[(1, "started"), (5, "end")]));
    // A program's own line that reads like the note is a line like any other when nothing was cut.
    let own = json!({ "stdout": "a\n[... 900 bytes omitted ...]\nb\n", "stderr": "" });
    assert_eq!(whole(&own).len(), 3);
}

#[test]
fn whole_lines_leave_out_the_note_of_lost_output_and_the_line_before_it() {
    let record = json!({
        "stdout": format!("a\nhalf\n{LOST_NOTE}\n"),
        "stderr": format!("{LOST_NOTE}\n"),
        "incomplete": true,
    });
    assert_eq!(whole(&record), numbered(&[(1, "a")]));
    let own = json!({ "stdout": format!("{LOST_NOTE}\n"), "stderr": "" });
    assert_eq!(whole(&own), numbered(&[(1, LOST_NOTE)]));
}

#[test]
fn the_first_line_is_not_whole_when_the_beginning_may_be_missing() {
    let text = format!("half\nwhole\n{}", "x".repeat(1024 - 11));
    let record = json!({ "stdout": text, "stderr": "" });
    let lines = whole(&record);
    assert_eq!((lines[0].0, lines[0].1.as_str()), (2, "whole"));
}

#[test]
fn a_service_has_no_beginning_that_was_dropped_without_a_word() {
    let service = json!({ "name": "db", "stdout": "x".repeat(1024), "stderr": "" });
    let record = json!({ "stdout": "", "stderr": "", "services": [service] });
    assert_eq!(gap(record, &STREAMS), None);
}

#[test]
fn lines_are_split_at_line_feeds_without_an_empty_one_at_the_end() {
    let lines = |text: &str| {
        let record = json!({ "stdout": text, "stderr": "" });
        let all = streams(&record);
        all[0]
            .lines()
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(lines("a\n\nb\n"), ["a", "", "b"]);
    assert_eq!(lines("a\r"), ["a\r"]);
    assert!(lines("").is_empty());
    assert_eq!(lines("\n"), [""]);
}

#[test]
fn a_note_is_one_only_where_the_record_says_that_something_is_missing() {
    let note = "[... 900 bytes omitted ...]";
    let text = format!("a\n{note}\nb\n[... 90 bytes omitted ...]\n{LOST_NOTE}\n");
    let notes = |record: Value| {
        let all = streams(&record);
        let lines = all[0].lines();
        (0..lines.len())
            .filter(|i| all[0].is_note(&lines, *i))
            .collect::<Vec<_>>()
    };
    let none = json!({ "stdout": text, "stderr": "" });
    assert!(notes(none).is_empty());
    let cut = json!({ "stdout": text, "stderr": "", "stdout_omitted_bytes": 900 });
    assert_eq!(notes(cut), [1]);
    let lost = json!({ "stdout": text, "stderr": "", "incomplete": true });
    assert_eq!(notes(lost), [4]);
}

#[test]
fn what_is_left_of_a_note_whose_beginning_was_dropped_is_a_note() {
    let text = format!("0 bytes omitted ...]\n{}\n", "x".repeat(1024 - 22));
    let record = json!({ "stdout": text, "stderr": "", "stdout_omitted_bytes": 900 });
    let all = streams(&record);
    assert!(all[0].is_note(&all[0].lines(), 0));
    assert!(!all[0].is_note(&all[0].lines(), 1));
}
