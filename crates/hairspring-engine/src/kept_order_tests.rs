use super::*;
use crate::kept_faults::{KeptEvent, KeptEvents, KeptHappenings};
use crate::kept_output::{output_json_with, Printed};
use serde_json::json;

const DB_OUT: usize = 2;
const DB_ERR: usize = 3;

fn lines(stream: usize, count: u64) -> Came {
    Came::Lines { stream, count }
}

fn happened(events: usize, order: Vec<Came>) -> KeptHappenings {
    let event = KeptEvent {
        seq: 1,
        at_ns: 2,
        kind: "go".into(),
        service: None,
        network: None,
        fault: None,
        detail: None,
    };
    KeptHappenings {
        events: Some(KeptEvents {
            list: vec![event; events],
            lost: 0,
        }),
        faults: None,
        order: Some(order),
    }
}

fn printed<'a>(stdout: &'a [u8], stderr: &'a [u8], incomplete: bool) -> Printed<'a> {
    Printed {
        stdout,
        stderr,
        incomplete,
        cut_at_ns: None,
    }
}

fn record(main: Printed, db: Printed, happened: &KeptHappenings) -> Value {
    let text = output_json_with(main, &[("db", db)], None, happened);
    assert!(text.len() <= MAX_OUTPUT_JSON_BYTES, "{}", text.len());
    serde_json::from_str(&text).unwrap()
}

/// The lines of a record in the order it gives, each as `stream:text`, and `event` for an event.
fn read_back(record: &Value) -> Vec<String> {
    let order = of_record(record).expect("an order");
    let (parts, _) = parts(record).unwrap();
    let texts: Vec<Vec<String>> = parts
        .iter()
        .flat_map(|p| STREAMS.map(|s| p.stream(s).unwrap()))
        .map(|s| s.lines().iter().map(|l| (*l).to_string()).collect())
        .collect();
    let mut at = vec![0; texts.len()];
    let mut all = Vec::new();
    for pair in order.as_chunks::<2>().0 {
        for _ in 0..pair[1] {
            let Ok(stream) = usize::try_from(pair[0]) else {
                all.push("event".to_string());
                continue;
            };
            all.push(format!("{stream}:{}", texts[stream][at[stream]]));
            at[stream] += 1;
        }
    }
    all
}

#[test]
fn lines_of_all_streams_and_events_are_told_in_the_order_they_came() {
    let came = vec![
        lines(DB_OUT, 1),
        Came::Event,
        lines(0, 1),
        lines(0, 1),
        lines(DB_ERR, 1),
        Came::Event,
        lines(0, 1),
    ];
    let record = record(
        printed(b"a\nb\nc\n", b"", false),
        printed(b"up\n", b"bad\n", false),
        &happened(2, came),
    );
    assert_eq!(
        record[ORDER_KEY],
        json!([2, 1, -1, 1, 0, 2, 3, 1, -1, 1, 0, 1])
    );
    assert_eq!(
        read_back(&record),
        ["2:up", "event", "0:a", "0:b", "3:bad", "event", "0:c"]
    );
}

#[test]
fn a_record_without_one_says_nothing_and_still_reads() {
    let old = json!({"stdout": "a\n", "stderr": "", "services": []});
    assert_eq!(of_record(&old), None);
    let none = KeptHappenings::default();
    let record = record(printed(b"a\n", b"", false), Printed::default(), &none);
    assert!(record.get(ORDER_KEY).is_none());
}

#[test]
fn a_stream_that_was_cut_keeps_its_place_with_the_note_where_the_middle_was() {
    let long: Vec<u8> = (0..30_000)
        .flat_map(|i| format!("line {i}\n").into_bytes())
        .collect();
    let came = (0..30_000)
        .flat_map(|i| {
            let other = (i % 10_000 == 0).then_some(lines(DB_OUT, 1));
            other.into_iter().chain([lines(0, 1)])
        })
        .collect();
    let record = record(
        printed(&long, b"", false),
        printed(b"x\ny\nz\n", b"", false),
        &happened(0, came),
    );
    let all = read_back(&record);
    let place = |text: &str| all.iter().position(|l| l == text).unwrap();
    assert_eq!(all[..3], ["2:x", "0:line 0", "0:line 1"]);
    let note = all
        .iter()
        .position(|l| l.ends_with("bytes omitted ...]"))
        .unwrap();
    assert!(note < place("2:y") && place("2:y") < place("2:z"));
    assert_eq!(all.last().unwrap(), "0:line 29999");
}

