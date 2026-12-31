use super::*;
use crate::cpio::read::What;
use crate::cpio::{Writer, S_IFDIR, S_IFREG};
use crate::manifest::ServiceImage;
use serde_json::Value;

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn archive(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    for (name, mode, data) in entries {
        writer.entry(name.as_bytes(), *mode, data).unwrap();
    }
    writer.finish().unwrap()
}

const PLAN: &str = "hs-plan 1\nnetwork 0 default\n\
    service 0 db service\nimage 0\narg /db\ncwd /\nuser 0 0\nhostname db\nnet 0 db\nbind 0 /conf ro\n\
    service 1 check test\nimage 0\narg /check\ncwd /\nuser 0 0\nhostname check\nnet 0 check\nfile 0 /pw 0444 0 0\nafter 0 started\nend\n";

/// The parts of a pack, so that a test can change one.
struct Parts {
    members: Vec<(String, Vec<u8>)>,
    manifest: Value,
}

fn parts() -> Parts {
    let image = archive(&[
        ("bin", S_IFDIR | 0o755, b""),
        ("bin/db", S_IFREG | 0o755, b"ELF"),
    ]);
    let bind = archive(&[
        ("data", S_IFDIR | 0o755, b""),
        ("data/a", S_IFREG | 0o644, b"x"),
    ]);
    let image_name = image_member(&sha256(&image));
    let mut parts = Parts {
        members: vec![
            ("plan.txt".into(), PLAN.into()),
            (image_name.clone(), image),
            ("binds/0.cpio".into(), bind),
            ("files/0".into(), b"secret".to_vec()),
        ],
        manifest: Value::Null,
    };
    let service = |name: &str| ServiceImage {
        service: name.into(),
        image: "app:1".into(),
        member: image_name.clone(),
    };
    let manifest = Manifest {
        members: Vec::new(),
        notices: vec!["a notice".into()],
        services: vec![service("db"), service("check")],
        test: "check".into(),
    };
    parts.manifest = serde_json::from_str(&manifest.to_json()).unwrap();
    parts.list();
    parts
}

impl Parts {
    /// Writes the members into the manifest as they are now.
    fn list(&mut self) {
        let members = self.members.iter();
        let listed = members.map(|(name, bytes)| {
            serde_json::json!({"name": name, "size": bytes.len(), "sha256": sha256(bytes)})
        });
        self.manifest["members"] = listed.collect();
    }

    fn pack(&self) -> Vec<u8> {
        let mut writer = tar::Writer::new(Vec::new());
        let manifest = self.manifest.to_string();
        let first = ("manifest.json".to_string(), manifest.into_bytes());
        for (name, bytes) in std::iter::once(&first).chain(&self.members) {
            writer
                .file(name, bytes.len() as u64, &mut &bytes[..])
                .unwrap();
        }
        writer.finish().unwrap()
    }
}

#[derive(Default)]
struct Seen(Vec<String>);

impl Visit for Seen {
    fn plan(&mut self, manifest: &Manifest, plan: &Plan, text: &str) -> Result<(), String> {
        assert_eq!(text, PLAN);
        self.0
            .push(format!("plan {} {}", manifest.test, plan.services.len()));
        Ok(())
    }

    fn entry(&mut self, tree: Tree, head: &Head, data: &mut dyn Read) -> Result<(), String> {
        let mut bytes = String::new();
        data.read_to_string(&mut bytes).unwrap();
        let name = String::from_utf8_lossy(&head.name);
        let kind = matches!(head.what, What::Dir);
        self.0.push(format!("{tree:?} {name} {kind} {bytes}"));
        Ok(())
    }

    fn file(&mut self, index: usize, bytes: &[u8]) -> Result<(), String> {
        self.0.push(format!("file {index} {}", bytes.len()));
        Ok(())
    }
}

fn read_all(pack: &[u8]) -> Result<Vec<String>, String> {
    let mut seen = Seen::default();
    read(pack, &mut seen).map(|_| seen.0)
}

fn refused(change: impl FnOnce(&mut Parts)) -> String {
    let mut parts = parts();
    change(&mut parts);
    read_all(&parts.pack()).unwrap_err()
}

