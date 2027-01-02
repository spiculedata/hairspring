//! The fake `bhyve`: connects to the control socket it is given and plays a VM's part, as scripted by the `modes` file.
//!
//! Words a start can be given: `no_connect`, `drop_before_ready`, `no_ready`, `not_held`, `shutdown_exit=N`, `count=N`, `began_early` (the guest's first exit is logged before the connect line),
//! `no_start_lines` (neither line is logged) (make runs);
//! `stale_stop`, `other_line`, `no_skipped_lines`, `rip_mismatch`, `drop_after_resume`, `limit_open`, `limit_log`, `limit_exit4`, `exit_then_spin`, `exit_halt`, `exit_status_differs`, `limit_cut`, `halt_end`, `limit_noise`, `armed_off`, `stop_logged`,
//! `wrong_stop` (after its guest's lines the VM says that it did not stop where it was told to, and ends by status 6), `wrong_stop_quiet` (the status
//! alone), `vm_status=N` (the status of a VM whose guest made its exit call),
//! `guest_ms=N`, `log_overrun`, `hang`, `no_uart`, `empty_uart`, `no_exit`, `no_exit_from=N`, `exit=N`, `signal=N` (restore runs).
//!
//! Every start leaves a socket named for the VM in the rig's `run-dir` (and does not remove it), and writes the warnings an
//! unprivileged `bhyve` writes to its standard error: sixty-four `/dev/pci` ones and one about the LPC, in the words and
//! the count the real one was seen to write. Each start also appends `<name> leader=<true|false>` to `groups.log`: whether
//! it leads its own process group. `ignore_term` makes the start ignore SIGTERM.
//!
//! Every start appends `<name> seed=<n> job=<n>` to `starts.log`. `slow_start=MS` (any run) waits that long before it registers and connects.
//!
//! User-program words (see `user`): `user` (make runs) logs the image and prints the user guest's line and its image line
//! (`img_features=1b|both` and `img_off=rng,phase` change what the image line says, `no_image_line` leaves it out);
//! `launch_fail_unpack` (make runs) prints the guest's own refusal of a tree that did not unpack whole;
//! `unpack_fail` (make runs) prints the kernel's line for an archive it could not unpack; `launch_fail`
//! (make runs) prints a launch-failure line and does not report ready; `events_hang` (restore runs) prints the scripted
//! lines, with no exit report, and holds until destroyed.
//!
//! `final_regs=HEX`, `final_mem=HEX`, `final_devices=HEX` and `branches=N` (restore runs) change what the log of a normal exit
//! says of the VM's final state.
//!
//! `exit_past_log_bound` (restore runs) writes more run-log output than any bound in one write after the exit report.
//!
//! Chain words (restore runs): `chain_stop` makes the restored VM stop a second time after its connect line,
//! with a READY at `stop_seq + 1`, then wait for SHUTDOWN (`shutdown_exit=N` as for a make). Its variants are
//! `chain_early` (the READY goes before the connect line is logged), `chain_late` (after a delay), `chain_never` (no
//! second stop; the VM holds until destroyed), `chain_drop` (the VM closes the socket after the connect line), `chain_stuck` (the VM does not exit after SHUTDOWN); `tamper_c1` (a restore of c2 appends to c1's memory file), `chain_wrong_seq` (`stop_seq + 5`), `chain_not_held` (a det line follows the
//! stop line) and `chain_stopped` (a STOPPED event in place of the READY). `second_exit4` and `second_sigpipe` make a
//! VM whose Director has closed the socket write its second READY into it and end by status 4 or by SIGPIPE.
//!
//! `fence_stop` is a VM that reaches the branch count it was given: the fence exit, the state files and their hashes, then a
//! STOPPED at that count (kind 2) in place of the second READY; the other chain words shape it too. `rip=N`, `rcx=N`, `r14=N` and `cs=N`
//! (decimal) are what its register file says; `events=NAME` takes the guest's lines from another file.
//!
//! These encode a reading of source nobody has run, not a measurement: that the second READY carries `stop_seq + 1`
//! (`next_stop_seq = stop_seq + 1` on a restore), that a write into a closed socket ends by status 4 or by SIGPIPE
//! (there is no SIGPIPE guard in the source read, so the process may die by the signal), that a second READY can come
//! before the connect line is logged (`chain_early`; not checked against dhyve), and, in `ctl`, that the save of a
//! restored VM completes and writes a second-generation checkpoint.
use super::scenario::{environment_ok, Fake};
use super::{timeline, user};
use hairspring_dhyve::ckptmeta::restored_rip;
use hairspring_dhyve::middle_stop::StopRegs;
use hairspring_dhyve::runlog::{connect_text, stop_text, stop_text_of};
use hairspring_dhyve::vmname::VmName;
use hairspring_dhyve::wire::{Kind, Message, RESUME_BRANCH_TARGET, SIZE};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

