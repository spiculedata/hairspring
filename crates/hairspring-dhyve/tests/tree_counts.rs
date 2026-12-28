//! The host's count of a tree against the fixtures the guest's recount is tested with (guest/dhyve/tests/tree_fixtures.txt).
//! What is counted is defined in that file. The guest unpacks into memory and drops what does not fit without an error, so
//! the host refuses a tree over the caps and writes its totals for the guest to recount before the program starts.
use hairspring_dhyve::rootwalk::{
    walk, Totals, TreeError, MAX_ENTRIES, MAX_TREE_BYTES, PAGE_BYTES,
};
use std::path::{Path, PathBuf};

const FIXTURES: &str = include_str!("../../../guest/dhyve/tests/tree_fixtures.txt");

struct Fixture {
    name: String,
    lines: Vec<Vec<String>>,
    expect: (u64, u64),
}

fn parse() -> Vec<Fixture> {
    let mut out: Vec<Fixture> = Vec::new();
    for line in FIXTURES.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<String> = line.split(' ').map(String::from).collect();
        match words[0].as_str() {
            "fixture" => out.push(Fixture {
                name: words[1].clone(),
                lines: Vec::new(),
                expect: (0, 0),
            }),
            "expect" => {
                out.last_mut().unwrap().expect =
                    (words[1].parse().unwrap(), words[2].parse().unwrap())
            }
            _ => out.last_mut().unwrap().lines.push(words),
        }
    }
    out
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hs-tree-counts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make(root: &Path, lines: &[Vec<String>]) {
    for words in lines {
        let at = |i: usize| root.join(&words[i]);
        match words[0].as_str() {
            "mounts" => ["proc", "sys", "dev", "tmp"]
                .iter()
                .for_each(|d| std::fs::create_dir_all(root.join(d)).unwrap()),
            "d" => std::fs::create_dir_all(at(1)).unwrap(),
            "f" => std::fs::write(at(1), vec![b'x'; words[2].parse().unwrap()]).unwrap(),
            "l" => std::os::unix::fs::symlink(&words[2], at(1)).unwrap(),
            "h" => std::fs::hard_link(at(2), at(1)).unwrap(),
            other => panic!("unknown fixture line {other}"),
        }
    }
}

#[test]
fn every_fixture_gives_the_counts_the_guest_is_tested_with() {
    let fixtures = parse();
    assert!(fixtures.len() >= 7);
    for f in fixtures {
        let root = scratch(&f.name);
        make(&root, &f.lines);
        let totals = walk(&root).unwrap().totals();
        assert_eq!((totals.entries, totals.bytes), f.expect, "{}", f.name);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn a_tree_with_no_mount_points_gets_them_and_they_are_counted() {
    let root = scratch("nomounts");
    std::fs::write(root.join("a"), b"x").unwrap();
    let totals = walk(&root).unwrap().totals();
    assert_eq!(
        totals,
        Totals {
            entries: 5,
            bytes: PAGE_BYTES
        }
    );
}

#[test]
fn the_caps_are_48_mib_of_whole_pages_and_15000_entries() {
    assert_eq!(MAX_TREE_BYTES, 48 * 1024 * 1024);
    assert_eq!(MAX_ENTRIES, 15_000);
}

#[test]
fn a_tree_of_tiny_files_is_counted_in_whole_pages_and_refused_though_its_raw_size_is_small() {
    let root = scratch("tiny");
    let files = MAX_TREE_BYTES / PAGE_BYTES + 1;
    for i in 0..files {
        std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
    }
    assert!(
        files < MAX_ENTRIES as u64 - 4,
        "the entry cap is not what refuses it"
    );
    match walk(&root) {
        Err(TreeError::TooBig(n)) => assert_eq!(n, files * PAGE_BYTES),
        other => panic!("{other:?}"),
    }
}

#[test]
fn just_under_the_byte_cap_is_accepted_and_just_over_is_refused() {
    let at = |pages: u64| {
        let root = scratch(&format!("edge{pages}"));
        let per_file = 1024u64; // pages
        let (full, rest) = (pages / per_file, pages % per_file);
        for i in 0..full {
            let f = std::fs::File::create(root.join(format!("f{i}"))).unwrap();
            f.set_len(per_file * PAGE_BYTES).unwrap();
        }
        if rest > 0 {
            let f = std::fs::File::create(root.join("rest")).unwrap();
            f.set_len(rest * PAGE_BYTES).unwrap();
        }
        walk(&root)
    };
    let cap_pages = MAX_TREE_BYTES / PAGE_BYTES;
    assert_eq!(at(cap_pages).unwrap().totals().bytes, MAX_TREE_BYTES);
    assert!(matches!(at(cap_pages + 1), Err(TreeError::TooBig(_))));
}

#[test]
fn the_entry_cap_counts_the_mount_points_and_refuses_one_over() {
    let at = |files: usize| {
        let root = scratch(&format!("entries{files}"));
        for i in 0..files {
            std::fs::File::create(root.join(format!("f{i}"))).unwrap();
        }
        walk(&root)
    };
    // The four directories the host adds are entries too.
    assert_eq!(
        at(MAX_ENTRIES - 4).unwrap().totals().entries,
        MAX_ENTRIES as u64
    );
    assert!(matches!(
        at(MAX_ENTRIES - 3),
        Err(TreeError::TooManyEntries)
    ));
}
