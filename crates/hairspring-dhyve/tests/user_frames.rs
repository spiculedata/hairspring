//! The frame reader against the guest's own encoding. `encode` below follows the guest's `hs_frame_encode` and
//! `hs_lines_feed` (2,000 encoded bytes a frame, 8,192 raw bytes held before a continued chunk, an escape never split, the
//! underscore of `HS_READY` as `\x5f`), and the cases are those of the guest's frame tests and its reference decoder.
use hairspring_dhyve::frames::decode;

const TEXT_MAX: usize = 2000;
const RAW_MAX: usize = 8192;

fn unit(raw: &[u8], i: usize) -> Vec<u8> {
    let b = raw[i];
    if b == b'\\' {
        return b"\\\\".to_vec();
    }
    if b == b'_' && i >= 2 && raw.len() >= i - 2 + 8 && &raw[i - 2..i + 6] == b"HS_READY" {
        return b"\\x5f".to_vec();
    }
    if b == b'\t' || (0x20..=0x7e).contains(&b) {
        return vec![b];
    }
    format!("\\x{b:02x}").into_bytes()
}

/// The frames for one chunk of a line; `cont` is true when the line goes on in a later chunk.
fn frames(tag: u8, raw: &[u8], cont: bool) -> Vec<Vec<u8>> {
    if raw.is_empty() && cont {
        return vec![];
    }
    let mut out = Vec::new();
    let mut text: Vec<u8> = Vec::new();
    let head = |plus: bool| {
        let mut h = vec![tag];
        if plus {
            h.push(b'+');
        }
        h.push(b' ');
        h
    };
    for i in 0..raw.len() {
        let u = unit(raw, i);
        if text.len() + u.len() > TEXT_MAX {
            out.push([head(true), std::mem::take(&mut text)].concat());
        }
        text.extend(u);
    }
    out.push([head(cont), text].concat());
    out
}

/// Frames for a stream's bytes the way the guest's line feeder cuts them; `finish` flushes an unterminated line.
fn feed(tag: u8, data: &[u8], finish: bool) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut open) = (Vec::new(), false);
    for &b in data {
        if b == b'\n' {
            out.extend(frames(tag, &buf, false));
            buf.clear();
            open = false;
            continue;
        }
        buf.push(b);
        if buf.len() == RAW_MAX {
            out.extend(frames(tag, &buf, true));
            buf.clear();
            open = true;
        }
    }
    if finish && (!buf.is_empty() || open) {
        out.extend(frames(tag, &buf, false));
    }
    out
}

fn clean(d: &hairspring_dhyve::frames::Decoded) -> bool {
    d.malformed == 0
}

#[test]
fn every_byte_value_comes_back_exactly() {
    let all: Vec<u8> = (0..=255u8).filter(|b| *b != b'\n').collect();
    let d = decode(&feed(b'O', &[all.clone(), vec![b'\n']].concat(), true));
    assert!(clean(&d));
    assert_eq!(d.stdout, vec![all]);
}

#[test]
fn a_4096_byte_line_and_a_long_line_with_odd_bytes_round_trip() {
    for n in [1usize, 1999, 2000, 2001, 4096, 8191, 8192, 8193, 20_000] {
        let line: Vec<u8> = (0..n)
            .map(|i| [b'a', b'\\', 0xff, b'_', b'\t', 0][i % 6])
            .collect();
        let d = decode(&feed(b'E', &[line.clone(), b"\n".to_vec()].concat(), true));
        assert!(clean(&d), "{n}");
        assert_eq!(d.stderr, vec![line], "{n}");
    }
}

#[test]
fn an_empty_line_may_be_o_space_or_a_bare_mark_and_an_empty_closing_frame_ends_a_line() {
    let d = decode(&[
        b"O ".to_vec(),
        b"E".to_vec(),
        b"O+ ab".to_vec(),
        b"O ".to_vec(),
    ]);
    assert!(clean(&d));
    assert_eq!(d.stdout, vec![b"".to_vec(), b"ab".to_vec()]);
    assert_eq!(d.stderr, vec![b"".to_vec()]);
}

#[test]
fn the_last_line_with_no_final_newline_is_kept_when_the_guest_flushes_it() {
    let d = decode(&feed(b'O', b"one\ntwo", true));
    assert!(clean(&d));
    assert_eq!(d.stdout, vec![b"one".to_vec(), b"two".to_vec()]);
}

#[test]
fn long_lines_of_the_two_streams_interleaved_join_per_tag() {
    let (a, b) = (vec![b'a'; 5000], vec![b'b'; 5000]);
    let fa = frames(b'O', &a, false);
    let fb = frames(b'E', &b, false);
    assert!(fa.len() > 2 && fb.len() > 2);
    let mut mixed = Vec::new();
    for i in 0..fa.len().max(fb.len()) {
        mixed.extend(fa.get(i).cloned());
        mixed.extend(fb.get(i).cloned());
    }
    let d = decode(&mixed);
    assert!(clean(&d));
    assert_eq!((d.stdout, d.stderr), (vec![a], vec![b]));
}

#[test]
fn the_underscore_of_hs_ready_is_escaped_and_decodes_back() {
    let enc = frames(b'O', b"say HS_READY now", false);
    assert_eq!(enc, vec![b"O say HS\\x5fREADY now".to_vec()]);
    assert_eq!(decode(&enc).stdout, vec![b"say HS_READY now".to_vec()]);
}

#[test]
fn a_bad_escape_or_a_frame_that_never_closes_is_counted_and_never_clean() {
    for bad in ["O ab\\x4", "O ab\\", "O \\q", "O \\x4g", "O+ ab"] {
        let d = decode(&[bad.as_bytes().to_vec()]);
        assert!(d.malformed >= 1, "{bad}");
    }
}

#[test]
fn text_that_looks_like_a_launcher_line_is_only_data_inside_a_frame() {
    let d = decode(&[
        b"O HS_EXIT 0 0".to_vec(),
        b"HS_EXIT 3 0".to_vec(),
        b"OK done".to_vec(),
    ]);
    assert_eq!(d.stdout, vec![b"HS_EXIT 0 0".to_vec()]);
    assert!(d.stderr.is_empty() && clean(&d));
}