const WAIT_FOR_PEER: Duration = Duration::from_secs(20);
const IDLE_STEP: Duration = Duration::from_millis(20);
/// How long a VM writing into a socket its peer has shut down waits for the peer to drop it.
const CLOSED_SOCKET_WAIT: Duration = Duration::from_secs(3);
/// Longer than any test's limits together, also on a loaded machine: one that ended by itself first would look destroyed.
const IGNORE_DESTROY_FOR: Duration = Duration::from_secs(20);
/// What a hostile guest makes the VM log: option-like words, an escape sequence and bytes that are not text.
const HOSTILE: &[u8] = b"deterministic.seed=1 \x1b[31mred\x1b[0m \xff\xfe -o x=y";
/// What the fake's guest writes to `run.log` in one go when told to overrun.
const OVERRUN_BYTES: usize = 1 << 20;
/// The second stop's branch count: not the first stop's, so that a restore told it is a restore of another checkpoint.
const CHAIN_BRANCH: u64 = 421_000;
const CHAIN_VTIME_NS: u64 = 888;
/// How long `chain_late` waits before the second stop, and how long `chain_early` leaves between its READY and the
/// connect line, so that a test can see the order.
const CHAIN_LATE_FOR: Duration = Duration::from_millis(300);
const CHAIN_EARLY_GAP: Duration = Duration::from_millis(200);
/// The chain words that make a restored VM stop a second time.
const CHAIN_WORDS: [&str; 10] = [
    "fence_stop",
    "chain_stuck",
    "chain_drop",
    "chain_stop",
    "chain_early",
    "chain_late",
    "chain_wrong_seq",
    "chain_not_held",
    "chain_stopped",
    "chain_never",
];
/// The signal number of SIGPIPE, and the disposition that restores its default action.
const SIGPIPE: i32 = 13;
const SIG_DFL: usize = 0;
/// A stop the make run reports.
const MAKE_STOP: Message = Message {
    kind: 1,
    stop_seq: 1,
    branch_count: 395_000,
    vtime_ns: 777,
    probe_id: 0,
    arg0: 0,
    arg1: 0,
    arg2: 0,
    vcpu_id: 0,
};

extern "C" {
    fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
    fn signal(sig: i32, handler: usize) -> usize;
    fn raise(sig: i32) -> i32;
}

pub(super) struct Parsed {
    options: BTreeMap<String, String>,
    pub(super) fwcfg: BTreeMap<String, String>,
    pub(super) restore: Option<String>,
    core: String,
    pub(super) name: String,
}

fn parse(args: &[String]) -> Option<Parsed> {
    let mut p = Parsed {
        options: BTreeMap::new(),
        fwcfg: BTreeMap::new(),
        restore: None,
        // Where the real program puts the guest's processor when it is not told.
        core: "0".to_string(),
        name: args.last()?.clone(),
    };
    let mut i = 0;
    while i + 1 < args.len() {
        let value = &args[i + 1];
        match args[i].as_str() {
            "-o" => {
                let (k, v) = value.split_once('=')?;
                p.options.insert(k.to_string(), v.to_string());
            }
            "-f" => {
                let rest = value.strip_prefix("name=opt/hs/")?;
                let (field, file) = rest.split_once(",file=")?;
                p.fwcfg.insert(field.to_string(), file.to_string());
            }
            "-r" => p.restore = Some(value.clone()),
            "-p" => p.core = value.strip_prefix("0:")?.to_string(),
            _ => {}
        }
        i += 2;
    }
    Some(p)
}

/// The branch count the restore's `deterministic.max_branches` arms the fence at; the default when it is not given.
pub(super) fn fence_target(p: &Parsed) -> u64 {
    p.options
        .get("deterministic.max_branches")
        .and_then(|v| v.parse().ok())
        .unwrap_or(RESUME_BRANCH_TARGET)
}

pub(super) struct Vm<'a> {
    pub(super) fake: &'a Fake,
    pub(super) words: Vec<String>,
    pub(super) p: Parsed,
    counter: u32,
}

/// `key=N` as a 64-bit number, for the words whose value is a branch count.
pub(super) fn big_word_value(words: &[String], key: &str) -> Option<u64> {
    words
        .iter()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
        .and_then(|v| v.parse().ok())
}

/// `key=text`, for the words whose value is a name.
fn word_text<'a>(words: &'a [String], key: &str) -> Option<&'a str> {
    words
        .iter()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
}

pub(super) fn word_value(words: &[String], key: &str) -> Option<i32> {
    words
        .iter()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
        .and_then(|v| v.parse().ok())
}

