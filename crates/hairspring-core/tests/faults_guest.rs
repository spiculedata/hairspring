//! The host's reader of a fault schedule against the guest's own C code, on many texts that are right or a little wrong.
//! Needs a C compiler (`cc`); without one it says so and passes, unless `HS_REQUIRE_CC=1`.
use hairspring_core::faults::{FaultKind, Level, Link, Schedule, Service, Settings};
use hairspring_core::rng::Rng;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SCHEDULES: u64 = 400;
const CHANGES_EACH: usize = 40;

/// The guest's test program, which also answers texts (`--echo`), or `None` without a compiler.
fn guest_reader(dir: &Path) -> Option<PathBuf> {
    let guest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guest/dhyve");
    let exe = dir.join("test_faults");
    let built = Command::new("cc")
        .args(["-std=c11", "-O1", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&exe)
        .arg(guest.join("tests/test_faults.c"))
        .arg(guest.join("src/hs_faults.c"))
        .arg(guest.join("src/hs_fault_run.c"))
        .status();
    match built {
        Ok(status) => {
            assert!(status.success(), "the guest's reader does not compile");
            Some(exe)
        }
        Err(e) => {
            assert!(
                std::env::var_os("HS_REQUIRE_CC").is_none(),
                "no C compiler: {e}"
            );
            eprintln!("skipped: no C compiler ({e})");
            None
        }
    }
}

fn schedule(seed: u64) -> Schedule {
    let services: Vec<Service> = (0..4)
        .map(|number| Service {
            number,
            name: format!("s{number}"),
            is_test: false,
        })
        .collect();
    let links: Vec<Link> = (0..4)
        .map(|service| Link {
            service,
            network: service / 2,
        })
        .collect();
    let settings = Settings {
        level: Level::ALL[1 + (seed % 3) as usize],
        kinds: FaultKind::ALL.into(),
        ..Settings::default()
    };
    Schedule::plan(seed, &settings, &services, &links).unwrap()
}

/// One small change: a byte replaced, taken out, put in or doubled, a word swapped for another of the text, or a line moved.
fn change(text: &[u8], rng: &mut Rng) -> Vec<u8> {
    const BYTES: &[u8] = b"0123456789 -\nab\0\r\xff";
    let mut out = text.to_vec();
    let at = rng.below(out.len());
    match rng.below(6) {
        0 => out[at] = BYTES[rng.below(BYTES.len())],
        1 => drop(out.remove(at)),
        2 => out.insert(at, BYTES[rng.below(BYTES.len())]),
        3 => out.insert(at, text[at]),
        4 => {
            let mut words: Vec<&[u8]> = text.split(|b| *b == b' ').collect();
            let (a, b) = (rng.below(words.len()), rng.below(words.len()));
            words[a] = words[b];
            out = words.join(&b' ');
        }
        _ => {
            let mut lines: Vec<&[u8]> = text.split_inclusive(|b| *b == b'\n').collect();
            let (a, b) = (rng.below(lines.len()), rng.below(lines.len()));
            lines.swap(a, b);
            out = lines.concat();
        }
    }
    out
}

#[test]
fn the_guest_takes_and_refuses_what_the_host_does() {
    let dir = std::env::temp_dir().join(format!("hs-faults-guest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let Some(exe) = guest_reader(&dir) else {
        return;
    };
    let mut rng = Rng::new(1);
    let mut texts: Vec<Vec<u8>> = Vec::new();
    for seed in 0..SCHEDULES {
        let whole = schedule(seed);
        let merged = schedule(seed + 3)
            .branched(Some(seed * 12_000_000), &whole)
            .unwrap();
        for s in [&whole, &merged] {
            texts.push(s.to_field());
            let text = s.to_text().into_bytes();
            texts.extend((0..CHANGES_EACH).map(|_| change(&text, &mut rng)));
        }
    }
    let mut input = Vec::new();
    let mut want = String::new();
    let mut taken = 0;
    for text in &texts {
        input.extend_from_slice(&(text.len() as u32).to_le_bytes());
        input.extend_from_slice(text);
        match Schedule::parse(text) {
            Ok(s) => {
                taken += 1;
                want.push_str(&format!("ok\n{}", s.to_text()));
            }
            Err(_) => want.push_str("no\n"),
        }
    }
    let mut child = Command::new(&exe)
        .arg("--echo")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let mut got = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut got)
        .unwrap();
    writer.join().unwrap().unwrap();
    assert!(child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
    // Not assert_eq: a difference would print megabytes.
    let differs = got.lines().zip(want.lines()).position(|(g, w)| g != w);
    assert!(got == want, "the answers part at line {differs:?}");
    // Both kinds of answer were given often enough to mean something.
    assert!(taken > 1000 && texts.len() - taken > 10_000, "{taken}");
}

/// The schedules that `guest/dhyve/tests/qemu_faults.py` gives to a guest are what the host draws: two nodes on a network of their
/// own (0) and on one they share with the test (1). `HS_WRITE_FIXTURES=1` writes the file again.
#[test]
fn the_schedules_of_the_guest_tests_are_the_ones_the_host_draws() {
    let service = |number: u8, name: &str| Service {
        number,
        name: name.into(),
        is_test: name == "watch",
    };
    let services = [
        service(0, "node0"),
        service(1, "node1"),
        service(2, "watch"),
    ];
    let links = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 1)]
        .map(|(service, network)| Link { service, network });
    let settings = Settings {
        level: Level::High,
        kinds: [FaultKind::Restart, FaultKind::Pause, FaultKind::Cut].into(),
        ..Settings::default()
    };
    let text: String = (1..=24)
        .map(|seed| {
            let schedule = Schedule::plan(seed, &settings, &services, &links).unwrap();
            format!("== {seed}\n{}", schedule.to_text())
        })
        .collect();
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guest/dhyve/tests/fault_schedules.txt");
    if std::env::var_os("HS_WRITE_FIXTURES").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).is_ok_and(|kept| kept == text),
        "guest/dhyve/tests/fault_schedules.txt is not what the host draws"
    );
}
