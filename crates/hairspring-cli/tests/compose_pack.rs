//! `hairspring compose pack`, against a stand-in for `docker` that notes what it is asked and keeps one container.
#![cfg(all(unix, feature = "compose"))]
#[path = "../../hairspring-compose/src/test_tar.rs"]
#[allow(dead_code)]
mod test_tar;

use hairspring_pack::cpio;
use hairspring_pack::tar::Reader;
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use test_tar::TestTar;

/// `state` is there while the container is. Files in the folder change what the stand-in does; see each test.
const DOCKER: &str = r#"#!/bin/sh
cd 'DIR'
printf '%s ' "$@" >> asked; echo >> asked
fail() { echo "$1" >&2; exit 1; }
case "$1 $2" in
"compose "*)
    case "$*" in *--file=-*) /bin/cat answer; exit 0;; esac
    /bin/cat project;;
"image inspect")
    [ -f no-engine ] && fail 'Cannot connect to the Docker daemon at unix:///x. Is the docker daemon running?'
    [ -f old-docker ] && case "$*" in *--platform*) fail 'unknown flag: --platform';; esac
    for a in "$@"; do last="$a"; done
    [ -f "image-$last" ] && { /bin/cat "image-$last"; exit 0; }
    [ -f image ] || fail 'Error response from daemon: No such image: hunter2'
    /bin/cat image;;
"container inspect")
    [ -f state ] || fail 'Error response from daemon: No such container: x'
    /bin/cat state;;
"create "*)
    for a in "$@"; do case "$a" in --label=*) mark="${a##*=}";; esac; ref="$last"; last="$a"; done
    echo "$ref" > ref
    [ -f other-mark ] && mark=somebody-else
    from=sha256:image; [ -f "image-$ref" ] && from="sha256:$ref"
    [ -f changed ] && from=sha256:other
    [ -f slow-create ] && { echo > creating; /bin/sleep 1; }
    printf '[{"Id": "c0ntainer", "Image": "%s", "Config": {"Labels": {"hairspring.compose.pack": "%s"}}}]' "$from" "$mark" > state
    [ -f bad-create ] && fail hunter2
    echo c0ntainer;;
"export "*)
    read -r ref < ref
    if [ -f "tar-$ref" ]; then /bin/cat "tar-$ref"; else /bin/cat tar; fi
    [ -f slow-export ] && { echo > exporting; /bin/sleep 60; }
    [ -f bad-export ] && fail hunter2
    exit 0;;
"rm "*)
    [ -f bad-rm ] && fail hunter2
    /bin/rm state;;
*) fail "not expected: $*";;
esac
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn one_service() -> Value {
    json!({"name": "p", "services": {"check": {"image": "app:1"}}})
}