impl Vm<'_> {
    pub(super) fn has(&self, word: &str) -> bool {
        self.words.iter().any(|w| w == word)
    }

    pub(super) fn det(&mut self, text: &str) {
        self.counter += 1;
        eprintln!("[det_counter={}] {text}", self.counter);
    }

    fn fill_log(&mut self) {
        for _ in 0..8 * 1024 {
            self.det("VMEXIT reason=INOUT(0) rip=0xffffffff812f0666");
        }
    }

    fn option(&self, key: &str) -> &str {
        self.p.options.get(key).map_or("", String::as_str)
    }

    pub(super) fn uart(&self) -> PathBuf {
        PathBuf::from(self.option("dhyve.director.uart_log"))
    }

    fn uart_line(&self, text: &str) {
        if self.has("no_uart") || self.has("uart_fifo") {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.uart())
        {
            let _ = writeln!(f, "{text}");
        }
    }

    fn touch_uart(&self) {
        let uart = self.uart();
        if self.has("uart_link") {
            let real = uart.with_file_name("real-uart");
            let _ = std::fs::write(&real, b"");
            let _ = std::os::unix::fs::symlink(&real, &uart);
            return;
        }
        if self.has("uart_fifo") {
            if let Ok(c) = std::ffi::CString::new(uart.display().to_string()) {
                // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
                unsafe {
                    mkfifo(c.as_ptr(), 0o600);
                }
            }
            return;
        }
        if !self.has("no_uart") {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.uart());
        }
    }

    /// Writes a det line holding raw bytes, as the VM writes the guest's serial text into its log.
    fn det_raw(&mut self, text: &[u8]) {
        self.counter += 1;
        let mut line = format!("[det_counter={}] ", self.counter).into_bytes();
        line.extend_from_slice(text);
        line.push(b'\n');
        let _ = std::io::stderr().write_all(&line);
    }

    pub(super) fn idle_until_destroyed(&self) -> i32 {
        if self.has("ignore_destroy") {
            // A VM that does not go when it is destroyed. It ends by itself after a short while, so a test leaves nothing.
            sleep(IGNORE_DESTROY_FOR);
            return 0;
        }
        while self.fake.exists(&self.p.name) {
            sleep(IDLE_STEP);
        }
        0
    }

    /// The real `bhyve` exits and leaves its VM registered until a destroy removes it.
    /// With the word `unregister_on_exit` the VM goes when its process does, whatever a destroy says.
    fn finish(&self, code: i32) -> i32 {
        if self.has("unregister_on_exit") {
            self.fake.unregister(&self.p.name);
        }
        code
    }
}

/// How long the fake keeps trying the control socket; longer than any test's connect limit that is not testing the limit.
const CONNECT_RETRY_FOR: Duration = Duration::from_secs(60);

fn connect(path: &str) -> Option<UnixStream> {
    let started = Instant::now();
    while started.elapsed() < CONNECT_RETRY_FOR {
        if let Ok(s) = UnixStream::connect(path) {
            let _ = s.set_read_timeout(Some(WAIT_FOR_PEER));
            return Some(s);
        }
        sleep(Duration::from_millis(10));
    }
    None
}

pub(super) fn recv(conn: &mut UnixStream) -> Option<Message> {
    let mut buf = [0u8; SIZE];
    conn.read_exact(&mut buf).ok()?;
    Message::decode(&buf).ok()
}

pub(super) fn send(conn: &mut UnixStream, m: &Message) {
    let _ = conn.write_all(&m.encode());
}

/// How many `/dev/pci` warnings an unprivileged `bhyve` writes.
const PCI_WARNINGS: usize = 64;

/// Leaves the socket the real `bhyve` makes for its VM in the socket directory, and does not remove it.
fn leave_socket(fake: &Fake, name: &str) {
    if let Some(dir) = fake.run_dir() {
        drop(std::os::unix::net::UnixListener::bind(dir.join(name)));
    }
}

extern "C" {
    fn getpgrp() -> i32;
}

/// Whether this process is the leader of its own process group (its group id is its own id).
fn leads_its_group() -> bool {
    // SAFETY: `getpgrp` takes no arguments and cannot fail.
    unsafe { getpgrp() == std::process::id() as i32 }
}

/// What an unprivileged `bhyve` writes to its standard error for the devices it may not open.
fn write_unprivileged_warnings() {
    for _ in 0..PCI_WARNINGS {
        eprintln!("bhyve: failed to open /dev/pci: Permission denied");
    }
    eprintln!("bhyve: pci_lpc_get_sel: Unable to find host selector of LPC bridge.");
}

/// Runs one start of the fake `bhyve`; returns its exit status.
pub fn run(fake: &Fake, args: &[String]) -> i32 {
    fake.log_call(&format!("bhyve {}", args.last().map_or("", String::as_str)));
    // The unit separator, because one argument (the kernel command line) holds spaces.
    fake.append("args.log", &args.join("\u{1f}"));
    if let Err(why) = environment_ok(fake) {
        eprintln!("{why}");
        return 70;
    }
    let Some(p) = parse(args) else {
        eprintln!("bad arguments");
        return 64;
    };
    if VmName::parse(&p.name).is_none()
        || p.fwcfg.len()
            != 6 + ["ask", "faults", "look"]
                .iter()
                .filter(|f| p.fwcfg.contains_key(**f))
                .count()
    {
        eprintln!("bad name or input files");
        return 64;
    }
    fake.log_call(&format!("guest core {}", p.core));
    // Every start, whatever it goes on to do, says which seed and job its input files hold.
    let number = |field: &str| {
        p.fwcfg
            .get(field)
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| t.trim().parse::<u64>().ok())
            .map_or_else(|| "?".to_string(), |n| n.to_string())
    };
    fake.append(
        "starts.log",
        &format!("{} seed={} job={}", p.name, number("seed"), number("job")),
    );
    let mut words = fake.mode_words();
    if p.restore.is_some() {
        words.extend(fake.seed_words(&number("seed"), &p.core));
    }
    if let Some(ms) = word_value(&words, "slow_start").and_then(|n| u64::try_from(n).ok()) {
        // A VM that takes this long to start before it connects.
        sleep(Duration::from_millis(ms));
    }
    if words.iter().any(|w| w == "ignore_term") {
        const SIGTERM: i32 = 15;
        const SIG_IGN: usize = 1;
        // SAFETY: `signal` is given a signal number and the constant that means "ignore"; no memory is shared.
        unsafe {
            signal(SIGTERM, SIG_IGN);
        }
    }
    fake.append(
        "groups.log",
        &format!("{} leader={}", p.name, leads_its_group()),
    );
    write_unprivileged_warnings();
    leave_socket(fake, &p.name);
    let existed = fake.register(&p.name);
    if p.restore.is_some() {
        fake.append("restored", &p.name);
    }
    let mut vm = Vm {
        fake,
        words,
        p,
        counter: 0,
    };
    if existed {
        fake.log_call(&format!("reused {}", vm.p.name));
        eprintln!("the name exists");
        return 71;
    }
    if vm.has("no_connect") {
        vm.touch_uart();
        let code = vm.idle_until_destroyed();
        return vm.finish(code);
    }
    let Some(mut conn) = connect(vm.option("dhyve.director.control")) else {
        eprintln!("no control socket");
        return vm.finish(69);
    };
    let code = if vm.p.restore.is_some() {
        restore(&mut vm, &mut conn)
    } else {
        make(&mut vm, &mut conn)
    };
    vm.finish(code)
}

