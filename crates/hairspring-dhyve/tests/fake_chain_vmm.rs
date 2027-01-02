//! The fake VMM's chain words (the chain design), driven program by program with a hand-written
//! control peer standing in for the Director. No Director chain mode exists yet; these tests show only what the fake does.
//!
//! The fake encodes this crate's READING of dhyve source nobody has run: a second READY at `stop_seq + 1`, a write into a
//! closed socket ending by status 4 or by SIGPIPE, and a checkpoint taken of a restored VM. A green run here is consistent
//! with those readings and with nothing about the box.
#[path = "common/scratch.rs"]
mod scratch;
use hairspring_dhyve::ckptmeta::{restored_rip, save_form, SaveForm};
use hairspring_dhyve::runlog::{connect_text, stop_text};
use hairspring_dhyve::wire::{Kind, Message, SIZE};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const FAKE: &str = env!("CARGO_BIN_EXE_dhyve-fake-vmm");
const SIGPIPE: i32 = 13;
const C1_BRANCH: u64 = 395_000;
const FAKE_RIP: u64 = 0xffff_ffff_8012_3456;
const C2_RIP_STEP: u64 = 0x40;
const C1_MEMORY: &[u8] = b"fake memory";
const WAIT: Duration = Duration::from_secs(10);

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A scratch directory under the target directory, with the fake's three programs linked in.
struct Bench {
    dir: PathBuf,
    starts: AtomicU32,
}

/// One start of the fake `bhyve`: the listening socket the fake connects to, and the child.
struct Started {
    listener: UnixListener,
    child: Child,
    err: PathBuf,
    uart: PathBuf,
}

struct Start<'a> {
    name: &'a str,
    /// The checkpoint a restore starts from (`<dir>/boot`) and the `stop_seq` it is told.
    restore: Option<(&'a Path, u64)>,
    seed: &'a str,
    job: &'a str,
}

fn c1_start(name: &str) -> Start<'_> {
    Start {
        name,
        restore: None,
        seed: "1007",
        job: "2",
    }
}