impl Project {
    fn new(name: &str, project: &Value) -> Project {
        let dir = std::env::temp_dir().join(format!("hs-pack-cli-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap(); // fails if somebody else has made it
        let made = Project(dir.canonicalize().unwrap());
        let dir = &made.0;
        std::fs::create_dir(dir.join("bin")).unwrap();
        let docker = dir.join("bin/docker");
        std::fs::write(&docker, DOCKER.replace("DIR", dir.to_str().unwrap())).unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        made.write("compose.yaml", b"a: 1\n");
        made.write("project", project.to_string().as_bytes());
        made.image("amd64");
        let tar = TestTar::new()
            .dir("bin")
            .raw(b'0', "bin/app", "", 0o4755, (7, 8), 99, b"ELF")
            .hard_link("bin/app2", "bin/app")
            .dir("etc")
            .file("etc/passwd", b"app:x:7:8::/home/app:/bin/sh\n");
        made.write("tar", &tar.end());
        made
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(name), bytes).unwrap();
    }

    /// An image of its own for one name, which starts in `/srv`.
    fn image_called(&self, name: &str, tar: Option<TestTar>) {
        let image = json!([{"Id": format!("sha256:{name}"), "Os": "linux", "Architecture": "amd64",
            "Created": "2024-01-01T00:00:00Z", "Config": {"Cmd": [format!("/{name}")], "WorkingDir": "/srv"}}]);
        self.write(&format!("image-{name}"), image.to_string().as_bytes());
        if let Some(tar) = tar {
            self.write(&format!("tar-{name}"), &tar.end());
        }
    }

    /// Packs, which must work, and gives what was printed.
    fn packs(&self) -> String {
        let output = self.command().output().unwrap();
        let all = text(&output);
        assert_eq!(output.status.code(), Some(0), "{all}");
        all
    }

    fn plan(&self) -> Vec<String> {
        let plan = self.members().swap_remove(1).1;
        let plan = String::from_utf8(plan).unwrap();
        plan.lines().map(str::to_string).collect()
    }

    fn image(&self, processor: &str) {
        let image = json!([{"Id": "sha256:image", "Os": "linux", "Architecture": processor,
            "Created": "2024-01-01T00:00:00Z", "Config": {"Cmd": ["/bin/app"], "User": "app"}}]);
        self.write("image", image.to_string().as_bytes());
    }

    fn has(&self, name: &str) -> bool {
        self.0.join(name).symlink_metadata().is_ok()
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hairspring"));
        command
            .args(["compose", "pack", "compose.yaml"])
            .args(["--test", "check", "-o", "out.hspack"])
            .current_dir(&self.0)
            .env_remove("COMPOSE_PROFILES")
            .env("PATH", self.0.join("bin"));
        command
    }

    /// Packs, which must fail, and gives what was printed. Nothing may be left behind.
    fn fails(&self) -> String {
        let output = self.command().output().unwrap();
        let all = text(&output);
        assert_eq!(output.status.code(), Some(2), "{all}");
        assert!(!all.contains("hunter2"), "{all}");
        self.assert_nothing_is_left();
        all
    }

    fn assert_nothing_is_left(&self) {
        assert!(!self.has("out.hspack") && !self.has("state"));
        let names = std::fs::read_dir(&self.0).unwrap();
        let names: Vec<_> = names.map(|e| e.unwrap().file_name()).collect();
        let is_ours = |n: &std::ffi::OsString| n.to_str().unwrap().starts_with(".hairspring");
        assert!(!names.iter().any(is_ours), "{names:?}");
    }

    fn asked(&self) -> String {
        std::fs::read_to_string(self.0.join("asked")).unwrap()
    }

    /// The members of the pack.
    fn members(&self) -> Vec<(String, Vec<u8>)> {
        let mut reader = Reader::new(std::fs::File::open(self.0.join("out.hspack")).unwrap());
        let mut members = Vec::new();
        while let Some(entry) = reader.next_entry().unwrap() {
            let mut bytes = Vec::new();
            reader.by_ref().read_to_end(&mut bytes).unwrap();
            members.push((String::from_utf8(entry.name).unwrap(), bytes));
        }
        members
    }
}

fn text(output: &Output) -> String {
    let all = [output.stdout.clone(), output.stderr.clone()].concat();
    String::from_utf8(all).unwrap()
}

#[test]
fn a_project_is_packed_and_its_container_is_removed() {
    let mut project = one_service();
    project["services"]["check"]["environment"] = json!({"PW": "hunter2"});
    project["services"]["check"]["secrets"] = json!([{"source": "s"}, {"source": "v"}]);
    project["services"]["check"]["volumes"] = json!([]);
    let made = Project::new("whole", &project);
    made.write("pw", b"hunter2 in a file");
    project["secrets"] = json!({"s": {"file": made.0.join("pw")}, "v": {"environment": "V"}});
    made.write("project", project.to_string().as_bytes());
    // The first question about a variable is whether it is set, the second is its value: the stand-in says this to both.
    made.write(
        "answer",
        br#"{"services": {"ask": {"environment": {"v0": "set"}}}}"#,
    );
    let output = made.command().output().unwrap();
    let all = text(&output);
    assert_eq!(output.status.code(), Some(0), "{all}");
    assert!(!all.contains("hunter2"), "{all}");
    assert!(
        all.contains("packed 1 service, 1 image, 1 MiB of files. The largest: "),
        "{all}"
    );
    assert!(all.contains("`memory_mib` of at least 256"), "{all}");
    assert!(all.contains("Use test passwords only"), "{all}");
    let mode = made.0.join("out.hspack").metadata().unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);