/// The four state files a VM writes, each a few bytes, so a record can say their sizes.
fn write_state_files(vm: &Vm) {
    for key in [
        "deterministic.state_manifest",
        "deterministic.state_regs",
        "deterministic.state_mem",
        "deterministic.state_devices",
    ] {
        let _ = std::fs::write(vm.option(key), b"0123456789abcdef");
    }
}

fn make(vm: &mut Vm, conn: &mut UnixStream) -> i32 {
    vm.touch_uart();
    // The order that real logs show: connected, then the guest's first exit. `began_early` is the other order, `no_start_lines` a log
    // that shows neither.
    let connected = connect_text(vm.option("dhyve.director.control"));
    let exit = "VMEXIT reason=INOUT(0) rip=0x4dfee48".to_string();
    if vm.has("began_early") {
        vm.det(&exit);
        sleep(Duration::from_millis(100));
        vm.det(&connected);
    } else if !vm.has("no_start_lines") {
        vm.det(&connected);
        vm.det(&exit);
    }
    write_state_files(vm);
    if vm.has("rdrand_warning") {
        eprintln!("RDRAND exit not supported");
    }
    vm.uart_line("boot line");
    if vm.has("user") || vm.has("launch_fail") {
        user::log_image(vm.fake, vm.option("linux.initrd"));
    }
    if vm.has("unpack_fail") {
        vm.uart_line("Initramfs unpacking failed: write error");
    }
    if vm.has("user") {
        vm.uart_line("HS_USER_GUEST 1");
        if !vm.has("no_image_line") {
            vm.uart_line(&user::image_line(&vm.words));
        }
    }
    if vm.has("launch_fail") {
        vm.uart_line("HS_LAUNCH_FAIL check 2");
        // The real guest does not always end the VM after this line.
        while vm.has("launch_hang") && vm.fake.exists(&vm.p.name) {
            sleep(Duration::from_millis(50));
        }
        return 0;
    }
    if user::is_ready_image(vm.fake) {
        for line in vm.fake.read("pre_ready_events").lines() {
            vm.uart_line(line);
        }
        if let Some(stage) = word_text(&vm.words, "ready_fail") {
            let n = word_value(&vm.words, "ready_fail_n").unwrap_or(0);
            vm.uart_line(&format!("HS_LAUNCH_FAIL {stage} {n}"));
            return 0;
        }
        if vm.has("never_ready") {
            // A program that only waits still makes the VM log its timer: `log_fills` is that log passing its bound.
            if vm.has("log_fills") {
                vm.fill_log();
            }
            if vm.has("console_fills") {
                for _ in 0..4 * 1024 {
                    vm.uart_line("O still loading the price list");
                }
            }
            vm.idle_until_destroyed();
            // `late_ready`: the program says `ready` while the host is already ending the VM.
            if !vm.has("late_ready") {
                return 0;
            }
        }
        // A start that writes as much as `log_fills` and then says `ready`, long enough after for the host to look at the log.
        if vm.has("slow_start_log") {
            vm.fill_log();
            sleep(Duration::from_millis(500));
        }
    }
    if vm.has("launch_fail_unpack") {
        vm.uart_line("HS_USER_GUEST 1");
        vm.uart_line("HS_LAUNCH_FAIL unpack 0");
        return 0;
    }
    vm.uart_line("HS_READY");
    if vm.has("drop_before_ready") {
        return 0;
    }
    vm.det("VTIME_INIT");
    // `count=N` (make runs): the branch count of the guest's ready stop, which a real start of a long program has well past 2^32.
    let stop = Message {
        branch_count: big_word_value(&vm.words, "count").unwrap_or(MAKE_STOP.branch_count),
        ..MAKE_STOP
    };
    vm.det(&stop_text(stop.stop_seq, stop.branch_count));
    if vm.has("timeline") {
        timeline::made(vm, stop.branch_count);
    }
    if vm.has("not_held") {
        vm.det("VMEXIT reason=HLT");
    }
    if vm.has("no_ready") {
        return vm.idle_until_destroyed();
    }
    send(conn, &stop);
    match recv(conn) {
        Some(m)
            if m.kind() == Some(Kind::Shutdown)
                && m.stop_seq == MAKE_STOP.stop_seq
                && m.vcpu_id == MAKE_STOP.vcpu_id =>
        {
            word_value(&vm.words, "shutdown_exit").unwrap_or(0)
        }
        Some(_) => 65,
        None => 4,
    }
}

