//! The host's count of a tree against the fixtures the guest's recount is tested with (guest/dhyve/tests/tree_fixtures.txt).
//! What is counted is defined in that file. The guest unpacks into memory and drops what does not fit without an error, so
//! the host refuses a tree over the caps and writes its totals for the guest to recount before the program starts.
use hairspring_dhyve::rootwalk::{
    walk, walk_for, NodeKind, Totals, TreeError, MAX_ENTRIES, MAX_TREE_BYTES, PAGE_BYTES,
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
            "etc" => {
                std::fs::create_dir_all(root.join("etc")).unwrap();
                ["hosts", "passwd", "group"]
                    .iter()
                    .for_each(|f| std::fs::write(root.join("etc").join(f), b"text\n").unwrap());
            }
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
            entries: 9,
            bytes: 4 * PAGE_BYTES
        }
    );
}

#[test]
fn the_default_caps_are_96_mib_of_whole_pages_and_15000_entries() {
    assert_eq!(MAX_TREE_BYTES, 96 * 1024 * 1024);
    assert_eq!(MAX_ENTRIES, 15_000);
}

/// What the host adds to a tree that has no `etc`: the directory and three files of one page each.
const ETC_ENTRIES: usize = 4;
const ETC_BYTES: u64 = 3 * PAGE_BYTES;

#[test]
fn a_tree_of_tiny_files_is_counted_in_whole_pages_though_its_raw_size_is_small() {
    let root = scratch("tiny");
    let files = 3_000u64;
    for i in 0..files {
        std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
    }
    let totals = walk(&root).unwrap().totals();
    assert_eq!(totals.bytes, files * PAGE_BYTES + ETC_BYTES);
}

#[test]
fn at_the_new_limits_the_entries_run_out_before_the_bytes_do_for_tiny_files() {
    // 15,000 entries of one page each are 58 MiB, under the 96 MiB cap: the entry cap is what refuses a tree of tiny files.
    assert!(MAX_ENTRIES as u64 * PAGE_BYTES < MAX_TREE_BYTES);
    let root = scratch("tinyentries");
    for i in 0..MAX_ENTRIES {
        std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
    }
    assert!(matches!(
        walk(&root),
        Err(TreeError::TooManyEntries { fit: Some(320), .. })
    ));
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
    // The host's own files count against the cap too.
    let cap_pages = (MAX_TREE_BYTES - ETC_BYTES) / PAGE_BYTES;
    assert_eq!(at(cap_pages).unwrap().totals().bytes, MAX_TREE_BYTES);
    assert!(matches!(at(cap_pages + 1), Err(TreeError::TooBig { .. })));
}

#[test]
fn the_entry_cap_counts_what_the_host_adds_and_refuses_one_over() {
    let at = |files: usize| {
        let root = scratch(&format!("entries{files}"));
        for i in 0..files {
            std::fs::File::create(root.join(format!("f{i}"))).unwrap();
        }
        walk(&root)
    };
    // The four directories and the etc directory and files the host adds are entries too; the files it adds are not empty.
    let room = MAX_ENTRIES - 4 - ETC_ENTRIES;
    assert_eq!(at(room).unwrap().totals().entries, MAX_ENTRIES as u64);
    assert!(matches!(
        at(room + 1),
        Err(TreeError::TooManyEntries {
            limit: 15_000,
            memory_mib: 256,
            fit: Some(320),
            worst: Some(320),
            ..
        })
    ));
}

#[test]
fn a_bigger_memory_takes_a_bigger_tree_and_a_refusal_says_which_memory_would_fit() {
    let root = scratch("bigmem");
    let f = std::fs::File::create(root.join("big")).unwrap();
    f.set_len(217 * 1024 * 1024).unwrap();
    let refused = walk(&root).unwrap_err().to_string();
    assert!(refused.contains("`memory_mib` = 256"), "{refused}");
    assert!(
        refused.contains("a `memory_mib` of at least 512"),
        "{refused}"
    );
    assert!(walk_for(&root, 512).is_ok());
    assert!(
        walk_for(&root, 448).is_err(),
        "(448 - 64) / 2 = 192 MiB is too small for 217"
    );
}

#[test]
fn a_refusal_says_how_much_more_memory_files_that_do_not_compress_may_need() {
    let root = scratch("worst");
    let f = std::fs::File::create(root.join("big")).unwrap();
    f.set_len(447 * 1024 * 1024).unwrap();
    let refused = walk_for(&root, 512).unwrap_err().to_string();
    assert!(
        refused.contains("at least 960; if they do not compress, up to 1088"),
        "{refused}"
    );
}

