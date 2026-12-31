//! The control endpoint's chain mode (the chain design), against a hand-driven peer that plays the VM
//! program's part. A chained restore is resumed as a plain one is, but the connection stays open for the VM's second stop.
//!
//! The second READY at `stop_seq + 1` is this crate's reading of dhyve source nobody has run (a restore sets
//! `next_stop_seq = stop_seq + 1`); the peer here plays that reading and nothing measured.
#[path = "common/scratch.rs"]
mod scratch;
use hairspring_dhyve::director::{
    ChainOutcome, CloseWhy, ControlError, Director, DirectorSpec, Mode, OnReady, Progress, Report,
    ResumeResult,
};
use hairspring_dhyve::runlog::{connect_text, stop_text, RestoreScanKeys};
use hairspring_dhyve::wire::{Kind, Message, SIZE};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

static NEXT: AtomicU32 = AtomicU32::new(0);
const SECOND_SEQ: u64 = 4;
const SECOND_BRANCH: u64 = 2000;
/// The second-stop deadline of every test that is not about the deadline: generous, because it counts from the endpoint's
/// start and a loaded machine can be slow to run the peer.
const SECOND_LIMIT: Duration = Duration::from_secs(5);
/// The deadline of the one test that waits for it to pass.
const SHORT_LIMIT: Duration = Duration::from_millis(300);

struct Env {
    dir: PathBuf,
    second_limit: Duration,
}

impl Env {
    /// A scratch directory under the target directory; its name is short because a Unix socket path must fit an address.
    fn new() -> Env {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = scratch::scratch_dir(
            Path::new(env!("CARGO_TARGET_TMPDIR")),
            &format!("hs-d{:x}_{n}", std::process::id()),
        );
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let env = Env {
            dir,
            second_limit: SECOND_LIMIT,
        };
        assert!(
            env.sock().as_os_str().len() <= scratch::MAX_SOCKET,
            "scratch path too long"
        );
        env
    }

    fn with_short_limit(mut self) -> Env {
        self.second_limit = SHORT_LIMIT;
        self
    }

    fn sock(&self) -> PathBuf {
        self.dir.join("s")
    }

    fn log(&self) -> PathBuf {
        self.dir.join("run.log")
    }

    fn write_log(&self, lines: &[String]) {
        let text: String = lines
            .iter()
            .enumerate()
            .map(|(i, l)| format!("[det_counter={}] {l}\n", i + 1))
            .collect();
        std::fs::write(self.log(), text).unwrap();
    }

    /// The log of a restore that took its resume and then stopped a second time, held.
    fn log_through_second_stop(&self) -> Vec<String> {
        let mut lines = self.log_to_connect();
        lines.push(stop_text(SECOND_SEQ, SECOND_BRANCH));
        lines
    }

    fn log_to_connect(&self) -> Vec<String> {
        vec![
            stop_text(3, 1000),
            "VMEXIT reason=DEBUG(21) rip=0xabc".to_string(),
            "VTIME 0 -> 5 (+1000 branches)".to_string(),
            connect_text(&self.sock().display().to_string()),
        ]
    }