fn keys_of(vm: &Vm) -> Option<Message> {
    let get = |k: &str| {
        vm.option(&format!("dhyve.director.restore.{k}"))
            .parse::<u64>()
            .ok()
    };
    // As `director_runtime_restore_stop` reads it: a save at a branch count is replayed as a STOPPED.
    let kind = if vm.option("dhyve.director.restore.kind") == "fence" {
        Kind::Stopped
    } else {
        Kind::Ready
    };
    Some(Message {
        kind: kind.code(),
        stop_seq: get("stop_seq")?,
        branch_count: get("branch_count")?,
        vtime_ns: get("vtime_ns")?,
        probe_id: get("probe_id")?,
        arg0: get("probe_arg0")?,
        vcpu_id: u32::try_from(get("vcpu_id")?).ok()?,
        ..Message::default()
    })
}

fn checkpoint_rip(path: &str) -> Option<u64> {
    let meta = std::fs::read_to_string(format!("{path}.meta")).ok()?;
    let kern = std::fs::read(format!("{path}.kern")).ok()?;
    restored_rip(&meta, &kern).ok()
}

fn restore(vm: &mut Vm, conn: &mut UnixStream) -> i32 {
    vm.touch_uart();
    write_state_files(vm);
    if vm.has("tamper_ckpt") {
        if let Some(path) = &vm.p.restore {
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
                let _ = f.write_all(b"x");
            }
        }
    }
    if vm.has("tamper_c1") {
        // A restore of c2 or of a crash point's checkpoint that changes c1's memory file, which sits beside it.
        let c1 = vm.p.restore.as_deref().map(|p| {
            ["ckpt-c2", "ckpt-p1", "ckpt-p2", "ckpt-p3"]
                .iter()
                .fold(p.to_string(), |a, d| a.replace(d, "ckpt"))
        });
        if let Some(Ok(mut f)) = c1.map(|p| std::fs::OpenOptions::new().append(true).open(p)) {
            let _ = f.write_all(b"x");
        }
    }
    let Some(stop) = keys_of(vm) else {
        eprintln!("restore keys missing");
        return 66;
    };
    let ckpt = vm.p.restore.clone().unwrap_or_default();
    let Some(rip) = checkpoint_rip(&ckpt) else {
        eprintln!("checkpoint unreadable");
        return 67;
    };
    // The real VM nearly always logs this first, from the restore's `deterministic.max_branches` option.
    let target = fence_target(&vm.p);
    // `armed_off` logs a fence that is one branch away from the one the VM was given, as a VM armed at another number would.
    let logged = target + u64::from(vm.has("armed_off"));
    let armed = format!("fence armed at target={logged}");
    // `late_fence`: the stop line first, as a real log has shown now and then.
    if vm.has("late_fence") {
        vm.det(&stop_line(&stop));
        vm.det(&armed);
    } else {
        vm.det(&armed);
        vm.det(&stop_line(&stop));
    }
    if !vm.has("no_skipped_lines") {
        let shown = if vm.has("rip_mismatch") {
            rip.wrapping_add(1)
        } else {
            rip
        };
        vm.det(&format!("VMEXIT reason=DEBUG(21) rip=0x{shown:x}"));
        vm.det(&format!(
            "VTIME 0 -> {} (+{} branches)",
            stop.vtime_ns, stop.branch_count
        ));
    }
    if vm.has("stopped_first") {
        send(
            conn,
            &Message {
                kind: Kind::Stopped.code(),
                stop_seq: 99,
                ..Message::default()
            },
        );
        return recv(conn).map_or(4, |_| 0);
    }
    if vm.has("ready_differs") {
        send(
            conn,
            &Message {
                stop_seq: stop.stop_seq + 5,
                ..stop
            },
        );
        return match recv(conn) {
            Some(_) => 0,
            None => vm.idle_until_destroyed(),
        };
    }
    send(conn, &stop);
    let expected = stop.stop_seq + u64::from(vm.has("stale_stop"));
    let taken = recv(conn).is_some_and(|m| {
        m.kind() == Some(Kind::Resume)
            && m.stop_seq == expected
            && m.vcpu_id == stop.vcpu_id
            && m.branch_count == target
    });
    if !taken {
        if vm.has("hostile_line") {
            let mut line = b"director stale resume ".to_vec();
            line.extend_from_slice(HOSTILE);
            vm.det_raw(&line);
        } else {
            vm.det(&format!("director stale resume stop_seq={expected}"));
        }
        return vm.idle_until_destroyed();
    }
    if vm.has("drop_after_resume") {
        let _ = conn.shutdown(std::net::Shutdown::Both);
        return vm.idle_until_destroyed();
    }
    if vm.has("limit_open") {
        send(
            conn,
            &Message {
                kind: Kind::Stopped.code(),
                stop_seq: 99,
                ..Message::default()
            },
        );
        return recv(conn).map_or(4, |_| 0);
    }
    if vm.has("timeline") {
        return timeline::run(vm, conn, &stop);
    }
    if vm.has("chain_early") {
        send(conn, &second_stop(&stop, vm));
        sleep(CHAIN_EARLY_GAP);
    }
    if vm.has("hostile_other") {
        vm.det_raw(HOSTILE);
    } else if vm.has("other_line") {
        vm.det("VMEXIT reason=HLT");
    } else {
        connect_line(vm);
    }
    if vm.has("second_exit4") || vm.has("second_sigpipe") {
        return second_into_a_closed_socket(vm, conn, &stop);
    }
    if CHAIN_WORDS.iter().any(|w| vm.has(w)) {
        return chain(vm, conn, &stop);
    }
    guest(vm, conn)
}

