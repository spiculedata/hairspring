use super::*;
use crate::test_tar::TestTar;
use hairspring_pack::cpio::{read_entries, Entry as Read1, MODE_BITS};
use std::path::PathBuf;

/// A new file for one test, removed at its end.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn converted(name: &str, tar: TestTar) -> (Scratch, Result<Contents, String>) {
    converted_from(name, tar, "")
}

fn converted_from(
    name: &str,
    tar: TestTar,
    start_folder: &str,
) -> (Scratch, Result<Contents, String>) {
    let path = std::env::temp_dir().join(format!("hs-export-{name}-{}", std::process::id()));
    let file = File::create_new(&path).unwrap(); // fails if somebody else has made it
    let contents = convert(
        &tar.end()[..],
        &file,
        77,
        start_folder,
        &mut Room::default(),
    );
    (Scratch(path), contents)
}

fn entries(file: &Scratch) -> Vec<Read1> {
    read_entries(&std::fs::read(&file.0).unwrap()).unwrap()
}

fn refused(name: &str, tar: TestTar) -> String {
    converted(name, tar).1.unwrap_err()
}

#[test]
fn owners_modes_times_and_links_come_through_as_they_are() {
    let tar = TestTar::new()
        .dir("data")
        .raw(
            b'0',
            "data/pg",
            "",
            0o4750,
            (999, 70),
            1_700_000_000,
            b"bytes",
        )
        .raw(b'2', "data/out", "/../../etc", 0o777, (5, 6), 9, b"");
    let (file, contents) = converted("kept", tar);
    contents.unwrap();
    let read = entries(&file);
    let pg = &read[1];
    assert_eq!(
        (pg.name.as_slice(), pg.data.as_slice()),
        (&b"data/pg"[..], &b"bytes"[..])
    );
    assert_eq!(pg.mode & MODE_BITS, 0o4750);
    assert_eq!((pg.uid, pg.gid, pg.mtime), (999, 70, 1_700_000_000));
    let link = &read[2];
    assert_eq!(
        link.data, b"/../../etc",
        "only text, and nothing follows it"
    );
    assert_eq!((link.mode, link.uid, link.gid), (S_IFLNK | 0o777, 5, 6));
}

#[test]
fn a_file_with_several_names_is_there_once_and_counted_once() {
    let tar = TestTar::new()
        .dir("bin")
        .file("bin/a", &[1; 5000])
        .hard_link("bin/b", "bin/a")
        .hard_link("bin/c", "bin/b");
    let path = std::env::temp_dir().join(format!("hs-export-names-{}", std::process::id()));
    let file = Scratch(path);
    let mut room = Room::default();
    let out = File::create_new(&file.0).unwrap();
    let contents = convert(&tar.end()[..], &out, 0, "", &mut room).unwrap();
    let read = entries(&file);
    let seen: Vec<_> = read[1..]
        .iter()
        .map(|e| (e.inode, e.links, e.data.len()))
        .collect();
    assert_eq!(seen, [(2, 3, 5000), (2, 3, 0), (2, 3, 0)]);
    let count = room.count();
    assert_eq!((count.bytes, count.entries), (8192, 4));
    assert_eq!(contents.below("/bin").1, 3);
}

#[test]
fn another_name_of_a_symbolic_link_is_the_same_link() {
    let tar = TestTar::new().symlink("a", "x").hard_link("b", "a");
    let (file, contents) = converted("linklink", tar);
    contents.unwrap();
    assert_eq!(entries(&file)[1].data, b"x");
}

#[test]
fn what_docker_create_adds_is_left_out_or_gets_the_time_of_the_image() {
    let tar = TestTar::new()
        .file(".dockerenv", b"")
        .dir("etc")
        .file("etc/hosts", b"")
        .file("etc/other", b"")
        .dir("app")
        .file("app/.dockerenv", b"");
    let (file, contents) = converted("docker", tar);
    contents.unwrap();
    let times: Vec<_> = entries(&file)
        .iter()
        .map(|e| (String::from_utf8(e.name.clone()).unwrap(), e.mtime))
        .collect();
    let time = |name: &str, at| (name.to_string(), at);
    assert_eq!(
        times,
        [
            time("etc", 77),
            time("etc/hosts", 77),
            time("etc/other", 1000),
            time("app", 1000),
            time("app/.dockerenv", 1000)
        ]
    );
}