    fn spec(&self, mode: Mode) -> DirectorSpec {
        DirectorSpec {
            sock_path: self.sock(),
            mode,
            run_log: self.log(),
            restore: Some(RestoreScanKeys {
                kind: hairspring_dhyve::wire::Kind::Ready,
                stop_seq: 3,
                branch_count: 1000,
                vtime_ns: 5,
                vcpu_id: 2,
                rip: Some(0xabc),
                sock: self.sock().display().to_string(),
            }),
            connect_wait: Duration::from_millis(400),
            resume_limit: Duration::from_millis(300),
            resume_poll: Duration::from_millis(5),
            shutdown_delay: Duration::from_millis(10),
            branch_target: 4_000_000_000,
            second_stop_limit: self.second_limit,
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn first_ready() -> Message {
    Message {
        kind: Kind::Ready.code(),
        stop_seq: 3,
        branch_count: 1000,
        vtime_ns: 5,
        arg0: 9,
        vcpu_id: 2,
        ..Message::default()
    }
}

fn second_ready() -> Message {
    Message {
        stop_seq: SECOND_SEQ,
        branch_count: SECOND_BRANCH,
        vtime_ns: 6,
        ..first_ready()
    }
}

fn connect(env: &Env) -> UnixStream {
    for _ in 0..200 {
        if let Ok(s) = UnixStream::connect(env.sock()) {
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            return s;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the endpoint never listened");
}

fn send(peer: &mut UnixStream, m: &Message) {
    peer.write_all(&m.encode()).unwrap();
}

/// What the peer read back: `None` at end of stream or when nothing came in time.
fn answer(peer: &mut UnixStream) -> Option<Message> {
    let mut buf = [0u8; SIZE];
    peer.read_exact(&mut buf).ok()?;
    Some(Message::decode(&buf).unwrap())
}

fn settle(director: &Director) {
    while !director.is_finished() {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(20));
}

/// A callback that records the `stop_seq` of each call and says `result`.
fn recording(result: Result<(), String>) -> (OnReady, Arc<Mutex<Vec<u64>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    (
        Box::new(move |e| {
            log.lock().unwrap().push(e.stop_seq);
            result.clone()
        }),
        seen,
    )
}

/// Starts a chain endpoint over `lines`, resumes the first stop and returns the peer (the RESUME already read).
fn resumed(env: &Env, lines: &[String]) -> (Director, UnixStream, Arc<Mutex<Vec<u64>>>) {
    env.write_log(lines);
    let (callback, seen) = recording(Ok(()));
    let director = Director::start(env.spec(Mode::Chain), callback).unwrap();
    let mut peer = connect(env);
    send(&mut peer, &first_ready());
    let resume = answer(&mut peer).expect("RESUME");
    assert_eq!(resume.kind(), Some(Kind::Resume));
    assert_eq!((resume.stop_seq, resume.vcpu_id), (3, 2));
    (director, peer, seen)
}

#[test]
fn chain_answers_the_replayed_ready_with_resume_and_keeps_the_socket_open() {
    let env = Env::new();
    let (director, mut peer, _) = resumed(&env, &env.log_through_second_stop());
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !director.is_finished(),
        "the endpoint waits for the second stop"
    );
    send(&mut peer, &second_ready());
    assert!(
        answer(&mut peer).is_some(),
        "a second message was still read and answered"
    );
    let report = director.finish(&env.sock());
    assert_eq!(report.resume, ResumeResult::Seen);
}

#[test]
fn chain_takes_the_second_ready_runs_the_callback_once_then_shutdown() {
    let env = Env::new();
    let (director, mut peer, seen) = resumed(&env, &env.log_through_second_stop());
    send(&mut peer, &second_ready());
    let shutdown = answer(&mut peer).unwrap();
    assert_eq!(shutdown.kind(), Some(Kind::Shutdown));
    assert_eq!((shutdown.stop_seq, shutdown.vcpu_id), (SECOND_SEQ, 2));
    settle(&director);
    assert_eq!(director.progress(), Progress::Done);
    let report = director.finish(&env.sock());
    assert_eq!(
        *seen.lock().unwrap(),
        vec![SECOND_SEQ],
        "once, at the second stop"
    );
    assert_eq!(report.ready, 2);
    assert_eq!(
        report.ready_event,
        Some(first_ready()),
        "the first READY stays the ready event"
    );
    assert_eq!(report.second_event, Some(second_ready()));
    assert!(report.shutdown_sent && report.error.is_none());
    assert_eq!(report.held, Some(true));
    assert_eq!(report.close, Some(CloseWhy::Delay));
    assert_eq!(report.chain, Some(ChainOutcome::ShutDown));
    assert_eq!(report.stopped, 0);
}

#[test]
fn chain_second_ready_with_the_wrong_stop_seq_gets_no_shutdown_and_no_callback() {
    // Exactly `keys.stop_seq + 1` is the only accepted value: the same stop, one too far, and one behind.
    for wrong in [3, 5, 2, 9] {
        let env = Env::new();
        let (director, mut peer, seen) = resumed(&env, &env.log_through_second_stop());
        send(
            &mut peer,
            &Message {
                stop_seq: wrong,
                ..second_ready()
            },
        );
        assert!(
            answer(&mut peer).is_none(),
            "{wrong}: no SHUTDOWN, the socket closes"
        );
        settle(&director);
        assert_eq!(director.progress(), Progress::Failed);
        let report = director.finish(&env.sock());
        assert!(seen.lock().unwrap().is_empty(), "{wrong}: no callback");
        assert!(!report.shutdown_sent);
        assert_eq!(report.chain, Some(ChainOutcome::WrongSeq), "{wrong}");
        assert_eq!(report.close, Some(CloseWhy::Other));
    }
}

#[test]
fn chain_second_stop_that_is_not_held_is_closed_not_held() {
    let env = Env::new();
    let mut lines = env.log_through_second_stop();
    lines.push("VMEXIT reason=HLT".to_string());
    let (director, mut peer, seen) = resumed(&env, &lines);
    send(&mut peer, &second_ready());
    assert!(answer(&mut peer).is_none(), "no SHUTDOWN");
    let report = director.finish(&env.sock());
    assert_eq!(report.held, Some(false));
    assert_eq!(report.close, Some(CloseWhy::NotHeld));
    assert_eq!(report.chain, Some(ChainOutcome::NotHeld));
    assert!(!report.shutdown_sent);
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "the checkpoint was asked for before the held check"
    );
}

#[test]
fn chain_callback_failure_closes_incomplete_with_no_shutdown() {
    let env = Env::new();
    env.write_log(&env.log_through_second_stop());
    let (callback, _) = recording(Err("files not settled".to_string()));
    let director = Director::start(env.spec(Mode::Chain), callback).unwrap();
    let mut peer = connect(&env);
    send(&mut peer, &first_ready());
    assert!(answer(&mut peer).is_some());
    send(&mut peer, &second_ready());
    assert!(answer(&mut peer).is_none());
    let report = director.finish(&env.sock());
    assert_eq!(
        report.callback_failure.as_deref(),
        Some("files not settled")
    );
    assert_eq!(report.close, Some(CloseWhy::Incomplete));
    assert_eq!(report.chain, Some(ChainOutcome::CallbackFailed));
    assert!(!report.shutdown_sent);
}

#[test]
fn chain_stopped_event_is_answered_shutdown_and_counted() {
    let stopped = Message {
        kind: Kind::Stopped.code(),
        stop_seq: 8,
        vcpu_id: 1,
        ..Message::default()
    };
    // After the RESUME.
    let env = Env::new();
    let (director, mut peer, seen) = resumed(&env, &env.log_to_connect());
    send(&mut peer, &stopped);
    let shutdown = answer(&mut peer).unwrap();
    assert_eq!(
        (shutdown.kind(), shutdown.stop_seq, shutdown.vcpu_id),
        (Some(Kind::Shutdown), 8, 1)
    );
    settle(&director);
    assert_eq!(director.progress(), Progress::Failed);
    let report = director.finish(&env.sock());
    assert_eq!(report.stopped, 1);
    assert_eq!(report.chain, Some(ChainOutcome::Stopped));
    assert!(seen.lock().unwrap().is_empty());
    // Before the RESUME, as a restore does.
    let env = Env::new();
    env.write_log(&[stop_text(3, 1000)]);
    let (callback, _) = recording(Ok(()));
    let director = Director::start(env.spec(Mode::Chain), callback).unwrap();
    let mut peer = connect(&env);
    send(&mut peer, &stopped);
    assert_eq!(answer(&mut peer).unwrap().kind(), Some(Kind::Shutdown));
    let report = director.finish(&env.sock());
    assert_eq!(report.stopped, 1);
    assert!(report.second_event.is_none());
}

#[test]
fn chain_second_ready_that_arrives_while_the_log_is_scanned_is_not_dropped() {
    let env = Env::new();
    // The log shows the stop and the skipped lines but not yet the connect line.
    let early: Vec<String> = env.log_to_connect()[..3].to_vec();
    let (director, mut peer, seen) = resumed(&env, &early);
    send(&mut peer, &second_ready());
    std::thread::sleep(Duration::from_millis(60));
    env.write_log(&env.log_through_second_stop());
    let shutdown = answer(&mut peer).expect("the held second READY was answered");
    assert_eq!(
        (shutdown.kind(), shutdown.stop_seq),
        (Some(Kind::Shutdown), SECOND_SEQ)
    );
    let report = director.finish(&env.sock());
    assert_eq!(*seen.lock().unwrap(), vec![SECOND_SEQ]);
    assert_eq!(report.chain, Some(ChainOutcome::ShutDown));
    assert_eq!(report.ready, 2);
}

#[test]
fn chain_vm_that_closes_before_its_second_stop_is_lost_and_no_checkpoint_is_asked_for() {
    let env = Env::new();
    let (director, peer, seen) = resumed(&env, &env.log_to_connect());
    drop(peer);
    let report = director.finish(&env.sock());
    assert!(
        matches!(report.error, Some(ControlError::Lost(_))),
        "{:?}",
        report.error
    );
    assert!(seen.lock().unwrap().is_empty());
    assert!(report.second_event.is_none() && !report.shutdown_sent);
}

#[test]
fn restore_mode_is_unchanged_a_second_ready_is_not_answered_and_the_socket_closes() {
    let env = Env::new();
    env.write_log(&env.log_through_second_stop());
    let (callback, seen) = recording(Ok(()));
    let director = Director::start(env.spec(Mode::Restore), callback).unwrap();
    let mut peer = connect(&env);
    send(&mut peer, &first_ready());
    assert_eq!(answer(&mut peer).unwrap().kind(), Some(Kind::Resume));
    assert!(
        answer(&mut peer).is_none(),
        "the endpoint closes at the connect line"
    );
    let report = director.finish(&env.sock());
    assert_eq!(report.close, Some(CloseWhy::Seen));
    assert_eq!((report.ready, report.chain), (1, None));
    assert!(report.second_event.is_none() && seen.lock().unwrap().is_empty());
}

#[test]
fn chain_with_no_second_stop_by_its_deadline_is_closed_at_the_limit_as_no_second_stop() {
    let env = Env::new().with_short_limit();
    let (director, mut peer, seen) = resumed(&env, &env.log_to_connect());
    assert!(
        answer(&mut peer).is_none(),
        "closed at the deadline, with nothing sent"
    );
    settle(&director);
    assert_eq!(director.progress(), Progress::Failed);
    let report = director.finish(&env.sock());
    assert_eq!(report.chain, Some(ChainOutcome::NoSecondStop));
    assert_eq!(report.close, Some(CloseWhy::Limit));
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn chain_vm_that_exits_with_no_second_stop_is_an_exited_close() {
    let env = Env::new();
    let (director, mut peer, _) = resumed(&env, &env.log_to_connect());
    director.vm_exited();
    assert!(answer(&mut peer).is_none());
    let report = director.finish(&env.sock());
    assert_eq!(report.chain, Some(ChainOutcome::NoSecondStop));
    assert_eq!(report.close, Some(CloseWhy::Exited));
}

#[test]
fn chain_says_it_is_saving_while_its_callback_runs_and_not_before_or_after() {
    let env = Env::new();
    env.write_log(&env.log_through_second_stop());
    let (started_tx, started_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let callback: OnReady = Box::new(move |_| {
        started_tx.send(()).unwrap();
        let _ = go_rx.lock().unwrap().recv();
        Ok(())
    });
    let director = Director::start(env.spec(Mode::Chain), callback).unwrap();
    let mut peer = connect(&env);
    assert!(!director.saving());
    send(&mut peer, &first_ready());
    assert!(answer(&mut peer).is_some());
    send(&mut peer, &second_ready());
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(director.saving(), "a kill now would land inside the save");
    go_tx.send(()).unwrap();
    assert_eq!(answer(&mut peer).unwrap().kind(), Some(Kind::Shutdown));
    let report: Report = director.finish(&env.sock());
    assert_eq!(report.chain, Some(ChainOutcome::ShutDown));
}

#[test]
fn chain_that_saw_the_resume_late_is_closed_at_the_limit_and_asks_for_no_second_stop() {
    let env = Env::new();
    // No connect line ever: the resume was not seen by the limit.
    env.write_log(&[stop_text(3, 1000)]);
    let (callback, seen) = recording(Ok(()));
    let director = Director::start(env.spec(Mode::Chain), callback).unwrap();
    let mut peer = connect(&env);
    send(&mut peer, &first_ready());
    assert!(answer(&mut peer).is_some());
    assert!(answer(&mut peer).is_none());
    let report = director.finish(&env.sock());
    assert_eq!(report.close, Some(CloseWhy::Limit));
    assert!(matches!(report.resume, ResumeResult::Unseen(_)));
    assert_eq!(report.chain, None);
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_long_target_directory_falls_back_to_a_short_scratch_path_and_a_short_one_is_kept() {
    let long = Path::new("/a/very/long/target/directory/name/that/goes/on/and/on/and/on/and/on/and/on/and/on/and/on/tmp");
    let fallback = scratch::scratch_dir(long, "hs-x1");
    assert_eq!(fallback, Path::new("/tmp/hs-x1"));
    let short = Path::new("/work/target/tmp");
    assert_eq!(scratch::scratch_dir(short, "hs-x1"), short.join("hs-x1"));
}