pub(super) fn connect_line(vm: &mut Vm) {
    let sock = vm.option("dhyve.director.control").to_string();
    vm.det(&connect_text(&sock));
}

/// The stop line of an event of either kind.
fn stop_line(event: &Message) -> String {
    let kind = event.kind().unwrap_or(Kind::Ready);
    stop_text_of(kind, event.stop_seq, event.branch_count)
}

/// The register file of a stop, in bhyve's layout (see `hairspring_dhyve::middle_stop::StopRegs`).
pub(super) fn write_regs(vm: &Vm) {
    let get = |k: &str, d: u64| big_word_value(&vm.words, k).unwrap_or(d);
    let regs = StopRegs {
        rip: get("rip", 0x40_1000),
        rcx: get("rcx", 5),
        r14: get("r14", 0),
        cs: get("cs", 0x33),
    };
    let _ = std::fs::write(vm.option("deterministic.state_regs"), regs.synthetic());
    // The save made next holds the same address.
    vm.fake.append("stop_rip", &regs.rip.to_string());
}

/// The VM's second event, as `chain_wrong_seq` and `chain_stopped` shape it.
fn second_stop(first: &Message, vm: &Vm) -> Message {
    let ahead = if vm.has("chain_wrong_seq") { 5 } else { 1 };
    let fence = vm.has("fence_stop");
    let kind = if vm.has("chain_stopped") || fence {
        Kind::Stopped
    } else {
        Kind::Ready
    };
    Message {
        kind: kind.code(),
        stop_seq: first.stop_seq + ahead,
        branch_count: if fence {
            fence_target(&vm.p)
        } else {
            CHAIN_BRANCH
        },
        vtime_ns: CHAIN_VTIME_NS,
        ..*first
    }
}

/// A restored VM's second stop: the guest prints its ready line again, the VM logs the stop, sends the event and waits for
/// SHUTDOWN as a make run does (`make`). A reading of the source, not a measurement.
fn chain(vm: &mut Vm, conn: &mut UnixStream, first: &Message) -> i32 {
    if vm.has("chain_never") {
        return vm.idle_until_destroyed();
    }
    if vm.has("chain_drop") {
        // The VM closes its end after the connect line and before any second stop.
        let _ = conn.shutdown(std::net::Shutdown::Both);
        return vm.idle_until_destroyed();
    }
    let second = second_stop(first, vm);
    if vm.has("chain_late") {
        sleep(CHAIN_LATE_FOR);
    }
    if vm.has("fence_stop") {
        // As bhyve does when the fence fires with the state files asked for: the exit, the state (once), then the stop.
        // With `events=NAME`, the program printed those lines on its way to the stop.
        if let Some(name) = word_text(&vm.words, "events").map(str::to_string) {
            vm.uart_line("HS_JOB 00000000000000000001 rc=0");
            for line in vm.fake.events_of(&name, seed_read(vm)) {
                vm.uart_line(&line);
            }
        }
        vm.det("VMEXIT reason=DET_FENCE(29) rip=0x401000");
        write_regs(vm);
        for name in ["final_regs", "final_mem", "final_devices"] {
            vm.det(&format!("STATE_HASH {name}=0xd9bde4cf51dc27f2"));
        }
    } else {
        vm.uart_line("HS_READY");
    }
    vm.det(&stop_line(&second));
    if vm.has("chain_not_held") {
        vm.det("VMEXIT reason=HLT");
    }
    if !vm.has("chain_early") {
        send(conn, &second);
    }
    match recv(conn) {
        Some(m)
            if m.kind() == Some(Kind::Shutdown)
                && m.stop_seq == second.stop_seq
                && m.vcpu_id == second.vcpu_id =>
        {
            if vm.has("chain_stuck") {
                // Told to shut down, the VM does not go until it is destroyed.
                return vm.idle_until_destroyed();
            }
            word_value(&vm.words, "shutdown_exit").unwrap_or(0)
        }
        Some(_) => 65,
        None => 4,
    }
}

/// The end of a run as the real VM logs it when its fence fires at the branch limit, or (for `halt_end`) the end of a guest
/// halt, which logs the same hashes after another exit. The status is 4: the write of the event to the closed connection fails.
fn end_at_fence(vm: &mut Vm, conn: &mut UnixStream) -> i32 {
    sleep(Duration::from_millis(100));
    vm.det("VTIME 16014904726 -> 16015014991 (+27561 branches)");
    let halted = vm.has("halt_end") || vm.has("exit_halt");
    let exit = if halted {
        "VMEXIT reason=HLT(1) rip=0xffffffff817fbde2"
    } else {
        "VMEXIT reason=DET_FENCE(29) rip=0xffffffff817fbde2"
    };
    if !halted {
        vm.det("FENCE_TIMER rtc enabled=1 vtsc=0x773594000 target=0 period=0 rega=0x20 regb=0x2 regc=0");
    }
    vm.det(exit);
    if !vm.has("limit_cut") {
        for name in ["final_regs", "final_mem", "final_devices"] {
            vm.det(&format!("STATE_HASH {name}=0xd9bde4cf51dc27f2"));
        }
    }
    if vm.has("limit_noise") {
        vm.det("VMEXIT reason=INOUT(0) rip=0xffffffff812f0666");
    }
    // Wait for the host to close its end, as the real VM's failed write needs it closed.
    let _ = recv(conn);
    if vm.has("limit_exit4") {
        // The VM could not tell its director: it says so on its standard error, which shares the run log, and ends by status 4.
        eprintln!("director event write failed");
        return 4;
    }
    if vm.has("limit_log") || vm.has("exit_then_spin") {
        // The other ending the source allows: the write raises SIGPIPE, which nothing in the VM handles.
        // SAFETY: `signal` and `raise` are given a signal number and the constant for the default action; no memory is shared.
        unsafe {
            signal(SIGPIPE, SIG_DFL);
            raise(SIGPIPE);
        }
    }
    4
}