#[test]
fn a_tree_no_memory_takes_is_refused_without_a_suggestion() {
    let root = scratch("nomem");
    let f = std::fs::File::create(root.join("huge")).unwrap();
    f.set_len(1000 * 1024 * 1024).unwrap();
    let refused = walk_for(&root, 2048).unwrap_err().to_string();
    assert!(
        refused.contains("no `memory_mib` up to 2048 would fit them"),
        "{refused}"
    );
}

fn names(tree: &hairspring_dhyve::rootwalk::Tree) -> Vec<String> {
    tree.nodes
        .iter()
        .map(|n| String::from_utf8_lossy(&n.rel).into_owned())
        .collect()
}

fn text_of(tree: &hairspring_dhyve::rootwalk::Tree, rel: &str) -> Option<Vec<u8>> {
    tree.nodes
        .iter()
        .find(|n| n.rel == rel.as_bytes())
        .and_then(|n| match &n.kind {
            NodeKind::Text { data } => Some(data.to_vec()),
            _ => None,
        })
}

#[test]
fn a_tree_without_etc_files_gets_hosts_passwd_and_group_after_their_directory() {
    let root = scratch("etcnone");
    std::fs::write(root.join("a"), b"x").unwrap();
    let tree = walk(&root).unwrap();
    let all = names(&tree);
    let at = |n: &str| all.iter().position(|x| x == n).unwrap();
    for f in ["etc/hosts", "etc/passwd", "etc/group"] {
        assert!(at("etc") < at(f), "{f} comes before its parent");
    }
    assert!(text_of(&tree, "etc/hosts")
        .unwrap()
        .starts_with(b"127.0.0.1\tlocalhost"));
    assert!(String::from_utf8(text_of(&tree, "etc/hosts").unwrap())
        .unwrap()
        .contains("::1"));
    assert!(text_of(&tree, "etc/passwd")
        .unwrap()
        .starts_with(b"root:x:0:0:"));
    assert!(text_of(&tree, "etc/group")
        .unwrap()
        .starts_with(b"root:x:0:"));
}

#[test]
fn a_file_the_tree_has_is_never_overwritten_and_an_empty_hosts_is_filled_in_its_place() {
    let root = scratch("etchave");
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::fs::write(root.join("etc/passwd"), b"mine:x:1:1::/:/bin/sh\n").unwrap();
    std::fs::write(root.join("etc/hosts"), b"").unwrap();
    std::fs::write(root.join("etc/zz"), b"z").unwrap();
    let tree = walk(&root).unwrap();
    assert_eq!(
        text_of(&tree, "etc/passwd"),
        None,
        "the user's passwd was replaced"
    );
    assert!(
        text_of(&tree, "etc/hosts").is_some(),
        "an empty hosts is filled in"
    );
    assert!(text_of(&tree, "etc/group").is_some());
    let all = names(&tree);
    assert_eq!(all.iter().filter(|n| *n == "etc/hosts").count(), 1);
    let at = |n: &str| all.iter().position(|x| x == n).unwrap();
    assert!(at("etc") < at("etc/group"));
}

#[test]
fn nothing_is_added_when_etc_is_a_link_or_a_file_or_hosts_is_a_link() {
    let root = scratch("etclink");
    std::os::unix::fs::symlink("/somewhere", root.join("etc")).unwrap();
    let tree = walk(&root).unwrap();
    assert!(!names(&tree).iter().any(|n| n.starts_with("etc/")));
    let root = scratch("etcfile");
    std::fs::write(root.join("etc"), b"x").unwrap();
    assert!(!names(&walk(&root).unwrap())
        .iter()
        .any(|n| n.starts_with("etc/")));
    let root = scratch("hostslink");
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::os::unix::fs::symlink("/proc/hosts", root.join("etc/hosts")).unwrap();
    let tree = walk(&root).unwrap();
    assert_eq!(text_of(&tree, "etc/hosts"), None);
}

#[test]
fn an_empty_passwd_or_group_is_the_users_own_and_is_not_filled() {
    for name in ["passwd", "group"] {
        let root = scratch(&format!("etcempty-{name}"));
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::write(root.join("etc").join(name), b"").unwrap();
        let tree = walk(&root).unwrap();
        let rel = format!("etc/{name}");
        assert_eq!(text_of(&tree, &rel), None, "an empty {name} was filled");
        let node = tree.nodes.iter().find(|n| n.rel == rel.as_bytes()).unwrap();
        assert!(matches!(node.kind, NodeKind::File { size: 0 }), "{name}");
        // The others are still added.
        assert!(text_of(&tree, "etc/hosts").is_some());
    }
}