    let members = made.members();
    let names: Vec<&str> = members.iter().map(|(name, _)| name.as_str()).collect();
    let image = names[2];
    assert_eq!(
        names,
        ["manifest.json", "plan.txt", image, "files/0", "files/1"]
    );
    let manifest: Value = serde_json::from_slice(&members[0].1).unwrap();
    assert_eq!(
        (&manifest["version"], &manifest["test"]),
        (&json!(1), &json!("check"))
    );
    for ((name, bytes), listed) in members[1..]
        .iter()
        .zip(manifest["members"].as_array().unwrap())
    {
        let sha256 = hairspring_core::point::encoding::sha256_hex(bytes);
        let wanted = json!({"name": name, "size": bytes.len(), "sha256": sha256});
        assert_eq!(*listed, wanted);
        assert!(!name.starts_with("images/") || *name == format!("images/{sha256}.cpio"));
    }
    let plan = std::str::from_utf8(&members[1].1).unwrap();
    for line in [
        "user 7 8",
        "env HOME=/home/app",
        "env PW=hunter2",
        "arg /bin/app",
    ] {
        assert!(plan.lines().any(|l| l == line), "{line}: {plan}");
    }
    let files = cpio::read_entries(&members[2].1).unwrap();
    let app = files.iter().find(|e| e.name == b"bin/app").unwrap();
    assert_eq!(
        (app.mode & 0o7777, app.uid, app.gid, app.mtime),
        (0o4755, 7, 8, 99)
    );
    assert_eq!(app.links, 2);
    assert_eq!(members[3].1, b"hunter2 in a file");

    assert!(!made.has("state"), "the container was removed");
    let asked = made.asked();
    assert!(asked.contains("rm --volumes -- c0ntainer"), "{asked}");
    assert!(asked.contains("create --pull=never --platform=linux/amd64 --network=none --workdir=/"));
    let first_words = asked.lines().filter_map(|l| l.split(' ').next());
    let known = ["compose", "image", "create", "container", "export", "rm"];
    assert!(
        first_words.into_iter().all(|w| known.contains(&w)),
        "{asked}"
    );
}

#[test]
fn a_file_that_is_there_is_never_written_over() {
    let made = Project::new("exists", &one_service());
    let there = made.0.join("out.hspack");
    made.write("out.hspack", b"mine");
    let run = || text(&made.command().output().unwrap());
    assert!(run().contains("out.hspack is there already"));
    assert_eq!(std::fs::read(&there).unwrap(), b"mine");
    std::fs::remove_file(&there).unwrap();
    std::os::unix::fs::symlink("nowhere", &there).unwrap();
    assert!(run().contains("out.hspack is there already"));
    assert!(!made.has("nowhere") && !made.asked().contains("create"));
}

#[test]
fn an_image_for_another_processor_or_none_is_named_with_the_command_that_gets_it() {
    let made = Project::new("processor", &one_service());
    made.image("arm64");
    let said = made.fails();
    assert!(said.contains(
        "service check: the image app:1 is for linux/arm64; Hairspring needs linux/amd64."
    ));
    assert!(
        said.contains("Run: docker pull --platform linux/amd64 app:1"),
        "{said}"
    );
    std::fs::remove_file(made.0.join("image")).unwrap();
    let said = made.fails();
    assert!(said.contains("app:1 is not on this computer"), "{said}");
    let built = json!({"name": "p", "services": {"check": {"build": {"context": "."}}}});
    made.write("project", built.to_string().as_bytes());
    let said = made.fails();
    assert!(said.contains("p-check is not on this computer"), "{said}");
    assert!(said.contains("docker compose build"), "{said}");
    assert!(!made.asked().contains("create"));
}

#[test]
fn an_older_docker_and_one_without_an_engine_are_understood() {
    let made = Project::new("old", &one_service());
    made.write("old-docker", b"");
    assert_eq!(made.command().output().unwrap().status.code(), Some(0));
    std::fs::remove_file(made.0.join("out.hspack")).unwrap();
    made.write("no-engine", b"");
    assert!(made.fails().contains("the Docker engine does not answer"));
}