/// A second READY written into a socket whose other end has closed. Rust starts a program with SIGPIPE ignored, so the
/// write fails and the VM ends by status 4. `second_sigpipe` puts the default action back and raises the signal the
/// kernel would have raised for the failed write (some platforms never raise it for a Rust socket), so that the VM dies by
/// SIGPIPE. Which of the two the real VMM does is a reading (no SIGPIPE guard was found in its source), not a measurement.
fn second_into_a_closed_socket(vm: &mut Vm, conn: &mut UnixStream, first: &Message) -> i32 {
    // Wait for the peer to close its end for reading, then write until the write fails: the peer may shut the socket down
    // and drop it a moment later, and a write in between can succeed, so one write's outcome would depend on timing.
    let _ = recv(conn);
    let second = second_stop(first, vm);
    let until = Instant::now() + CLOSED_SOCKET_WAIT;
    loop {
        if conn.write_all(&second.encode()).is_err() {
            break;
        }
        if Instant::now() >= until {
            return 0;
        }
        sleep(IDLE_STEP);
    }
    if vm.has("second_sigpipe") {
        // SAFETY: `signal` and `raise` are given a signal number and the constant for the default action; no memory is
        // shared.
        unsafe {
            signal(SIGPIPE, SIG_DFL);
            raise(SIGPIPE);
        }
    }
    4
}

/// The `lineage` key of a checkpoint's meta file: set (to 2) only by a checkpoint of a restored VM.
fn lineage_of(checkpoint: Option<&str>) -> Option<u64> {
    let text = std::fs::read_to_string(format!("{}.meta", checkpoint?)).ok()?;
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()?
        .get("lineage")?
        .as_u64()
}