#[test]
fn devices_and_capabilities_are_named() {
    let tar = TestTar::new()
        .dir("dev")
        .raw(b'3', "dev/nu\u{1b}ll", "", 0o666, (0, 0), 0, b"")
        .raw(b'6', "fifo", "", 0o666, (0, 0), 0, b"")
        .hard_link("fifo2", "fifo")
        .capability()
        .file("ping", b"x");
    let (file, contents) = converted("special", tar);
    let contents = contents.unwrap();
    assert_eq!(contents.left_out, ["dev/nu\\u{1b}ll", "fifo", "fifo2"]);
    assert_eq!(contents.capabilities, ["ping"]);
    assert_eq!(entries(&file).len(), 2, "the folder and the file");
}

#[test]
fn a_folder_that_was_not_named_is_made() {
    let (file, contents) = converted("folders", TestTar::new().file("a/b/c", b""));
    contents.unwrap();
    let names: Vec<_> = entries(&file).into_iter().map(|e| e.name).collect();
    assert_eq!(names, [b"a".to_vec(), b"a/b".to_vec(), b"a/b/c".to_vec()]);
}

#[test]
fn an_image_that_could_mislead_what_unpacks_it_is_refused() {
    let new = TestTar::new;
    for (name, tar, why) in [
        (
            "through",
            new().symlink("a", "/etc").file("a/passwd", b""),
            "not a folder",
        ),
        ("twice", new().file("a", b"").symlink("a", "b"), "two files"),
        ("trailer", new().file("TRAILER!!!", b""), "ends an archive"),
        ("nowhere", new().hard_link("a", "b"), "not there"),
        ("itself", new().hard_link("a", "a"), "not there"),
        ("folder", new().dir("d").hard_link("a", "d"), "not there"),
        ("up", new().file("../a", b""), "plain path"),
        ("linkup", new().hard_link("a", "../b"), "plain path"),
    ] {
        let said = refused(name, tar);
        assert!(said.contains(why), "{name}: {said}");
    }
}

#[test]
fn a_text_file_is_read_back_from_the_archive() {
    let tar = TestTar::new()
        .dir("etc")
        .file("etc/passwd", b"root:x:0:0::/root:/bin/sh\n")
        .hard_link("etc/passwd2", "etc/passwd")
        .symlink("etc/group", "passwd")
        .file("etc/big", &vec![b'x'; 1024 * 1024 + 1]);
    let (file, contents) = converted("text", tar);
    let contents = contents.unwrap();
    let text = |name: &str| contents.text(&file.0, name).unwrap();
    let passwd = Text::Here("root:x:0:0::/root:/bin/sh\n".into());
    assert_eq!(text("etc/passwd"), passwd);
    assert_eq!(text("etc/passwd2"), passwd);
    assert_eq!(text("etc/shadow"), Text::Missing);
    for other in ["etc/group", "etc", "etc/big"] {
        assert_eq!(text(other), Text::Other, "{other}");
    }
}

#[test]
fn a_tar_that_is_cut_short_is_an_error() {
    let mut tar = TestTar::new().file("a", &[1; 3000]).end();
    tar.truncate(2000);
    let path = std::env::temp_dir().join(format!("hs-export-cut-{}", std::process::id()));
    let file = Scratch(path);
    let out = File::create_new(&file.0).unwrap();
    assert!(convert(&tar[..], &out, 0, "", &mut Room::default()).is_err());
}

#[test]
fn the_folder_an_image_starts_in_is_made_with_the_time_of_the_image() {
    let (file, contents) = converted_from("start", TestTar::new().dir("srv"), "/srv/app");
    contents.unwrap();
    let read = entries(&file);
    let seen: Vec<_> = read.iter().map(|e| (e.name.as_slice(), e.mtime)).collect();
    assert_eq!(seen, [(&b"srv"[..], 1000), (b"srv/app", 77)]);
    assert_eq!(read[1].mode, S_IFDIR | 0o755);
    let (file, contents) = converted_from(
        "start-link",
        TestTar::new().symlink("srv", "opt"),
        "/srv/app",
    );
    contents.unwrap();
    assert_eq!(entries(&file).len(), 1);
}