#[test]
fn a_container_is_removed_when_its_files_cannot_be_read() {
    let made = Project::new("export", &one_service());
    made.write("bad-export", b"");
    assert!(made
        .fails()
        .contains("the image app:1: `docker export` failed"));
    std::fs::remove_file(made.0.join("bad-export")).unwrap();
    made.write("tar", &TestTar::new().file("../../hunter2", b"").end());
    assert!(made.fails().contains("not a plain path"));
    made.write("tar", b"hunter2");
    made.fails();
    made.write("changed", b"");
    assert!(made
        .fails()
        .contains("it was changed while this command ran"));
    std::fs::remove_file(made.0.join("changed")).unwrap();
    made.write("bad-create", b"");
    assert!(made.fails().contains("could not create a container"));
}

#[test]
fn a_container_of_somebody_else_is_never_removed() {
    let made = Project::new("others", &one_service());
    made.write("other-mark", b"");
    made.write("bad-create", b"");
    let output = made.command().output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(made.has("state") && !made.asked().contains("rm "));
}

#[test]
fn a_container_that_cannot_be_removed_is_named() {
    let made = Project::new("rm", &one_service());
    made.write("bad-rm", b"");
    let output = made.command().output().unwrap();
    let said = text(&output);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(
        said.contains("Remove it with: docker rm --volumes hairspring-pack-"),
        "{said}"
    );
    assert!(
        !said.contains("hunter2") && !made.has("out.hspack"),
        "{said}"
    );
}

