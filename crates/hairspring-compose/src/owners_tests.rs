use super::*;
use crate::folder;
use crate::room::Room;
use crate::work::Work;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::AtomicBool;

/// Services with a name, a user, and whether they mount the folder `rw` or `ro`; the last one is the test.
fn plan(services: &[(&str, u32, &str)]) -> Plan {
    let mut text = "hs-plan 1\nnetwork 0 default\n".to_string();
    for (n, (name, uid, access)) in services.iter().enumerate() {
        let role = if n + 1 == services.len() {
            "test"
        } else {
            "service"
        };
        let gid = uid + 1;
        text += &format!(
            "service {n} {name} {role}\nimage 0\narg run\ncwd /\nuser {uid} {gid}\nhostname {name}\nbind 0 /data {access}\n"
        );
    }
    Plan::parse(&(text + "end\n")).unwrap()
}

/// Who owns the files afterwards, and the notices, when `me` packs a folder with one file.
fn given(
    services: &[(&str, u32, &str)],
    me: impl Fn(u32) -> u32,
) -> (Vec<(u32, u32)>, Vec<String>) {
    let work = Work::new(&std::env::temp_dir()).unwrap();
    let dir = work.path("data");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a"), "x").unwrap();
    let mine = dir.metadata().unwrap().uid();
    let mut room = Room::default();
    let mut listings = [folder::list(&dir, &mut room, &AtomicBool::new(false)).unwrap()];
    let binds = [Bind::Path(dir)];
    let notices = give_to_services(
        &plan(services),
        &binds,
        &mut listings,
        me(mine),
        &work.path(""),
    );
    (listings[0].owners(), notices)
}

#[test]
fn files_of_the_user_go_to_the_first_service_that_can_write_them() {
    let (owners, notices) = given(&[("db", 999, "rw")], |me| me);
    assert_eq!((owners, notices.len()), (vec![(999, 1000); 2], 0));

    let three = [("reader", 5, "ro"), ("root", 0, "ro"), ("writer", 7, "rw")];
    let (owners, notices) = given(&three, |me| me);
    assert_eq!(owners, [(7, 8); 2]);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with(
            "service reader: runs as user 5, but the files in ./data belong to user 7 here, for service writer."
        ),
        "{notices:?}"
    );

    let (owners, notices) = given(&[("a", 5, "ro"), ("b", 5, "ro")], |me| me);
    assert_eq!((owners, notices.len()), (vec![(5, 6); 2], 0));
}

#[test]
fn files_of_another_user_keep_their_owner() {
    let (owners, _) = given(&[("db", 999, "rw")], |me| me + 1);
    assert!(!owners.contains(&(999, 1000)), "{owners:?}");
}

#[test]
fn a_folder_that_docker_would_make_goes_to_its_service_too() {
    let mut listings = [folder::empty(&mut Room::default()).unwrap()];
    let plan = plan(&[("db", 999, "rw")]);
    let binds = [Bind::Missing("/p/data".into())];
    give_to_services(&plan, &binds, &mut listings, 501, Path::new("/p"));
    assert_eq!(listings[0].owners(), [(999, 1000)]);
}
