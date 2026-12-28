//! The image built from a user's tree: what a container-shaped root becomes, and what is refused.
use hairspring_dhyve::cpio::{first_archive, read_entries, Entry, S_IFLNK};
use hairspring_dhyve::image::build_image;
use hairspring_dhyve::rootwalk::{walk, TreeError};
use hairspring_dhyve::userdata::user_files;
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/hsfk-img-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("root")).unwrap();
    std::fs::write(dir.join("base"), b"base-image-bytes").unwrap();
    dir
}

fn build(dir: &Path, target: &str) -> Vec<u8> {
    let tree = walk(&dir.join("root")).unwrap();
    let files = user_files(&["/bin/app".to_string()], &BTreeMap::new(), None).unwrap();
    let out = dir.join(target);
    build_image(&dir.join("base"), &out, &files, &tree).unwrap();
    std::fs::read(out).unwrap()
}

fn entries(image: &[u8]) -> Vec<Entry> {
    read_entries(&image[first_archive(image).unwrap()..]).unwrap()
}

fn find<'a>(all: &'a [Entry], name: &str) -> &'a Entry {
    all.iter()
        .find(|e| e.name == name.as_bytes())
        .unwrap_or_else(|| panic!("no entry {name}"))
}

#[test]
fn a_usr_merged_root_keeps_its_absolute_and_relative_links_verbatim() {
    let dir = scratch("usrmerge");
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("usr/bin")).unwrap();
    std::fs::create_dir_all(root.join("usr/lib")).unwrap();
    std::fs::write(root.join("usr/bin/sh"), b"#!sh").unwrap();
    std::os::unix::fs::symlink("usr/bin", root.join("bin")).unwrap();
    std::os::unix::fs::symlink("/usr/lib", root.join("lib")).unwrap();
    std::os::unix::fs::symlink("../../etc/alternatives/x", root.join("usr/bin/x")).unwrap();
    let all = entries(&build(&dir, "out"));
    for (name, target) in [
        ("hs/root/bin", "usr/bin"),
        ("hs/root/lib", "/usr/lib"),
        ("hs/root/usr/bin/x", "../../etc/alternatives/x"),
    ] {
        let e = find(&all, name);
        assert_eq!(e.mode & 0o170_000, S_IFLNK, "{name}");
        assert_eq!(e.data, target.as_bytes(), "{name}");
    }
    assert_eq!(find(&all, "hs/root/usr/bin/sh").data, b"#!sh");
    assert!(
        !all.iter().any(|e| e.name.starts_with(b"hs/root/bin/")),
        "a link to a directory is not walked into"
    );
}

#[test]
fn the_users_init_and_shell_are_kept_and_cannot_collide_with_the_base() {
    let dir = scratch("collide");
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("init"), b"user init").unwrap();
    std::fs::write(root.join("bin/sh"), b"user sh").unwrap();
    std::fs::write(root.join("bin/mount"), b"user mount").unwrap();
    let all = entries(&build(&dir, "out"));
    assert_eq!(find(&all, "hs/root/init").data, b"user init");
    assert_eq!(find(&all, "hs/root/bin/sh").data, b"user sh");
    assert_eq!(find(&all, "hs/root/bin/mount").data, b"user mount");
    assert!(
        all.iter().all(|e| e.name.starts_with(b"hs")),
        "nothing outside hs/: the base image's own /init and /bin/sh are untouched"
    );
}

#[test]
fn a_file_called_trailer_does_not_end_the_archive() {
    let dir = scratch("trailer");
    let root = dir.join("root");
    std::fs::write(root.join("TRAILER!!!"), b"not the end").unwrap();
    std::fs::write(root.join("zzz"), b"after").unwrap();
    let all = entries(&build(&dir, "out"));
    assert_eq!(find(&all, "hs/root/TRAILER!!!").data, b"not the end");
    assert_eq!(find(&all, "hs/root/zzz").data, b"after");
}

extern "C" {
    fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
}

#[test]
fn a_fifo_in_the_tree_is_refused_by_its_escaped_name_and_no_image_is_made() {
    let dir = scratch("fifo");
    let path = dir.join("root/we\u{1b}ird");
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
    assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o600) }, 0);
    let err = walk(&dir.join("root")).unwrap_err();
    assert_eq!(err, TreeError::Special("we\\x1bird".to_string()));
    assert!(!err.to_string().contains('\u{1b}'));
    assert!(!dir.join("out").exists());
}

#[test]
fn two_builds_of_the_same_tree_are_byte_for_byte_equal() {
    let dir = scratch("twice");
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    std::fs::write(root.join("a/b/f"), b"data").unwrap();
    std::fs::write(root.join("z"), b"last").unwrap();
    std::os::unix::fs::symlink("a", root.join("l")).unwrap();
    assert_eq!(build(&dir, "one"), build(&dir, "two"));
}

#[test]
fn a_build_refused_for_a_mount_point_that_is_a_file_names_it() {
    let dir = scratch("mountpoint");
    std::fs::write(dir.join("root/proc"), b"x").unwrap();
    assert_eq!(
        walk(&dir.join("root")).unwrap_err(),
        TreeError::MountPoint("proc".into())
    );
}