#[test]
fn everything_in_a_pack_is_handed_on_in_order() {
    let seen = read_all(&parts().pack()).unwrap();
    assert_eq!(
        seen,
        [
            "plan check 2",
            "Image(0) bin true ",
            "Image(0) bin/db false ELF",
            "Bind(0) data true ",
            "Bind(0) data/a false x",
            "file 0 6"
        ]
    );
}

#[test]
fn an_unknown_version_field_or_member_is_refused() {
    assert!(refused(|p| p.manifest["version"] = 2.into()).contains("another version"));
    assert!(refused(|p| p.manifest["format"] = "x".into()).contains("not a pack"));
    let unknown = "does not know";
    assert!(refused(|p| p.manifest["more"] = 1.into()).contains(unknown));
    assert!(refused(|p| p.manifest["faults"] = 1.into()).contains(unknown));
    assert!(refused(|p| p.manifest["members"][0]["more"] = 1.into()).contains(unknown));
    let named = |name: &'static str| {
        refused(move |p| {
            p.members.push((name.into(), b"".to_vec()));
            p.list();
        })
    };
    for name in ["files/2", "more", "binds/1.cpio"] {
        assert!(named(name).contains(unknown), "{name}");
    }
    let unlisted = refused(|p| p.members.push(("files/1".into(), b"".to_vec())));
    assert!(unlisted.contains("does not name"), "{unlisted}");
}

#[test]
fn a_member_that_is_not_what_the_manifest_says_is_refused() {
    for place in 0..4 {
        let said = refused(|p| {
            let bytes = &mut p.members[place].1;
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        });
        assert!(!said.is_empty(), "{place}");
    }
    let said = refused(|p| p.members[3].1 = b"secreT".to_vec());
    assert!(said.contains("files/0 in it is not what"), "{said}");
    assert!(refused(|p| p.members.swap(2, 3)).contains("not where it should be"));
    assert!(refused(|p| drop(p.members.pop())).contains("not where it should be"));
}

#[test]
fn a_plan_that_does_not_fit_the_rest_is_refused() {
    let with_plan = |from: &str, to: &str| {
        let text = PLAN.replace(from, to);
        assert_ne!(text, PLAN, "{from}");
        refused(move |p| {
            p.members[0].1 = text.into_bytes();
            p.list();
        })
    };
    let differs = "do not say the same";
    assert!(with_plan("bind 0", "bind 1").contains(differs));
    assert!(with_plan("file 0", "file 1").contains(differs));
    assert!(with_plan("check test\nimage 0", "check test\nimage 1").contains(differs));
    assert!(with_plan("0 db service", "0 dc service").contains(differs));
    assert!(with_plan("after 0 started", "after 0 healthy").contains("cannot come"));
    assert!(with_plan("after 0", "after 1").contains("cannot come"));
    assert!(with_plan("net 0 check", "net 1 check").contains("network"));
    assert!(with_plan("check test", "check service").contains("one test"));
    assert!(with_plan("end\n", "end\nend\n").contains("not as this version writes"));
    assert!(with_plan(
        "cwd /\nuser 0 0\nhostname db",
        "user 0 0\ncwd /\nhostname db"
    )
    .contains("not as this version writes"));
    assert!(with_plan("hs-plan 1", "hs-plan 2").contains("version"));
}

#[test]
fn a_bind_holds_one_thing_with_the_agreed_name() {
    let bind = |entries: &[(&str, u32, &[u8])]| {
        let bytes = archive(entries);
        refused(move |p| {
            p.members[2].1 = bytes;
            p.list();
        })
    };
    let dir = S_IFDIR | 0o755;
    assert!(bind(&[]).contains("missing"));
    assert!(bind(&[("other", dir, b"")]).contains("not in its place"));
    assert!(bind(&[("data", dir, b""), ("other", dir, b"")]).contains("not in its place"));
}

#[test]
fn a_pack_cut_short_anywhere_is_refused() {
    let whole = parts().pack();
    // The archive ends with a second empty block that says nothing.
    for end in (0..=whole.len() - 1024).step_by(37) {
        assert!(read_all(&whole[..end]).is_err(), "{end}");
    }
}

