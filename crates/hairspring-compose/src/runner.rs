//! Runs a program with a time limit and a limit on what it may print, and ends its process group afterwards. A process that
//! has left the group, as a daemon does, is not ended. Its memory is not limited.
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How long `docker` may take for one answer, and how much it may print.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    pub stdout: usize,
    pub stderr: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            time: Duration::from_secs(30),
            stdout: 8 << 20,
            stderr: 1 << 20,
        }
    }
}

pub(crate) struct Output {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

#[derive(Debug)]
pub(crate) enum Stopped {
    NotStarted(std::io::Error),
    Lost(std::io::Error),
    TooSlow,
    TooMuch,
    Interrupted,
}

#[derive(Clone, Copy)]
enum Stream {
    Out,
    Err,
}

/// Everything one stream held, or None when it held more than its limit.
type Read1 = (Stream, Option<Vec<u8>>);

const LOOK_EVERY: Duration = Duration::from_millis(20);

/// Ends the whole process group of the child when dropped, whichever way `run` ends.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        end_group(&self.0);
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
fn end_group(child: &Child) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    // SAFETY: a plain system call. The child leads a group of its own (process_group(0)), so -pid means that group only.
    unsafe {
        kill(-(child.id() as i32), SIGKILL);
    }
}

#[cfg(not(unix))]
fn end_group(_: &Child) {}

pub(crate) fn run(
    mut command: Command,
    input: Option<String>,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Output, Stopped> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .stdin(match input {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let end = Instant::now() + limits.time;
    let mut group = Group(command.spawn().map_err(Stopped::NotStarted)?);
    if let (Some(input), Some(mut stdin)) = (input, group.0.stdin.take()) {
        // In a thread, because a program that does not read would hold this up. One that ends early shows in its status.
        std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
    }
    let (send, receive) = channel();
    if let Some(stream) = group.0.stdout.take() {
        read(stream, Stream::Out, limits.stdout, send.clone());
    }
    if let Some(stream) = group.0.stderr.take() {
        read(stream, Stream::Err, limits.stderr, send);
    }
    let (stdout, stderr) = collect(&receive, end, stop)?;
    let status = loop {
        if let Some(status) = group.0.try_wait().map_err(Stopped::Lost)? {
            break status;
        }
        may_go_on(end, stop)?;
        std::thread::sleep(LOOK_EVERY);
    };
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn may_go_on(end: Instant, stop: &AtomicBool) -> Result<(), Stopped> {
    if stop.load(Ordering::SeqCst) {
        return Err(Stopped::Interrupted);
    }
    if Instant::now() >= end {
        return Err(Stopped::TooSlow);
    }
    Ok(())
}

fn read(stream: impl Read + Send + 'static, which: Stream, limit: usize, send: Sender<Read1>) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stream.take(limit as u64 + 1).read_to_end(&mut bytes);
        let whole = read.is_ok() && bytes.len() <= limit;
        let _ = send.send((which, whole.then_some(bytes)));
    });
}

fn collect(
    receive: &Receiver<Read1>,
    end: Instant,
    stop: &AtomicBool,
) -> Result<(Vec<u8>, Vec<u8>), Stopped> {
    let (mut out, mut err) = (None, None);
    while out.is_none() || err.is_none() {
        match receive.recv_timeout(LOOK_EVERY) {
            Ok((_, None)) => return Err(Stopped::TooMuch),
            Ok((Stream::Out, bytes)) => out = bytes,
            Ok((Stream::Err, bytes)) => err = bytes,
            Err(RecvTimeoutError::Timeout) => may_go_on(end, stop)?,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok((out.unwrap_or_default(), err.unwrap_or_default()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str, limits: Limits, stop: bool) -> Result<Output, Stopped> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        run(command, None, &limits, &AtomicBool::new(stop))
    }

    fn quick() -> Limits {
        Limits {
            time: Duration::from_millis(700),
            stdout: 1000,
            stderr: 1000,
        }
    }

    /// Whether a process is there. `kill -0` asks and sends nothing.
    fn is_alive(pid: &str) -> bool {
        let look = Command::new("/bin/kill").args(["-0", pid]).output();
        look.unwrap().status.success()
    }

    fn assert_ends(pid: &str) {
        let end = Instant::now() + Duration::from_secs(5);
        while is_alive(pid) {
            assert!(Instant::now() < end, "process {pid} was left behind");
            std::thread::sleep(LOOK_EVERY);
        }
    }

    /// Runs a script whose child sleeps for a minute and whose pid is written to a file, and gives that pid.
    fn child_of(name: &str, after: &str, stop: bool) -> (Result<Output, Stopped>, String) {
        let dir = std::env::temp_dir().join(format!("hs-runner-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap(); // fails if somebody else has made it
        let file = dir.join("pid");
        let script = format!("sleep 60 & echo $! > '{}'; {after}", file.display());
        let result = if stop {
            let flag = std::sync::Arc::new(AtomicBool::new(false));
            let later = flag.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                later.store(true, Ordering::SeqCst);
            });
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &script]);
            run(command, None, &Limits::default(), &flag)
        } else {
            shell(&script, quick(), false)
        };
        let pid = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        (result, pid.trim().to_string())
    }

    #[test]
    fn what_a_program_prints_and_its_status_come_back() {
        let output = shell("echo out; echo err >&2; exit 3", quick(), false)
            .ok()
            .unwrap();
        assert_eq!(output.stdout, b"out\n");
        assert_eq!(output.stderr, b"err\n");
        assert_eq!(output.status.code(), Some(3));
    }

    #[test]
    fn a_program_can_be_given_its_input() {
        let limits = quick();
        let input = Some("asked".to_string());
        let output = run(
            Command::new("/bin/cat"),
            input,
            &limits,
            &AtomicBool::new(false),
        );
        assert_eq!(output.ok().unwrap().stdout, b"asked");
    }

    #[test]
    fn a_program_that_takes_too_long_is_ended_with_its_children() {
        let (result, pid) = child_of("slow", "wait", false);
        assert!(matches!(result, Err(Stopped::TooSlow)));
        assert_ends(&pid);
    }

    #[test]
    fn an_interrupt_ends_the_program_and_its_children() {
        let (result, pid) = child_of("interrupt", "wait", true);
        assert!(matches!(result, Err(Stopped::Interrupted)));
        assert_ends(&pid);
    }

    #[test]
    fn a_child_left_by_a_program_that_ended_is_ended_too() {
        let (result, pid) = child_of("left", "exec >/dev/null 2>&1; exit 0", false);
        // The child still holds the pipes, so the answer is not complete until the time is up.
        assert!(matches!(result, Err(Stopped::TooSlow)));
        assert_ends(&pid);
    }

    #[test]
    fn a_program_that_prints_too_much_is_ended() {
        for script in ["yes", "yes >&2"] {
            let limits = Limits {
                time: Duration::from_secs(20),
                ..quick()
            };
            let result = shell(script, limits, false);
            assert!(matches!(result, Err(Stopped::TooMuch)), "{script}");
        }
    }
}
