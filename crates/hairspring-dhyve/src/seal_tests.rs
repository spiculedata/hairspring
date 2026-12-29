use super::*;
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("hs-dhyve-seal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn seal(&self, bytes: &[u8]) -> String {
        let path = self.0.join("file");
        std::fs::write(&path, bytes).unwrap();
        seal_file(&path).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two whole segments and a part of a third that ends inside a page; pages of data and long runs of zeros.
fn memory() -> Vec<u8> {
    let mut bytes = vec![0; 2 * SEGMENT_BYTES + 5 * PAGE_BYTES + 100];
    for start in [
        0,
        7 * PAGE_BYTES,
        SEGMENT_BYTES - PAGE_BYTES,
        SEGMENT_BYTES + 3 * PAGE_BYTES,
    ] {
        for (i, b) in bytes[start..start + PAGE_BYTES].iter_mut().enumerate() {
            *b = (i % 251) as u8 + 1;
        }
    }
    bytes
}

fn with_byte(bytes: &[u8], at: usize, value: u8) -> Vec<u8> {
    let mut changed = bytes.to_vec();
    assert_ne!(changed[at], value, "the change must be one");
    changed[at] = value;
    changed
}

#[test]
fn the_number_of_threads_does_not_change_the_seal() {
    let s = Scratch::new("threads");
    let expected = s.seal(&memory());
    for workers in [0, 1, 2, 3, 4, 9] {
        assert_eq!(
            seal_with(&s.0.join("file"), workers, Builder::new).unwrap(),
            expected
        );
    }
}

#[test]
fn one_changed_byte_anywhere_changes_the_seal() {
    let s = Scratch::new("byte");
    let bytes = memory();
    let first = s.seal(&bytes);
    let last = bytes.len() - 1;
    for (what, at) in [
        ("the first byte", 0),
        ("a page of data", 7 * PAGE_BYTES + 99),
        ("the last byte of a page of zeros", 3 * PAGE_BYTES - 1),
        ("the last byte of a segment", SEGMENT_BYTES - 1),
        ("the first byte of a segment", SEGMENT_BYTES),
        ("the last segment", 2 * SEGMENT_BYTES),
        ("the last byte, in a part of a page", last),
    ] {
        assert_ne!(s.seal(&with_byte(&bytes, at, 0xee)), first, "{what}");
    }
    assert_eq!(s.seal(&bytes), first);
}

#[test]
fn a_page_that_becomes_zeros_changes_the_seal() {
    let s = Scratch::new("zeroed");
    let bytes = memory();
    let mut zeroed = bytes.clone();
    zeroed[7 * PAGE_BYTES..8 * PAGE_BYTES].fill(0);
    assert_ne!(s.seal(&zeroed), s.seal(&bytes));
}

#[test]
fn a_page_that_moves_changes_the_seal() {
    let s = Scratch::new("moved");
    let at = |place: usize| {
        let mut bytes = vec![0; 2 * SEGMENT_BYTES];
        bytes[place * PAGE_BYTES..][..PAGE_BYTES].fill(7);
        bytes
    };
    let first = s.seal(&at(1));
    assert_ne!(s.seal(&at(2)), first, "within a segment");
    let same_place_next_segment = 1 + SEGMENT_BYTES / PAGE_BYTES;
    assert_ne!(s.seal(&at(same_place_next_segment)), first);
}

#[test]
fn the_length_counts_when_every_byte_is_zero() {
    let s = Scratch::new("length");
    let lengths = [
        0,
        1,
        PAGE_BYTES,
        PAGE_BYTES + 1,
        SEGMENT_BYTES,
        SEGMENT_BYTES + 1,
    ];
    let seals: std::collections::BTreeSet<_> =
        lengths.iter().map(|n| s.seal(&vec![0; *n])).collect();
    assert_eq!(seals.len(), lengths.len());
}

#[test]
fn a_file_with_holes_has_the_seal_of_the_same_file_written_out() {
    let s = Scratch::new("holes");
    let written = s.seal(&with_byte(&vec![0; 3 * SEGMENT_BYTES], SEGMENT_BYTES, 1));
    let path = s.0.join("sparse");
    let sparse = File::create(&path).unwrap();
    sparse.set_len(3 * SEGMENT_BYTES as u64).unwrap();
    sparse.write_all_at(&[1], SEGMENT_BYTES as u64).unwrap();
    assert_eq!(seal_file(&path).unwrap(), written);
}

#[test]
fn a_system_that_gives_no_thread_costs_time_and_not_the_seal() {
    let s = Scratch::new("no-thread");
    let expected = s.seal(&memory());
    let refused = || Builder::new().stack_size(1 << 60);
    assert!(
        refused().spawn(|| ()).is_err(),
        "the stand-in must be refused"
    );
    let got = seal_with(&s.0.join("file"), MAX_WORKERS, refused);
    assert_eq!(got.unwrap(), expected);
}

#[test]
fn a_missing_file_has_no_seal() {
    let s = Scratch::new("missing");
    assert_eq!(
        seal_file(&s.0.join("none")).unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn what_is_not_a_regular_file_is_refused_whatever_its_size_says() {
    let s = Scratch::new("kinds");
    for path in [s.0.as_path(), Path::new("/dev/null")] {
        assert_eq!(
            seal_file(path).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "{path:?}"
        );
    }
}

#[test]
fn a_file_that_grew_or_shrank_while_it_was_read_is_an_error_and_not_a_seal() {
    let s = Scratch::new("resized");
    let path = s.0.join("file");
    std::fs::write(&path, [1; 10]).unwrap();
    let file = File::open(&path).unwrap();
    let kind = |len| {
        seal_of_length(&file, len, 1, Builder::new)
            .unwrap_err()
            .kind()
    };
    assert!(seal_of_length(&file, 10, 1, Builder::new).is_ok());
    assert_eq!(kind(9), ErrorKind::InvalidData, "grew from 9 to 10");
    assert_eq!(kind(0), ErrorKind::InvalidData, "grew from nothing");
    assert_eq!(kind(20), ErrorKind::UnexpectedEof, "shrank from 20 to 10");
}