#[test]
fn the_hash_is_that_of_the_whole_file_and_nothing_follows_the_end() {
    let mut pack = parts().pack();
    let hash = |pack: &[u8]| read(pack, &mut Seen::default());
    assert_eq!(hash(&pack), Ok(sha256(&pack)));
    pack.extend_from_slice(&[0; 512]);
    assert_eq!(hash(&pack), Ok(sha256(&pack)));
    pack.push(1);
    assert!(hash(&pack).unwrap_err().contains("after its end"));
}

struct Nothing;

impl Visit for Nothing {
    fn plan(&mut self, _: &Manifest, _: &Plan, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn entry(&mut self, _: Tree, _: &Head, _: &mut dyn Read) -> Result<(), String> {
        Ok(())
    }
    fn file(&mut self, _: usize, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn an_error_has_no_control_characters_of_the_pack_and_is_short() {
    const ESCAPES: &str = "\u{1b}]0;owned\u{7}\u{1b}[2J";
    let mut p = parts();
    p.manifest["members"][1]["sha256"] = ESCAPES.into();
    p.manifest["members"][1]["name"] = image_member(ESCAPES).into();
    for service in 0..2 {
        p.manifest["services"][service]["member"] = image_member(ESCAPES).into();
    }
    let named = |name: &str| {
        let plan = PLAN.replace("service 0 db service", &format!("service 0 {name} service"));
        Plan::parse(&plan).unwrap_err()
    };
    for said in [
        read(&p.pack()[..], &mut Nothing).unwrap_err(),
        named("%1B%5D0%3Bowned%07%1B%5B2J"),
        named(&"a".repeat(900_000)),
    ] {
        assert!(
            !said.contains(char::is_control) && said.len() < 300,
            "{}",
            said.len()
        );
    }
    assert!(named("%1B").starts_with("service 0: "));
}

#[test]
fn what_no_service_uses_is_refused() {
    let extra = archive(&[("unused", S_IFREG | 0o644, b"x")]);
    let bind = archive(&[("data", S_IFREG | 0o644, b"x")]);
    for (place, name, bytes) in [
        (2, image_member(&sha256(&extra)), extra),
        (3, bind_member(1), bind),
        (4, file_member(1), b"x".to_vec()),
    ] {
        let mut p = parts();
        p.members.insert(place, (name.clone(), bytes));
        p.list();
        let said = read(&p.pack()[..], &mut Nothing).unwrap_err();
        assert!(said.contains("no service uses"), "{name}: {said}");
    }
}

#[test]
fn the_plan_alone_is_read_without_the_files_after_it() {
    let parts = parts();
    let whole = parts.pack();
    let padded = |bytes: usize| 512 + bytes.next_multiple_of(512);
    let head = padded(parts.manifest.to_string().len()) + padded(PLAN.len());
    let plan = read_plan(&whole[..head]).unwrap();
    assert_eq!(plan.to_text().unwrap(), PLAN);

    let mut changed = whole.clone();
    let at = head - 512 + PLAN.len() % 512 - 1;
    changed[at] ^= 1;
    assert!(read_plan(&changed[..]).is_err());
    assert!(read_plan(&b"not a pack"[..]).is_err());
}

#[test]
fn a_plan_that_is_too_long_is_refused_before_it_is_read() {
    struct Counted<'a>(&'a [u8], usize);
    impl Read for Counted<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let got = self.0.read(buffer)?;
            self.1 += got;
            Ok(got)
        }
    }
    let mut parts = parts();
    parts.members[0].1 = vec![b' '; 3 * MAX_PLAN_BYTES];
    parts.list();
    let whole = parts.pack();
    let mut source = Counted(&whole, 0);
    let said = read_plan(&mut source).unwrap_err();
    assert!(said.contains("plan.txt in it is too long"), "{said}");
    assert!(source.1 < 64 * 1024, "{} bytes were read", source.1);
    assert!(read_all(&whole).unwrap_err().contains("too long"));
}