/// Sends Ctrl-C once the file `when` is there, and then again and again.
fn interrupt(made: &Project, when: &str) {
    let child = made.command().stderr(std::process::Stdio::piped()).spawn();
    let mut child = child.unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !made.has(when) {
        assert!(Instant::now() < end, "{when} did not come");
        std::thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..3 {
        let kill = Command::new("/bin/kill")
            .args(["-INT", &child.id().to_string()])
            .output();
        drop(kill.unwrap()); // it may have ended already
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let mut said = String::new();
    child.stderr.unwrap().read_to_string(&mut said).unwrap();
    assert!(said.contains("stopping, removing the container"), "{said}");
    assert!(Instant::now() < end, "it waited for the export");
    made.assert_nothing_is_left();
}

#[test]
fn ctrl_c_leaves_no_container_and_no_file() {
    let made = Project::new("interrupt-export", &one_service());
    made.write("slow-export", b"");
    interrupt(&made, "exporting");
    let made = Project::new("interrupt-create", &one_service());
    made.write("slow-create", b"");
    interrupt(&made, "creating");
    assert!(!made.asked().contains("export"));
}

#[test]
fn a_mounted_project_folder_does_not_get_the_pack_that_is_being_made() {
    let made = Project::new("itself", &one_service());
    let mut project = one_service();
    let mount = json!({"type": "bind", "source": made.0, "target": "/src"});
    project["services"]["check"]["volumes"] = json!([mount]);
    made.write("project", project.to_string().as_bytes());
    // `asked` grows while the folder is copied.
    let script = std::fs::read_to_string(made.0.join("bin/docker")).unwrap();
    let elsewhere = Project::new("itself-asked", &one_service());
    let asked = elsewhere.0.join("asked");
    let script = script.replace(">> asked", &format!(">> '{}'", asked.display()));
    made.write("bin/docker", script.as_bytes());
    let output = made.command().output().unwrap();
    let said = text(&output);
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert!(
        said.contains("written into the project folder, which a service mounts"),
        "{said}"
    );
    let members = made.members();
    let bind = members
        .iter()
        .find(|(name, _)| name == "binds/0.cpio")
        .unwrap();
    let names: Vec<String> = cpio::read_entries(&bind.1)
        .unwrap()
        .iter()
        .map(|e| String::from_utf8(e.name.clone()).unwrap())
        .collect();
    assert_eq!(names[0], "data");
    assert!(
        names.contains(&"data/compose.yaml".to_string()),
        "{names:?}"
    );
    assert!(!names
        .iter()
        .any(|n| n.contains("hspack") || n.contains(".hairspring")));
}

#[test]
fn a_test_that_is_not_a_service_is_named_with_those_there_are() {
    let project = json!({"name": "p", "services": {"web": {"image": "app:1"}}});
    let said = Project::new("notest", &project).fails();
    assert!(
        said.contains("no service check for --test. The services are: web."),
        "{said}"
    );
}

#[test]
fn images_with_the_same_files_are_packed_once_and_each_service_keeps_its_own() {
    let services = json!({
        "a": {"image": "app:1"}, "b": {"image": "app:2"}, "c": {"image": "app:3"}, "check": {"image": "app:4"}
    });
    let made = Project::new("numbers", &json!({"name": "p", "services": services}));
    let files = |name: &str| TestTar::new().file(name, b"x");
    made.image_called("app:1", Some(files("one")));
    made.image_called("app:2", Some(files("one")));
    made.image_called("app:3", Some(files("three")));
    made.image_called("app:4", Some(files("four")));
    let said = made.packs();
    assert!(said.contains("packed 4 services, 3 images"), "{said}");
    let plan = made.plan();
    let of = |start: &str| -> Vec<String> {
        let lines = plan.iter().filter_map(|l| l.strip_prefix(start));
        lines.map(str::to_string).collect()
    };
    assert_eq!(of("image "), ["0", "0", "1", "2"]);
    assert_eq!(of("arg "), ["/app:1", "/app:2", "/app:3", "/app:4"]);
    let members = made.members();
    for (member, first) in members[2..].iter().zip(["one", "three", "four"]) {
        let files = cpio::read_entries(&member.1).unwrap();
        assert_eq!(files[0].name, first.as_bytes());
        // The folder that the image starts in was not in its files.
        assert_eq!(
            (files[1].name.as_slice(), files[1].mtime),
            (&b"srv"[..], 1_704_067_200)
        );
    }
    let manifest: Value = serde_json::from_slice(&members[0].1).unwrap();
    let of_b = &manifest["services"][1];
    assert_eq!(
        (&of_b["name"], &of_b["image"]),
        (&json!("b"), &json!("app:2"))
    );
    assert_eq!(of_b["member"], members[2].0.as_str());
}

#[test]
fn an_empty_home_is_none_and_one_that_is_set_stays() {
    for (own, wanted) in [("", "env HOME=/home/app"), ("/own", "env HOME=/own")] {
        let mut project = one_service();
        project["services"]["check"]["environment"] = json!({"HOME": own});
        let made = Project::new(&format!("home{}", own.len()), &project);
        made.packs();
        let plan = made.plan();
        let homes: Vec<&String> = plan.iter().filter(|l| l.starts_with("env HOME")).collect();
        assert_eq!(homes, [wanted]);
    }
}

#[test]
fn what_a_volume_starts_with_is_in_the_figure_for_the_memory() {
    let with = |name: &str, target: &str| {
        let mut project = one_service();
        let volume = json!([{"type": "volume", "source": "v", "target": target}]);
        project["services"]["check"]["volumes"] = volume;
        let made = Project::new(name, &project);
        let tar = TestTar::new()
            .dir("data")
            .file("data/big", &vec![7; 2 << 20])
            .file("small", b"x")
            .dir("etc")
            .file("etc/passwd", b"app:x:7:8::/home/app:/bin/sh\n");
        made.write("tar", &tar.end());
        made.packs()
    };
    let said = with("volume-files", "/data");
    assert!(said.contains(" 5 MiB of files"), "{said}");
    let said = with("volume-empty", "/other");
    assert!(said.contains(" 3 MiB of files"), "{said}");
}

#[test]
fn the_number_of_files_that_a_volume_starts_with_is_in_the_figure_for_the_memory() {
    // 8000 names fit the smallest guest, and twice as many do not.
    let with = |name: &str, target: &str| {
        let mut project = one_service();
        let volume = json!([{"type": "volume", "source": "v", "target": target}]);
        project["services"]["check"]["volumes"] = volume;
        let made = Project::new(name, &project);
        let mut tar = TestTar::new().dir("data").dir("etc");
        tar = tar.file("etc/passwd", b"app:x:7:8::/home/app:/bin/sh\n");
        for n in 0..8000 {
            tar = tar.file(&format!("data/{n}"), b"");
        }
        made.write("tar", &tar.end());
        made.packs()
    };
    let (copied, empty) = (with("names", "/data"), with("no-names", "/other"));
    assert!(empty.contains("of at least 256,"), "{empty}");
    assert!(!copied.contains("of at least 256,"), "{copied}");
}

#[test]
fn a_secret_that_the_user_may_read_through_another_group_is_no_notice() {
    let said = |name: &str, groups: &[u8]| {
        let mut project = one_service();
        project["services"]["check"]["secrets"] = json!([{"source": "s"}]);
        let made = Project::new(name, &project);
        project["secrets"] = json!({"s": {"file": made.0.join("pw")}});
        made.write("project", project.to_string().as_bytes());
        made.write("pw", b"x");
        let mode = std::fs::Permissions::from_mode(0o640);
        std::fs::set_permissions(made.0.join("pw"), mode).unwrap();
        let tar = TestTar::new()
            .dir("etc")
            .file("etc/passwd", b"app:x:7:8::/home/app:/bin/sh\n")
            .file("etc/group", groups);
        made.write("tar", &tar.end());
        made.packs()
    };
    assert!(said("not-in-group", b"root:x:0:\n").contains("may not read /run/secrets/s"));
    assert!(!said("in-group", b"root:x:0:app\n").contains("may not read"));
}

#[test]
fn what_is_lost_is_said_on_the_screen_and_in_the_pack_without_a_path_of_this_computer() {
    let mut project = one_service();
    let made = Project::new("lost", &project);
    let mount = json!({"type": "bind", "source": made.0.join("conf"), "target": "/conf"});
    project["services"]["check"]["volumes"] = json!([mount]);
    project["services"]["check"]["secrets"] = json!([{"source": "s"}]);
    project["secrets"] = json!({"s": {"file": made.0.join("pw")}});
    made.write("project", project.to_string().as_bytes());
    std::fs::create_dir(made.0.join("conf")).unwrap();
    let fifo = made.0.join("conf/s");
    let status = Command::new("/usr/bin/mkfifo").arg(&fifo).status();
    assert!(status.unwrap().success());
    made.write("pw", b"x");
    let mode = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(made.0.join("pw"), mode).unwrap();
    let tar = TestTar::new()
        .capability()
        .file("ping", b"x")
        .raw(b'3', "tty", "", 0o600, (0, 0), 0, b"")
        .dir("etc")
        .file(
            "etc/passwd",
            b"app:x:7:8::/home/app:/bin/sh
",
        );
    made.write("tar", &tar.end());
    let said = made.packs();
    let manifest: Value = serde_json::from_slice(&made.members()[0].1).unwrap();
    let kept = manifest["notices"].to_string();
    for text in [
        "lose their file capabilities, so",
        "send raw network packets: ping",
        "(the guest makes its own /dev): tty",
        "cannot be packed: ./conf/s",
        "uses ./conf, which is copied",
        "runs as user 7, which may not read /run/secrets/s: its file has the mode 0600",
    ] {
        assert!(said.contains(text) && kept.contains(text), "{text}: {said}");
    }
    assert!(!kept.contains(made.0.to_str().unwrap()), "{kept}");
}

/// Set to the name of an image for linux/amd64 that is on this computer, to use the real Docker.
const REAL_IMAGE: &str = "HAIRSPRING_TEST_COMPOSE_IMAGE";

#[test]
fn the_real_docker_gives_an_image_that_holds_what_it_exports() {
    let Ok(image) = std::env::var(REAL_IMAGE) else {
        println!("SKIPPED: the_real_docker_gives_an_image_that_holds_what_it_exports: {REAL_IMAGE} is not set");
        return;
    };
    let made = Project::new("real", &one_service());
    let yaml = format!("services: {{check: {{image: '{image}', command: [sh]}}}}\n");
    made.write("compose.yaml", yaml.as_bytes());
    let mut command = made.command();
    command.env("PATH", std::env::var_os("PATH").unwrap());
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let files = cpio::read_entries(&made.members()[2].1).unwrap();
    assert!(files.iter().any(|e| e.name == b"etc/hosts"));
    assert!(files.iter().any(|e| e.data.starts_with(b"\x7fELF")));
}
