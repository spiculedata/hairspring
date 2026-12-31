//! The guest has a parser of its own for the plan, in C. Here it reads what this crate writes, with every kind of line in it.
use hairspring_pack::plan::Plan;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The folder with `hs_plan.c`, when it is not the one in this repository.
const GUEST_SOURCES: &str = "HAIRSPRING_TEST_GUEST_SOURCES";

const MAIN: &str = r#"
#include "hs_plan.h"
#include <stdio.h>
static char text[HS_PLAN_TEXT_MAX + 2];
static hs_plan plan;
int main(int n, char **args)
{
	hs_plan_error e = {0};
	FILE *f = n == 2 ? fopen(args[1], "rb") : NULL;
	if (f == NULL) return 2;
	size_t len = fread(text, 1, HS_PLAN_TEXT_MAX + 1, f);
	if (hs_plan_parse(text, len, &plan, &e) == 0) return 0;
	printf("%s, line %u", e.stage, e.line);
	return 1;
}
"#;

const EVERY_LINE: &str = "hs-plan 1
network 0 default
network 1 inner%20net
service 0 db service
image 0
arg run
arg a%20%20%22b%22%0A%25%C3%A9
arg 
env A=1
env EMPTY=
cwd /my%20app
user 999 70
groups 70,5
hostname db
net 0 db,shop-db-1
net 1 db
host old.example 10.0.0.1
host six fe80::2
volume 0 /data rw
volume 1 /other ro
bind 0 /etc/x ro
bind 1 /y rw
file 0 /run/secrets/pw 0444 5 6
tmpfs /a - - rw
tmpfs /run 1024 0770 ro
readonly
init
memory 1073741824
health 30000 3 5000
harg ok
harg 
service 1 job service
image 1
arg /bin/true
cwd /
user 0 0
hostname job
service 2 web service
image 1
arg /bin/web
cwd /
user 0 0
hostname web
service 3 check test
image 0
arg /bin/check
cwd /
user 0 0
hostname check
after 0 healthy
after 1 completed
after 2 started
end
";

fn guest_sources() -> Option<PathBuf> {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guest/dhyve/src");
    let folder = std::env::var_os(GUEST_SOURCES).map_or(own, PathBuf::from);
    folder.join("hs_plan.c").exists().then_some(folder)
}

/// The guest's parser as a program, in a folder that goes away with it.
struct Guest(PathBuf);

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Guest {
    /// None when its sources are not here.
    fn build(name: &str) -> Option<Guest> {
        let Some(sources) = guest_sources() else {
            eprintln!("SKIPPED the guest's half: guest/dhyve/src/hs_plan.c is not here ({GUEST_SOURCES} can name its folder)");
            return None;
        };
        let work = std::env::temp_dir().join(format!("hs-guest-{name}-{}", std::process::id()));
        std::fs::create_dir(&work).unwrap();
        let guest = Guest(work);
        let work = &guest.0;
        std::fs::write(work.join("main.c"), MAIN).unwrap();
        let built = Command::new("cc")
            .arg("-I")
            .arg(&sources)
            .arg("-o")
            .arg(work.join("parse"))
            .arg(work.join("main.c"))
            .arg(sources.join("hs_plan.c"))
            .output()
            .expect("a C compiler");
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{said}");
        Some(guest)
    }

    /// Why it refuses `plan`; None when it takes it.
    fn refusal(&self, plan: &str) -> Option<String> {
        std::fs::write(self.0.join("plan.txt"), plan).unwrap();
        let read = Command::new(self.0.join("parse"))
            .arg(self.0.join("plan.txt"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&read.stdout).into_owned();
        (!read.status.success()).then_some(said)
    }
}

#[test]
fn the_parser_of_the_guest_takes_every_line_that_a_pack_can_have() {
    // First that the text is what this crate writes, so that a line that changes here has to change in the text too.
    let plan = Plan::parse(EVERY_LINE).unwrap();
    assert_eq!(plan.to_text().unwrap(), EVERY_LINE);
    if let Some(guest) = Guest::build("every-line") {
        assert_eq!(guest.refusal(EVERY_LINE), None);
    }
}

/// A plan that only one of the two parsers takes is a run that fails after its machine has started.
#[test]
fn both_parsers_take_and_refuse_the_same() {
    let long = format!("net 1 {}", "a".repeat(128));
    let too_long = format!("net 1 {}", "a".repeat(129));
    let changes = [
        ("", "", true),
        ("env A=1", "env A", false),
        ("env A=1", "env %3D1", false),
        ("env A=1", "env ", false),
        ("network 0 default", "network 0 ", false),
        ("network 0 default", "network 0 a%1B%5B2J", false),
        ("network 0 default", "network 0 a%7F", false),
        ("network 0 default", "network 0 %C3%A9", true),
        ("0444", "100444", false),
        ("0444", "7777", true),
        ("0770", "40770", false),
        ("tmpfs /run 1024", "tmpfs /run 0", false),
        ("tmpfs /run 1024", "tmpfs /run 1000000000000000000", false),
        ("tmpfs /run 1024", "tmpfs /run 999999999999999999", true),
        ("1073741824", "1000000000000000000", false),
        ("1073741824", "0", false),
        ("after 2 started", "after 2 started\nafter 2 started", false),
        (
            "after 2 started",
            "after 2 completed\nafter 2 started",
            false,
        ),
        ("tmpfs /a - - rw", "tmpfs /a - - rw\ntmpfs /a - - rw", true),
        ("user 999 70", "user 4294967295 70", false),
        ("arg run", "arg %+F", false),
        ("end\n", "end\nend\n", false),
        ("arg run\n", "arg run\r\n", false),
        ("net 1 db", "net 1 db,db", true),
        ("net 1 db", "net 0 db", false),
        ("net 1 db", &long, true),
        ("groups 70,5", "groups 1,1,1", true),
    ];
    let guest = Guest::build("table");
    let mut wrong = Vec::new();
    for (from, to, is_taken) in changes {
        assert!(EVERY_LINE.contains(from), "{from}");
        let plan = EVERY_LINE.replacen(from, to, usize::from(!from.is_empty()));
        let host = Plan::parse(&plan).err();
        if host.is_none() != is_taken {
            wrong.push(format!("the host, {to}: {host:?}"));
        }
        let Some(guest) = &guest else { continue };
        let said = guest.refusal(&plan);
        if said.is_none() != is_taken {
            wrong.push(format!("the guest, {to}: {said:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The one place where the host is stricter: names of over 128 bytes.
    assert!(Plan::parse(&EVERY_LINE.replacen("net 1 db", &too_long, 1)).is_err());
}