#[test]
fn every_way_to_cut_a_short_text_gives_an_order_of_its_lines() {
    for text in ["a\n", "\n\n\n", "ab\ncd\n", "a\n\nbcd\ne\n", "abcdefgh\n"] {
        for limit in 0..=text.len() + 1 {
            for lost in [false, true] {
                let mut kept = crate::head_tail::HeadTail::new(limit);
                kept.push(text.as_bytes());
                let (mut shown, _) = kept.finish();
                if lost {
                    if !shown.is_empty() && !shown.ends_with('\n') {
                        shown.push('\n');
                    }
                    shown.push_str("note\n");
                }
                let whole = line_ends(text.as_bytes());
                let counted = KeptLines::new(text.as_bytes(), limit, lost);
                let sum: u64 = (0..whole).map(|i| counted.at(i)).sum();
                let has = shown.strip_suffix('\n').map_or(shown.as_str(), |s| s);
                assert_eq!(
                    sum,
                    has.split('\n').count() as u64,
                    "{text:?} {limit} {lost} {shown:?}"
                );
            }
        }
    }
}

#[test]
fn notes_about_lost_output_are_counted_also_in_an_empty_stream() {
    let record = record(
        printed(b"a\n", b"", true),
        printed(b"", b"", true),
        &happened(0, vec![lines(0, 1)]),
    );
    let note = crate::kept_output::INCOMPLETE_NOTE;
    let all = read_back(&record);
    assert_eq!(all[0], "0:a");
    let rest = [0, 1, 2, 3].map(|s| format!("{s}:{note}"));
    assert_eq!(all[1..], rest);
}

#[test]
fn events_past_those_that_are_kept_are_not_told() {
    let came = vec![Came::Event, lines(0, 1), Came::Event, Came::Event];
    let record = record(
        printed(b"a\n", b"", false),
        Printed::default(),
        &happened(1, came),
    );
    assert_eq!(record[ORDER_KEY], json!([-1, 1, 0, 1]));
}

#[test]
fn an_order_that_is_not_of_these_lines_is_left_out() {
    for came in [vec![], vec![lines(0, 2)], vec![lines(0, 1), lines(9, 1)]] {
        let record = record(
            printed(b"a\n", b"", false),
            Printed::default(),
            &happened(0, came),
        );
        assert!(record.get(ORDER_KEY).is_none());
        assert_eq!(record["stdout"], "a\n");
    }
}

#[test]
fn output_is_never_cut_for_the_order() {
    // Two streams that take turns with one letter a line: the order is longer than they are.
    let text = b"x\n".repeat(16_000);
    let came: Vec<Came> = (0..32_000).map(|i| lines(i % 2, 1)).collect();
    let with = record(
        printed(&text, &text, false),
        Printed::default(),
        &happened(0, came),
    );
    assert!(with.get(ORDER_KEY).is_none());
    assert_eq!(with["stdout"].as_str().unwrap().len(), text.len());
}

#[test]
fn a_list_from_a_worker_is_checked_when_it_comes_and_when_it_is_read() {
    for bad in [
        json!({}),
        json!("0 1"),
        json!([0]),
        json!([0, 0]),
        json!([-2, 1]),
        json!([66, 1]),
        json!([0, -1]),
        json!([0, 1.5]),
        json!([0, 200_000]),
    ] {
        assert!(!is_sound(&bad), "{bad}");
    }
    assert!(is_sound(&json!([])) && is_sound(&json!([65, 1, -1, 4])));
    let of = |order: Value| {
        let db = json!({"name": "db", "stdout": "x\n"});
        of_record(&json!({"stdout": "a\nb\n", "services": [db], "order": order}))
    };
    assert_eq!(of(json!([0, 1, 2, 1, 0, 1])), Some(vec![0, 1, 2, 1, 0, 1]));
    for wrong in [
        json!([0, 2]),
        json!([0, 3, 2, 1]),
        json!([0, 2, 2, 1, -1, 1]),
        json!([0, 2, 2, 1, 4, 1]),
    ] {
        assert_eq!(of(wrong.clone()), None, "{wrong}");
    }
}