impl Bench {
    fn new() -> Bench {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = scratch::scratch_dir(
            Path::new(env!("CARGO_TARGET_TMPDIR")),
            &format!("hs-fc{}_{n}", std::process::id()),
        );
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("fake")).unwrap();
        for program in ["bhyve", "bhyvectl"] {
            std::os::unix::fs::symlink(FAKE, dir.join("fake").join(program)).unwrap();
        }
        Bench {
            dir,
            starts: AtomicU32::new(0),
        }
    }

    fn fake_file(&self, name: &str) -> PathBuf {
        self.dir.join("fake").join(name)
    }

    fn write_fake(&self, name: &str, lines: &[&str]) {
        std::fs::write(self.fake_file(name), format!("{}\n", lines.join("\n"))).unwrap();
    }

    fn read_fake(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.fake_file(name))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn register(&self, name: &str) {
        self.write_fake("vms", &[name]);
    }

    /// Starts the fake `bhyve` for `start`, with a control socket it can reach.
    fn start(&self, s: &Start) -> Started {
        let tag = self.starts.fetch_add(1, Ordering::SeqCst);
        let sock = self.dir.join(format!("s{tag}"));
        assert!(
            sock.as_os_str().len() <= scratch::MAX_SOCKET,
            "scratch path too long"
        );
        let listener = UnixListener::bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let err = self.dir.join(format!("e{tag}"));
        let uart = self.dir.join(format!("u{tag}"));
        let mut cmd = Command::new(self.fake_file("bhyve"));
        cmd.current_dir(&self.dir).env_clear();
        let option = |k: &str, v: String| ["-o".to_string(), format!("{k}={v}")];
        cmd.args(option("dhyve.director.control", sock.display().to_string()));
        cmd.args(option(
            "dhyve.director.uart_log",
            uart.display().to_string(),
        ));
        for key in ["manifest", "regs", "mem", "devices"] {
            let file = self.dir.join(format!("st-{key}"));
            cmd.args(option(
                &format!("deterministic.state_{key}"),
                file.display().to_string(),
            ));
        }
        if let Some((_, seq)) = s.restore {
            let keys = [
                ("stop_seq", seq),
                ("branch_count", C1_BRANCH),
                ("vtime_ns", 777),
                ("probe_id", 0),
                ("probe_arg0", 0),
                ("vcpu_id", 0),
            ];
            for (k, v) in keys {
                cmd.args(option(
                    &format!("dhyve.director.restore.{k}"),
                    v.to_string(),
                ));
            }
        }
        for (field, value) in [
            ("seed", s.seed),
            ("job", s.job),
            ("plan", "plan"),
            ("override", "override"),
            ("trigger", "trigger"),
            ("runner", "runner"),
        ] {
            let file = self.dir.join(format!("in-{field}"));
            std::fs::write(&file, value).unwrap();
            cmd.args([
                "-f".to_string(),
                format!("name=opt/hs/{field},file={}", file.display()),
            ]);
        }
        if let Some((boot, _)) = s.restore {
            cmd.args(["-r".to_string(), boot.display().to_string()]);
        }
        cmd.arg(s.name);
        cmd.stdout(Stdio::null())
            .stderr(Stdio::from(std::fs::File::create(&err).unwrap()));
        let child = cmd.spawn().unwrap();
        Started {
            listener,
            child,
            err,
            uart,
        }
    }

    fn ctl(&self, args: &[&str]) -> ExitStatus {
        Command::new(self.fake_file("bhyvectl"))
            .current_dir(&self.dir)
            .env_clear()
            .args(args)
            .status()
            .unwrap()
    }

    /// A checkpoint of a VM that was not restored (c1), written by the fake `bhyvectl`.
    fn checkpoint_c1(&self, dir: &str) -> PathBuf {
        let name = "vmvx_00000000T0001Z_XB_r01";
        self.register(name);
        self.checkpoint_of(name, dir)
    }

    fn checkpoint_of(&self, name: &str, dir: &str) -> PathBuf {
        let dir = self.dir.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = self.ctl(&[
            &format!("--checkpoint={}", dir.join("boot").display()),
            &format!("--vm={name}"),
        ]);
        let _ = status;
        dir.join("boot")
    }

    /// A restore of `c1` that is held up with no connect (so it stays a VM with a name), checkpointed, then destroyed.
    /// Returns the exit status of the checkpoint command and the directory holding what it wrote.
    fn checkpoint_of_a_restored_vm(&self, c1: &Path, dir: &str) -> (ExitStatus, PathBuf) {
        self.write_fake("modes", &["no_connect"]);
        let name = "vmvx_00000000T0001Z_XB_r02";
        let held = self.start(&Start {
            name,
            restore: Some((c1, 1)),
            seed: "1007",
            job: "2",
        });
        // The fake VM is in `vms` first and in `restored` a moment later, which makes the save one of a restored VM.
        self.wait_for(|| self.read_fake("restored").iter().any(|n| n == name));
        let out = self.dir.join(dir);
        std::fs::create_dir_all(&out).unwrap();
        let status = self.ctl(&[
            &format!("--checkpoint={}", out.join("boot").display()),
            &format!("--vm={name}"),
        ]);
        let mut held = held;
        let _ = self.ctl(&["--destroy", &format!("--vm={name}")]);
        held.child.wait().unwrap();
        (status, out)
    }

    fn wait_for(&self, mut cond: impl FnMut() -> bool) {
        let started = Instant::now();
        while !cond() {
            assert!(started.elapsed() < WAIT, "timed out waiting");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Started {
    fn accept(&self) -> UnixStream {
        let started = Instant::now();
        loop {
            if let Ok((conn, _)) = self.listener.accept() {
                conn.set_nonblocking(false).unwrap();
                conn.set_read_timeout(Some(WAIT)).unwrap();
                return conn;
            }
            assert!(started.elapsed() < WAIT, "the fake never connected");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The text after each `[det_counter=N] ` the fake wrote to its log so far.
    fn det_lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.err)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once("] ").map(|(_, t)| t.to_string()))
            .collect()
    }

    fn uart_count(&self, text: &str) -> usize {
        std::fs::read_to_string(&self.uart)
            .unwrap_or_default()
            .lines()
            .filter(|l| *l == text)
            .count()
    }

    fn finish(mut self) -> ExitStatus {
        self.child.wait().unwrap()
    }

    /// The path of the control socket, as the connect line prints it.
    fn sock_text(&self) -> String {
        self.listener
            .local_addr()
            .unwrap()
            .as_pathname()
            .unwrap()
            .display()
            .to_string()
    }
}

fn read_msg(conn: &mut UnixStream) -> Option<Message> {
    let mut buf = [0u8; SIZE];
    conn.read_exact(&mut buf).ok()?;
    Message::decode(&buf).ok()
}

fn send(conn: &mut UnixStream, m: &Message) {
    conn.write_all(&m.encode()).unwrap();
}

/// Plays the Director up to and including RESUME of the replayed stop; returns the connection.
fn resume_first_stop(vm: &Started, stop_seq: u64) -> UnixStream {
    let mut conn = vm.accept();
    let first = read_msg(&mut conn).expect("the replayed READY");
    assert_eq!(first.kind(), Some(Kind::Ready));
    assert_eq!(first.stop_seq, stop_seq);
    send(&mut conn, &Message::answer(Kind::Resume, &first));
    conn
}

/// A restore of c1 by `mode`, a peer that resumes it, then the second event the fake sends (if any).
fn second_event(bench: &Bench, mode: &str) -> (Started, UnixStream, Option<Message>) {
    bench.write_fake("modes", &[mode]);
    let c1 = bench.checkpoint_c1("c1");
    let name = "vmvx_00000000T0002Z_XB_r02";
    let vm = bench.start(&Start {
        name,
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    let mut conn = resume_first_stop(&vm, 1);
    let second = read_msg(&mut conn);
    (vm, conn, second)
}

// a second stop after the connect line.

#[test]
fn chain_stop_sends_a_second_ready_one_stop_later_with_its_own_branch_count_and_waits_for_shutdown()
{
    // Arrange
    let bench = Bench::new();
    // Act
    let (vm, mut conn, second) = second_event(&bench, "chain_stop");
    let second = second.expect("a second event");
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    let lines = vm.det_lines();
    let sock = vm.sock_text();
    let uart_ready = vm.uart_count("HS_READY");
    let status = vm.finish();
    // Assert
    assert_eq!(second.kind(), Some(Kind::Ready));
    assert_eq!(second.stop_seq, 2);
    assert_ne!(second.branch_count, 0);
    assert_ne!(
        second.branch_count, C1_BRANCH,
        "a distinct count, so a c2 restore is told something new"
    );
    assert_eq!(second.vcpu_id, 0);
    assert_eq!(status.code(), Some(0));
    let connect = lines
        .iter()
        .position(|l| *l == connect_text(&sock))
        .expect("the connect line");
    let stop = lines
        .iter()
        .position(|l| *l == stop_text(2, second.branch_count))
        .expect("the second stop line");
    assert!(connect < stop, "{lines:?}");
    assert_eq!(
        lines.last(),
        Some(&stop_text(2, second.branch_count)),
        "the stop is held: the last line"
    );
    assert_eq!(uart_ready, 1, "one HS_READY in the slice");
}

#[test]
fn chain_stop_ends_with_the_shutdown_exit_word_a_mismatch_or_a_closed_socket() {
    // Arrange, act, assert: three starts, three endings.
    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_stop shutdown_exit=3");
    send(
        &mut conn,
        &Message::answer(Kind::Shutdown, &second.unwrap()),
    );
    assert_eq!(vm.finish().code(), Some(3));

    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_stop");
    let mut wrong = Message::answer(Kind::Shutdown, &second.unwrap());
    wrong.stop_seq += 1;
    send(&mut conn, &wrong);
    assert_eq!(
        vm.finish().code(),
        Some(65),
        "another message than the matching SHUTDOWN"
    );

    let bench = Bench::new();
    let (vm, conn, second) = second_event(&bench, "chain_stop");
    assert!(second.is_some());
    drop(conn);
    assert_eq!(vm.finish().code(), Some(4), "the peer closed");
}

// second-stop timing and shape words.

#[test]
fn chain_wrong_seq_sends_the_second_ready_five_stops_ahead() {
    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_wrong_seq");
    let second = second.unwrap();
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    assert_eq!(vm.finish().code(), Some(0));
    assert_eq!(second.kind(), Some(Kind::Ready));
    assert_eq!(second.stop_seq, 1 + 5);
}

#[test]
fn chain_not_held_logs_a_line_after_the_stop_line() {
    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_not_held");
    let second = second.unwrap();
    let lines = vm.det_lines();
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    assert_eq!(vm.finish().code(), Some(0));
    let stop = lines
        .iter()
        .position(|l| *l == stop_text(2, second.branch_count))
        .unwrap();
    assert!(stop + 1 < lines.len(), "a line follows the stop: {lines:?}");
}

#[test]
fn chain_stopped_sends_a_stopped_event_in_place_of_the_ready() {
    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_stopped");
    let second = second.unwrap();
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    assert_eq!(vm.finish().code(), Some(0));
    assert_eq!(second.kind(), Some(Kind::Stopped));
}

#[test]
fn chain_late_sends_the_second_stop_after_a_delay() {
    let bench = Bench::new();
    bench.write_fake("modes", &["chain_late"]);
    let c1 = bench.checkpoint_c1("c1");
    let vm = bench.start(&Start {
        name: "vmvx_00000000T0002Z_XB_r02",
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    let mut conn = resume_first_stop(&vm, 1);
    let resumed = Instant::now();
    let second = read_msg(&mut conn).unwrap();
    let waited = resumed.elapsed();
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    assert_eq!(vm.finish().code(), Some(0));
    assert!(waited >= Duration::from_millis(250), "{waited:?}");
}

#[test]
fn chain_early_sends_the_second_ready_before_the_connect_line_is_logged() {
    let bench = Bench::new();
    let (vm, mut conn, second) = second_event(&bench, "chain_early");
    let second = second.unwrap();
    let sock = vm.sock_text();
    let at_the_event = vm.det_lines();
    assert!(
        !at_the_event.contains(&connect_text(&sock)),
        "the connect line was already logged: {at_the_event:?}"
    );
    bench.wait_for(|| vm.det_lines().contains(&connect_text(&sock)));
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    assert_eq!(vm.finish().code(), Some(0));
    assert_eq!(second.stop_seq, 2);
}

#[test]
fn chain_never_logs_the_connect_line_and_sends_no_second_stop() {
    let bench = Bench::new();
    bench.write_fake("modes", &["chain_never"]);
    let c1 = bench.checkpoint_c1("c1");
    let name = "vmvx_00000000T0002Z_XB_r02";
    let vm = bench.start(&Start {
        name,
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    let mut conn = resume_first_stop(&vm, 1);
    conn.set_read_timeout(Some(Duration::from_millis(600)))
        .unwrap();
    let second = read_msg(&mut conn);
    let sock = vm.sock_text();
    bench.wait_for(|| vm.det_lines().contains(&connect_text(&sock)));
    assert!(second.is_none(), "no event within the wait");
    // The VM holds until it is destroyed, as a hung VM does.
    assert!(bench.ctl(&["--destroy", &format!("--vm={name}")]).success());
    vm.finish();
}

// a second READY into a socket the Director has closed.

fn second_into_a_closed_socket(mode: &str) -> ExitStatus {
    let bench = Bench::new();
    bench.write_fake("modes", &[mode]);
    let c1 = bench.checkpoint_c1("c1");
    let vm = bench.start(&Start {
        name: "vmvx_00000000T0002Z_XB_r02",
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    let conn = resume_first_stop(&vm, 1);
    // The Director shuts the socket down at the connect line and only later drops it: a write in between can still succeed.
    // This is the window that made the VM's ending depend on timing.
    conn.shutdown(std::net::Shutdown::Both).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(conn);
    vm.finish()
}

#[test]
fn a_second_ready_into_a_closed_socket_ends_by_status_4_with_the_exit4_word() {
    let status = second_into_a_closed_socket("second_exit4");
    assert_eq!(status.code(), Some(4));
    assert_eq!(status.signal(), None);
}

#[test]
fn a_second_ready_into_a_closed_socket_ends_by_signal_13_with_the_sigpipe_word() {
    let status = second_into_a_closed_socket("second_sigpipe");
    assert_eq!(status.signal(), Some(SIGPIPE));
    assert_eq!(status.code(), None);
}

#[test]
fn a_restore_with_neither_second_word_ends_normally_when_the_peer_closes_after_resume() {
    let status = second_into_a_closed_socket("");
    assert_eq!(status.code(), Some(0));
}

// the lineage of a checkpoint and the words that change it.

fn files_of(boot: &Path) -> (Vec<u8>, String, Vec<u8>) {
    (
        std::fs::read(boot).unwrap(),
        std::fs::read_to_string(format!("{}.meta", boot.display())).unwrap(),
        std::fs::read(format!("{}.kern", boot.display())).unwrap(),
    )
}

#[test]
fn a_checkpoint_of_a_vm_that_was_not_restored_is_the_plain_one_with_no_lineage() {
    let bench = Bench::new();
    let c1 = bench.checkpoint_c1("c1");
    let (memory, meta, kern) = files_of(&c1);
    assert_eq!(memory, C1_MEMORY);
    assert!(!meta.contains("lineage"), "{meta}");
    assert_eq!(restored_rip(&meta, &kern), Ok(FAKE_RIP));
    assert_eq!(save_form(&meta, &kern), Ok(SaveForm::Bytes1155));
    assert!(bench.read_fake("restored").is_empty());
}

#[test]
fn a_checkpoint_of_a_restored_vm_differs_in_all_three_files_and_keeps_the_memory_size() {
    let bench = Bench::new();
    let c1 = bench.checkpoint_c1("c1");
    let (status, dir) = bench.checkpoint_of_a_restored_vm(&c1, "c2");
    assert!(status.success());
    let (c1_memory, c1_meta, c1_kern) = files_of(&c1);
    let (c2_memory, c2_meta, c2_kern) = files_of(&dir.join("boot"));
    assert_ne!(c2_memory, c1_memory);
    assert_eq!(
        c2_memory.len(),
        c1_memory.len(),
        "the same size, so only a word makes it differ"
    );
    assert_ne!(c2_meta, c1_meta);
    assert_ne!(c2_kern, c1_kern);
    assert!(c2_meta.contains("\"lineage\":2"), "{c2_meta}");
    assert_eq!(restored_rip(&c2_meta, &c2_kern), Ok(FAKE_RIP + C2_RIP_STEP));
    assert_eq!(
        bench.read_fake("restored").len(),
        1,
        "the one restored name is recorded"
    );
}

fn c2_with(ctl: &[&str]) -> (ExitStatus, PathBuf, PathBuf, Bench) {
    let bench = Bench::new();
    let c1 = bench.checkpoint_c1("c1");
    bench.write_fake("ctl", ctl);
    let (status, dir) = bench.checkpoint_of_a_restored_vm(&c1, "c2");
    (status, c1, dir.join("boot"), bench)
}

#[test]
fn checkpoint_c2_words_change_only_the_checkpoint_of_a_restored_vm() {
    // fail: no files, status 1; and `checkpoint=fail` does not touch c2.
    let (status, _, c2, _b) = c2_with(&["checkpoint_c2=fail"]);
    assert_eq!(status.code(), Some(1));
    assert!(!c2.exists());
    let (status, _, c2, _b) = c2_with(&["checkpoint=fail"]);
    assert!(
        status.success() && c2.exists(),
        "the c1 word does not reach a restored VM"
    );

    // undecodable: the rip cannot be read.
    let (_, _, c2, _b) = c2_with(&["checkpoint_c2=undecodable"]);
    let (_, meta, kern) = files_of(&c2);
    assert!(restored_rip(&meta, &kern).is_err());

    // old_module: another module's vmcx size; the pointer still decodes.
    let (_, _, c2, _b) = c2_with(&["checkpoint_c2=old_module"]);
    let (_, meta, kern) = files_of(&c2);
    assert!(save_form(&meta, &kern).is_err());
    assert!(restored_rip(&meta, &kern).is_ok());

    // memsize_differs: the memsize in the meta is not c1's.
    let (_, c1, c2, _b) = c2_with(&["checkpoint_c2=memsize_differs"]);
    assert_ne!(files_of(&c2).1, files_of(&c1).1);
    assert!(files_of(&c2).1.contains("\"lineage\":2"));
    assert!(
        !files_of(&c2).1.contains("268435456"),
        "the memsize is changed"
    );

    // size_differs: the memory file has another size.
    let (_, c1, c2, _b) = c2_with(&["checkpoint_c2=size_differs"]);
    assert_ne!(files_of(&c2).0.len(), files_of(&c1).0.len());

    // same_as_c1: all three files equal c1's.
    let (_, c1, c2, _b) = c2_with(&["checkpoint_c2=same_as_c1"]);
    assert_eq!(files_of(&c2), files_of(&c1));
}

#[test]
fn checkpoint_c2_slow_takes_a_while_and_hang_does_not_return() {
    let started = Instant::now();
    let (status, _, c2, _b) = c2_with(&["checkpoint_c2=slow"]);
    assert!(status.success() && c2.exists());
    assert!(started.elapsed() >= Duration::from_millis(150));

    let bench = Bench::new();
    let c1 = bench.checkpoint_c1("c1");
    bench.write_fake("ctl", &["checkpoint_c2=hang"]);
    bench.write_fake("modes", &["no_connect"]);
    let name = "vmvx_00000000T0001Z_XB_r02";
    let held = bench.start(&Start {
        name,
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    bench.wait_for(|| bench.read_fake("restored").iter().any(|n| n == name));
    let out = bench.dir.join("c2");
    std::fs::create_dir_all(&out).unwrap();
    let mut ctl = Command::new(bench.fake_file("bhyvectl"))
        .env_clear()
        .args([
            &format!("--checkpoint={}", out.join("boot").display()),
            &format!("--vm={name}"),
        ])
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(ctl.try_wait().unwrap().is_none(), "still saving");
    ctl.kill().unwrap();
    ctl.wait().unwrap();
    assert!(bench.ctl(&["--destroy", &format!("--vm={name}")]).success());
    held.finish();
}

// a restore of a checkpoint whose meta says lineage 2.

#[test]
fn a_restore_of_c2_logs_its_lineage_and_the_six_inputs_it_read() {
    let bench = Bench::new();
    let c1 = bench.checkpoint_c1("c1");
    let (_, dir) = bench.checkpoint_of_a_restored_vm(&c1, "c2");
    bench.write_fake("modes", &["", ""]);
    let c2 = dir.join("boot");

    let vm = bench.start(&Start {
        name: "vmvx_00000000T0003Z_XB_r03",
        restore: Some((&c2, 2)),
        seed: "1008",
        job: "3",
    });
    let mut conn = resume_first_stop(&vm, 2);
    assert!(
        read_msg(&mut conn).is_none(),
        "no second event from a plain restore"
    );
    assert_eq!(vm.finish().code(), Some(0));
    let vm = bench.start(&Start {
        name: "vmvx_00000000T0004Z_XB_r04",
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "3",
    });
    let mut conn = resume_first_stop(&vm, 1);
    assert!(
        read_msg(&mut conn).is_none(),
        "no second event from a plain restore"
    );
    assert_eq!(vm.finish().code(), Some(0));

    let trials = bench.read_fake("trials.log");
    assert_eq!(trials.len(), 2, "{trials:?}");
    assert!(
        trials[0].contains("lineage=2") && trials[0].contains("seed=1008"),
        "{trials:?}"
    );
    assert!(!trials[1].contains("lineage"), "{trials:?}");
    assert!(
        trials[0].contains("name=vmvx_00000000T0003Z_XB_r03"),
        "a name still ends the line: {trials:?}"
    );
    assert_eq!(
        bench.read_fake("inputs.log"),
        [
            "1008 3 plan override trigger runner",
            "1007 3 plan override trigger runner"
        ]
    );
}

// one `modes` line per start, and HS_READY twice over a prepare and a slice.

#[test]
fn hs_ready_is_printed_once_by_a_make_and_once_by_a_chained_slice() {
    let bench = Bench::new();
    bench.write_fake("modes", &["", "chain_stop"]);
    let name = "vmvx_00000000T0001Z_XB_r01";
    let make = bench.start(&c1_start(name));
    let mut conn = make.accept();
    let stop = read_msg(&mut conn).unwrap();
    send(&mut conn, &Message::answer(Kind::Shutdown, &stop));
    let make_ready = make.uart_count("HS_READY");
    assert_eq!(make.finish().code(), Some(0));

    let c1 = bench.checkpoint_c1("c1");
    let slice = bench.start(&Start {
        name: "vmvx_00000000T0002Z_XB_r02",
        restore: Some((&c1, 1)),
        seed: "1007",
        job: "2",
    });
    let mut conn = resume_first_stop(&slice, 1);
    let second = read_msg(&mut conn).unwrap();
    send(&mut conn, &Message::answer(Kind::Shutdown, &second));
    let slice_ready = slice.uart_count("HS_READY");
    assert_eq!(slice.finish().code(), Some(0));

    assert_eq!((make_ready, slice_ready), (1, 1));
}
