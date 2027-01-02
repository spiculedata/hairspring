//! Programs started side by side must not hold each other's output open. See `exec::spawn_with_retry`.
use crate::exec::spawn_with_retry;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const RUN_FOR: Duration = Duration::from_secs(10);
/// How long a program that hangs keeps whatever it inherited.
const HANG_SECS: &str = "8";
const HELD: Duration = Duration::from_secs(5);

fn start(program: &str, arg: Option<&str>, output: fn() -> Stdio) -> Child {
    let mut cmd = Command::new(program);
    cmd.args(arg)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(output())
        .stderr(output());
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    spawn_with_retry(&mut cmd).unwrap()
}

/// Waits for the end of both outputs of a program that has ended, and says whether something else held one open.
fn held_open(mut child: Child) -> bool {
    child.wait().unwrap();
    let ended = Instant::now();
    let mut text = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut text).unwrap();
    child.stderr.take().unwrap().read_to_end(&mut text).unwrap();
    ended.elapsed() > HELD
}

#[test]
fn a_program_that_hangs_does_not_hold_the_output_of_another_open() {
    let end = Instant::now() + RUN_FOR;
    let (short, held) = (AtomicU32::new(0), AtomicU32::new(0));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while Instant::now() < end {
                    if held_open(start("/usr/bin/true", None, Stdio::piped)) {
                        held.fetch_add(1, Ordering::Relaxed);
                    }
                    short.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        for _ in 0..2 {
            s.spawn(|| {
                // They have no pipes of their own: with the usual limit of 256 open files there would be too many.
                let mut hanging = Vec::new();
                while Instant::now() < end {
                    hanging.push(start("/bin/sleep", Some(HANG_SECS), Stdio::null));
                    std::thread::sleep(Duration::from_millis(40));
                }
                for mut child in hanging {
                    child.wait().unwrap();
                }
            });
        }
    });
    let (short, held) = (short.into_inner(), held.into_inner());
    assert_eq!(held, 0, "{held} of {short} outputs were held open");
}
