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

#[test]
fn the_parser_of_the_guest_takes_every_line_that_a_pack_can_have() {
    // First that the text is what this crate writes, so that a line that changes here has to change in the text too.
    let plan = Plan::parse(EVERY_LINE).unwrap();
    assert_eq!(plan.to_text().unwrap(), EVERY_LINE);
    let Some(sources) = guest_sources() else {
        eprintln!("SKIPPED the guest's half: guest/dhyve/src/hs_plan.c is not here ({GUEST_SOURCES} can name its folder)");
        return;
    };
    let work = std::env::temp_dir().join(format!("hs-guest-parser-{}", std::process::id()));
    std::fs::create_dir(&work).unwrap();
    std::fs::write(work.join("main.c"), MAIN).unwrap();
    std::fs::write(work.join("plan.txt"), EVERY_LINE).unwrap();
    let built = Command::new("cc")
        .arg("-I")
        .arg(&sources)
        .arg("-o")
        .arg(work.join("parse"))
        .arg(work.join("main.c"))
        .arg(sources.join("hs_plan.c"))
        .output()
        .expect("a C compiler");
    let read = Command::new(work.join("parse"))
        .arg(work.join("plan.txt"))
        .output();
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let read = read.unwrap();
    let said = String::from_utf8_lossy(&read.stdout);
    assert!(read.status.success(), "the guest refuses it: {said}");
}
