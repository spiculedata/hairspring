use super::*;
use crate::cpio::{Entry, S_IFLNK, S_IFMT};
use crate::image::plain_archive_entries;
use crate::test_pack::{TestFile, TestPack};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let name = format!("hs-dhyve-compose-{name}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base"), b"base image").unwrap();
    dir
}

/// A pack with two images, a mounted folder, a mounted file, a secret and a volume that has files in its image.
fn sample() -> TestPack {
    let volume = |s: &mut hairspring_pack::plan::Service| {
        s.volumes = vec![hairspring_pack::plan::Mount {
            index: 0,
            path: "/data".into(),
            read_only: false,
        }];
    };
    TestPack::shop()
        .with_image(vec![
            TestFile::dir("data"),
            TestFile::file("data/start", &[7; 5000]).owned_by(70, 71),
            TestFile::linked("data/one", b"shared", 1),
            TestFile::linked("data/two", b"", 1),
            TestFile::symlink("data/link", "../etc"),
        ])
        .with_image(vec![
            TestFile::linked("a", b"x", 1),
            TestFile::linked("b", b"", 1),
        ])
        .with_bind(vec![
            TestFile::dir("data"),
            TestFile::file("data/conf", b"c"),
        ])
        .with_bind(vec![TestFile::file("data", b"one file")])
        .with_secret(b"s3cret")
        .change_service(0, volume)
        .change_service(1, |web| {
            let bind = |index: usize| hairspring_pack::plan::Mount {
                index,
                path: format!("/bind{index}"),
                read_only: true,
            };
            web.image = 1;
            web.binds = vec![bind(0), bind(1)];
            web.files = vec![hairspring_pack::plan::File {
                index: 0,
                path: "/run/secrets/pw".into(),
                mode: 0o444,
                uid: 0,
                gid: 0,
            }];
        })
}

fn build(name: &str, pack: &TestPack) -> (PathBuf, Vec<Entry>) {
    let dir = scratch(name);
    std::fs::write(dir.join("p.hspack"), pack.bytes()).unwrap();
    let mut checked = check(&dir.join("p.hspack")).unwrap();
    let image = dir.join("img/image");
    checked.build_image(&dir.join("base"), &image, 256).unwrap();
    let entries = plain_archive_entries(&std::fs::read(&image).unwrap()).unwrap();
    (dir, entries)
}

fn names(entries: &[Entry]) -> Vec<String> {
    let text = |e: &Entry| String::from_utf8(e.name.clone()).unwrap();
    entries.iter().map(text).collect()
}

#[test]
fn the_archive_has_the_plan_and_every_tree_at_the_agreed_places() {
    let pack = sample();
    let (_dir, entries) = build("layout", &pack);
    assert_eq!(
        names(&entries),
        [
            "hs",
            "hs/plan.txt",
            "hs/ready",
            "hs/tree",
            "hs/root",
            "hs/root/images",
            "hs/root/images/0",
            "hs/root/images/1",
            "hs/root/images/0/data",
            "hs/root/images/0/data/start",
            "hs/root/images/0/data/one",
            "hs/root/images/0/data/two",
            "hs/root/images/0/data/link",
            "hs/root/images/1/a",
            "hs/root/images/1/b",
            "hs/root/binds",
            "hs/root/binds/0",
            "hs/root/binds/0/conf",
            "hs/root/binds/1",
            "hs/root/files",
            "hs/root/files/0",
        ]
    );
    assert_eq!(entries[1].data, pack.plan_text().into_bytes());
    assert_eq!(entries[2].data, b"compose\n");
    assert_eq!(entries[1].mode & 0o777, 0o600);
    assert_eq!(entries[20].data, b"s3cret");
    let start = &entries[9];
    assert_eq!((start.uid, start.gid, start.data.len()), (70, 71, 5000));
}

#[test]
fn hard_links_stay_together_and_files_of_two_images_are_never_one() {
    let (_dir, entries) = build("links", &sample());
    let of = |name: &str| {
        let is_it = |e: &&Entry| e.name == format!("hs/root/images/{name}").into_bytes();
        entries.iter().find(is_it).unwrap()
    };
    let (one, two) = (of("0/data/one"), of("0/data/two"));
    assert_eq!((one.inode, one.links), (two.inode, 2));
    assert_eq!((one.data.as_slice(), two.data.len()), (&b"shared"[..], 0));
    assert_eq!(of("1/a").inode, of("1/b").inode);
    assert_ne!(of("1/a").inode, one.inode);
}

/// As the guest counts: every entry below `hs/root`, whole pages for a file once for all its names, a page for a link.
#[test]
fn the_totals_are_what_the_guest_counts() {
    let (_dir, entries) = build("totals", &sample());
    let below: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.name.starts_with(b"hs/root/"))
        .collect();
    let bytes: usize = below
        .iter()
        .map(|e| match e.mode & S_IFMT {
            S_IFREG => e.data.len().div_ceil(4096) * 4096,
            S_IFLNK => 4096,
            _ => 0,
        })
        .sum();
    let expected = format!("entries={} bytes={bytes}\n", below.len());
    assert_eq!(String::from_utf8_lossy(&entries[3].data), expected);
}