pub(super) fn seed_read(vm: &Vm) -> u64 {
    vm.p.fwcfg
        .get("seed")
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// `exit_needs=3,5`: the `exit` of a trial is 0 unless its schedule holds all of these faults.
fn has_faults_to_fail(vm: &Vm) -> bool {
    let Some(needs) = vm.words.iter().find_map(|w| w.strip_prefix("exit_needs=")) else {
        return true;
    };
    let file = vm.p.fwcfg.get("faults").map(std::fs::read);
    let text = file.and_then(Result::ok).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let has = |n: &str| text.lines().any(|l| l.starts_with(&format!("fault {n} ")));
    needs.split(',').all(has)
}

fn guest(vm: &mut Vm, conn: &mut UnixStream) -> i32 {
    let seed = seed_read(vm);
    // A user-program guest writes its job line, and none of the plain guest's lines, after it is resumed.
    let user_guest = !vm.fake.read("user_image.log").is_empty();
    if user_guest {
        vm.uart_line("HS_JOB 00000000000000000001 rc=0");
    }
    if let Some(file) = vm.p.fwcfg.get("faults").filter(|_| !vm.has("no_faults")) {
        let text = std::fs::read(file).unwrap_or_default();
        vm.fake.append(
            "faults.log",
            &format!(
                "seed={seed} {}",
                String::from_utf8_lossy(&text).trim_end().replace('\n', "|")
            ),
        );
        for line in user::fault_lines(&text) {
            vm.uart_line(&line);
        }
    }
    if !vm.has("empty_uart") && !user_guest {
        vm.uart_line("guest started");
    }
    // The guest prints the seed it read from its input file, as the real one does after the stop.
    let printed = if vm.has("wrong_seed_line") {
        seed + 1
    } else {
        seed
    };
    if !vm.has("no_seed_line") && !user_guest {
        vm.uart_line(&format!("HS_SEED {printed}"));
    }
    let lineage =
        lineage_of(vm.p.restore.as_deref()).map_or(String::new(), |n| format!(" lineage={n}"));
    vm.fake.append(
        "trials.log",
        &format!("seed={seed}{lineage} name={}", vm.p.name),
    );
    let inputs: Vec<String> = ["seed", "job", "plan", "override", "trigger", "runner"]
        .iter()
        .map(|f| {
            vm.p.fwcfg
                .get(*f)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default()
        })
        .collect();
    vm.fake.append("inputs.log", &inputs.join(" "));
    // `guest_ms=N`: the program works this long.
    if let Some(ms) = word_value(&vm.words, "guest_ms").and_then(|n| u64::try_from(n).ok()) {
        sleep(Duration::from_millis(ms));
    }
    let vms = vm.fake.registry().len();
    vm.fake
        .append("beside.log", &format!("seed={seed} vms={vms}"));
    if vm.has("log_overrun") {
        let chunk = "x".repeat(1024);
        for _ in 0..OVERRUN_BYTES / chunk.len() {
            vm.det(&chunk);
        }
        return vm.idle_until_destroyed();
    }
    // `stop_logged`: the VM logs a control stop after the connect line. The real VM can log one only while the host's end
    // of the connection is open, which a restore's is not once the resume is taken; a chained session keeps it open.
    if vm.has("stop_logged") {
        sleep(Duration::from_millis(100));
        vm.det("director stop kind=2 stop_seq=99 branch_count=4000000000 probe_id=0");
        return vm.idle_until_destroyed();
    }
    if vm.has("hang") {
        return vm.idle_until_destroyed();
    }
    if vm.has("stop_then_exit") {
        // A stop of a kind that is not the fence, then the VM ends with no exit report.
        sleep(Duration::from_millis(50));
        vm.det("director stop kind=1 stop_seq=5 branch_count=7 probe_id=0");
        return 0;
    }
    let events = word_text(&vm.words, "events")
        .unwrap_or("events")
        .to_string();
    for line in vm.fake.events_of(&events, seed) {
        vm.uart_line(&line);
    }
    if vm.has("wrong_stop") {
        vm.det("WRONG_STOP target=1000 count=1007, exiting");
        eprintln!("bhyve: a deterministic stop for branch 1000 was not at its count (found at 1007): this run must not be used");
        return 6;
    }
    if vm.has("wrong_stop_quiet") {
        return 6;
    }
    // `limit_log`: the program spins until the fence fires. As bhyve does (`bhyverun.c`, the DET_FENCE case): the exit and the
    // timer state are logged, then the three final hashes, then the VM tells its director, whose end of the connection is
    // closed, and ends. `limit_cut` is the same with the log ending at the fence exit, `halt_end` a guest halt that logs its
    // hashes after a different exit, and `limit_noise` the fence end followed by one more line.
    if [
        "limit_log",
        "limit_exit4",
        "limit_cut",
        "halt_end",
        "limit_noise",
    ]
    .iter()
    .any(|w| vm.has(w))
    {
        return end_at_fence(vm, conn);
    }
    if vm.has("events_hang")
        || word_value(&vm.words, "hang_seed").is_some_and(|h| i32::try_from(seed).ok() == Some(h))
    {
        return vm.idle_until_destroyed();
    }
    // `no_exit_from=N`: the guest of every seed from N on ends with no exit report, which is a fault of the host.
    let no_exit_from = word_value(&vm.words, "no_exit_from")
        .is_some_and(|n| i32::try_from(seed).is_ok_and(|s| s >= n));
    if !vm.has("no_exit") && !no_exit_from {
        // `exit_odd`: a result that depends on the seed alone, so that a seed gives the same result alone and in a sweep.
        let by_seed = i32::from(vm.has("exit_odd") && seed % 2 == 1);
        let code = word_value(&vm.words, "exit").unwrap_or(by_seed);
        let code = if has_faults_to_fail(vm) { code } else { 0 };
        let signal = word_value(&vm.words, "signal").unwrap_or(0);
        // Ready mode: the launcher says, just before the exit report, whether it handed the seed to a process that had the pipe open.
        if user_guest
            && user::is_ready_image(vm.fake)
            && !user::is_compose_image(vm.fake)
            && !vm.has("no_seed_read_line")
        {
            let read = word_value(&vm.words, "seed_read").unwrap_or(1);
            vm.uart_line(&format!("HS_SEED_READ {read}"));
        }
        vm.uart_line(&format!("HS_EXIT {code} {signal}"));
        if vm.has("exit_past_log_bound") {
            // The exit report is out; then, in one write, more run-log output than any bound, so the VM is gone before a watcher
            // can see the size.
            vm.det(&"y".repeat(OVERRUN_BYTES));
        }
        // `exit_then_spin` and `exit_halt`: a program that wrote an exit report itself and then ended another way.
        if vm.has("exit_then_spin") || vm.has("exit_halt") {
            return end_at_fence(vm, conn);
        }
        // The guest's exit call ends the VM as the real one does: the exit and the three hashes, with the status the report gives.
        let status = if signal > 0 { 128 + signal } else { code };
        let status = status + i32::from(vm.has("exit_status_differs"));
        // `branches=N`: how many branches the program used after the restore.
        let used = big_word_value(&vm.words, "branches").unwrap_or(251);
        vm.det(&format!(
            "VTIME 3141495121 -> 3141496128 (+{used} branches)"
        ));
        vm.det("VMEXIT reason=VMCALL(26) rip=0x4003a7");
        vm.det("VMCALL nr=0xff rbx=0 rcx=0x65 rdx=0xfffffff3");
        vm.det(&format!("VMCALL_EXIT: code={status}"));
        for name in ["final_regs", "final_mem", "final_devices"] {
            // `final_regs=HEX`, `final_mem=HEX` and `final_devices=HEX`: another final state than every other start's.
            let hash = word_text(&vm.words, name)
                .unwrap_or("10b8a092f329ec41")
                .to_string();
            vm.det(&format!("STATE_HASH {name}=0x{hash}"));
        }
    }
    word_value(&vm.words, "vm_status").unwrap_or(0)
}