#[test]
fn what_a_volume_starts_with_counts_as_well() {
    let dir = scratch("volumes");
    std::fs::write(dir.join("p"), sample().bytes()).unwrap();
    let pack = check(&dir.join("p")).unwrap();
    // `start` has two pages, the linked file one and the symbolic link one; five names, less the folder itself.
    assert_eq!(
        pack.volumes,
        Totals {
            entries: 4,
            bytes: 4 * 4096
        }
    );
    let load = pack.load(0);
    assert_eq!(load.tree_bytes, pack.tree.bytes + 4 * 4096);
}

#[test]
fn a_memory_that_is_too_small_is_refused_with_one_that_would_do() {
    let dir = scratch("memory");
    let big = vec![TestFile::file("big", &vec![0; 100 << 20])];
    std::fs::write(dir.join("p"), TestPack::shop().with_image(big).bytes()).unwrap();
    let mut pack = check(&dir.join("p")).unwrap();
    let image = dir.join("image");
    let said = pack.build_image(&dir.join("base"), &image, 256);
    let said = said.unwrap_err().to_string();
    assert!(
        said.starts_with("`memory_mib` = 256 is too small: the services' files take 100 MiB"),
        "{said}"
    );
    assert!(
        said.contains("`memory_mib` = 320 may hold them, and leave about"),
        "{said}"
    );
    assert!(
        !image.exists() && said.contains("takes 100 MiB more"),
        "{said}"
    );
    let worst = pack.check_memory(256, 101 << 20).unwrap_err().to_string();
    assert!(
        worst.contains("takes 101 MiB more") && worst.contains("would hold them"),
        "{worst}"
    );
}

#[test]
fn names_that_make_the_archive_too_large_are_found_once_it_is_written() {
    let dir = scratch("names");
    let mut files = vec![TestFile::file("big", &vec![0; 65 << 20])];
    let mut folder = String::new();
    for _ in 0..15 {
        folder.push_str(&"d".repeat(250));
        files.push(TestFile::dir(&folder));
        folder.push('/');
    }
    let long = "f".repeat(200);
    files.extend((0..5000).map(|n| TestFile::file(&format!("{folder}{long}{n}"), b"")));
    std::fs::write(dir.join("p"), TestPack::shop().with_image(files).bytes()).unwrap();
    let mut pack = check(&dir.join("p")).unwrap();
    let image = dir.join("image");
    pack.check_memory(256, pack.content).unwrap();
    let said = pack.build_image(&dir.join("base"), &image, 256);
    let said = said.unwrap_err().to_string();
    assert!(
        said.contains("`memory_mib` = 256 is too small") && said.contains("would hold them"),
        "{said}"
    );
    assert!(!image.exists(), "a refused image is removed");
}

#[test]
fn a_pack_that_is_not_whole_or_changes_leaves_no_image() {
    let dir = scratch("changes");
    let (path, image) = (dir.join("p"), dir.join("image"));
    std::fs::write(&path, sample().bytes()).unwrap();
    let mut pack = check(&path).unwrap();
    // The same file with another secret, and a manifest that agrees with it.
    let other = TestPack::shop().with_image(vec![TestFile::file("f", b"x")]);
    std::fs::write(&path, other.bytes()).unwrap();
    assert!(pack.build_image(&dir.join("base"), &image, 256).is_err());
    assert!(!image.exists());
    let mut bytes = sample().bytes();
    let last = bytes.len() - 1024 - 510;
    bytes[last] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    let said = check(&path).err().unwrap().to_string();
    assert!(
        said.contains("cannot be used") && said.contains("No service was started"),
        "{said}"
    );
    for bad in [dir.join("none"), dir.clone()] {
        assert!(check(&bad).is_err());
    }
}

#[test]
fn a_pack_with_very_many_images_or_files_is_refused_before_it_is_read_through() {
    let mut many = TestPack::shop();
    for n in 0..500 {
        many = many.with_image(vec![TestFile::dir(&format!("d{n}"))]);
    }
    let files = (0..180_000).map(|n| TestFile::file(&format!("f{n}"), b""));
    for (what, pack, says) in [
        ("images", many, "that no service uses"),
        (
            "files",
            TestPack::shop().with_image(files.collect()),
            "more than 180000 files",
        ),
    ] {
        let path = std::env::temp_dir().join(format!("hs-many-{what}-{}", std::process::id()));
        std::fs::write(&path, pack.bytes()).unwrap();
        let said = check(&path).err().unwrap().to_string();
        let _ = std::fs::remove_file(&path);
        assert!(said.contains(says), "{said}");
    }
}
