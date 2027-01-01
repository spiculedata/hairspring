//! A guest whose output and state follow from its branch count, its seed and nothing else (`timeline` in a start's words), so that
//! a run that was stopped, saved and restored can be told from one that was not.
//!
//! The file `timeline` is the program: lines `<offset> <console line>`, where the offset is the count, in branches after the first
//! save, at which the line's last byte is written, and `<offset> exit`. A line is written a byte a branch, so a stop can fall
//! inside one. `{seed}` is the seed in effect when the line ends. With the word `exit_odd` the program exits with 1 for an
//! odd seed.
//!
//! What the guest holds in memory is the count of the first save and every seed it has taken with the count it took it at. A save
//! of the VM writes that as its memory file, and a restore of the save goes on from it. An image with `hs/branch` looks at the
//! number `look` after a restore: with another one than before it takes the seed and says so with `HS_BRANCH <seed>`.
//!
//! A machine that is given a schedule of faults says that it carries them out, `NS_PER_BRANCH` of the window to a branch, and with a new
//! seed takes that seed's schedule (`no_branch_event`: without saying so; `old_faults`: it says so and keeps the schedule it had).
//! The schedule of each seed is kept in the file `schedule.<seed>`. Its lines and the program's follow each other, so one may come later than
//! its offset says.
//!
//! Words that make a VM misbehave: `drift_line` (the output after a restore of a middle stop differs), `drift_mem`, `drift_regs`
//! and `drift_devices` (the state at the end does), `drift_end` (it ends at another count), `first_drift_mem`
//! and `first_drift_regs` (the state at the end differs after any restore), `no_branch_line`,
//! `wrong_branch_line`, `two_branch_lines` and `wrong_stop` (a run to its end is as it should be, but the VM then says that it did
//! not stop where it was told to). `hold_seed=N` makes seed N wait for as long as the file `hold` is there, so that a test can
//! look at a run that goes on.
//!
//! A machine that is given a request (the file `ask`) appends it to `asks.log`, says that it saw it, writes the lines of the file
//! `ask_answer` and ends, or with the word `ask_hang` stays until it is destroyed, with `ask_killed` is ended by
//! a signal, or with `ask_wrong_stop` says after its answer that it did not stop where it was told to.
use super::bhyve::{
    big_word_value, connect_line, fence_target, recv, send, word_value, write_regs, Vm,
};
use super::scenario::Fake;
use super::user;
use hairspring_core::faults::Schedule;
use hairspring_dhyve::runlog::stop_text_of;
use hairspring_dhyve::wire::{Kind, Message};
use std::io::Write;
use std::os::unix::net::UnixStream;

/// Every timeline save's memory file has this size, whatever it holds.
const MEMORY_BYTES: usize = 512;
const MAGIC: &str = "timeline";
const JOB_LINE: &str = "HS_JOB 00000000000000000001 rc=0";
/// The offsets of the job line, and of the line that says a new seed was taken, after the restore.
const JOB_AT: u64 = 60;
const BRANCH_AT: u64 = 40;
/// The offset at which the time for faults begins.
const GO_AT: u64 = 300;
const NS_PER_BRANCH: u64 = 1_000_000;

/// What the guest holds in memory.
#[derive(Clone, Default)]
struct Guest {
    origin: u64,
    seeds: Vec<(u64, u64)>,
    /// The last number it was given to look at.
    look: u64,
}

impl Guest {
    fn text(&self) -> String {
        let seeds: Vec<String> = self
            .seeds
            .iter()
            .map(|(at, s)| format!("{at}:{s}"))
            .collect();
        format!("{MAGIC} {} {} {}", self.origin, self.look, seeds.join(","))
    }

    fn parse(text: &str) -> Option<Guest> {
        let mut parts = text.trim_end_matches('\0').split(' ');
        if parts.next()? != MAGIC {
            return None;
        }
        let origin = parts.next()?.parse().ok()?;
        let look = parts.next()?.parse().ok()?;
        let seeds = parts.next().unwrap_or("");
        let seeds = seeds
            .split(',')
            .filter(|t| !t.is_empty())
            .map(|t| {
                let (at, seed) = t.split_once(':')?;
                Some((at.parse().ok()?, seed.parse().ok()?))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Guest {
            origin,
            seeds,
            look,
        })
    }

    fn seed_at(&self, count: u64) -> u64 {
        self.seeds
            .iter()
            .rev()
            .find(|(at, _)| *at <= count)
            .map_or(0, |(_, s)| *s)
    }
}

fn state_file(vm: &str) -> String {
    format!("guest.{vm}")
}

/// The memory file of a save of `vm`, when it is a timeline guest.
pub fn memory_of(fake: &Fake, vm: &str) -> Option<Vec<u8>> {
    let mut bytes = std::fs::read(fake.dir.join(state_file(vm))).ok()?;
    bytes.resize(MEMORY_BYTES, 0);
    Some(bytes)
}

fn hold(vm: &Vm, guest: &Guest) {
    let _ = std::fs::write(vm.fake.dir.join(state_file(&vm.p.name)), guest.text());
}

/// The prepare's guest has taken no seed.
pub fn made(vm: &Vm, count: u64) {
    hold(
        vm,
        &Guest {
            origin: count,
            seeds: Vec::new(),
            look: 0,
        },
    );
}

fn hash(parts: &[&str]) -> u64 {
    parts.join("|").bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What a machine with a request writes, from `from` on.
fn asked(vm: &Vm, guest: &Guest, from: u64, ask: &str) -> (Vec<(u64, String)>, u64, i32) {
    let request = std::fs::read_to_string(ask).unwrap_or_default();
    vm.fake.append("asks.log", request.trim_end_matches(' '));
    let mut at = from + BRANCH_AT;
    let mut lines = vec![(at, format!("HS_BRANCH {}", guest.seed_at(from)))];
    for line in vm.fake.read("ask_answer").lines() {
        at += line.len() as u64 + 1;
        lines.push((at, line.to_string()));
    }
    (lines, at + 1, 0)
}

fn schedule_file(seed: u64) -> String {
    format!("schedule.{seed}")
}

/// What is said of the faults, each with the count at which it is due.
fn fault_lines(vm: &Vm, guest: &Guest) -> Vec<(u64, String)> {
    let go = guest.origin + GO_AT;
    let of = |seed: u64| {
        let text = std::fs::read(vm.fake.dir.join(schedule_file(seed))).ok()?;
        Schedule::parse(&text).ok()
    };
    let mut seeds = guest.seeds.iter();
    let Some(mut schedule) = seeds.next().and_then(|(_, seed)| of(*seed)) else {
        return Vec::new();
    };
    let mut taken = Vec::new();
    for (from, seed) in seeds {
        let count = from + BRANCH_AT;
        let at = (count >= go).then(|| ((count - go) * NS_PER_BRANCH).min(schedule.window_ns()));
        if let Some(new) = of(*seed).filter(|_| !vm.has("old_faults")) {
            schedule = schedule.branched(at, &new).unwrap_or(new);
        }
        let at = at.map_or("-".to_string(), |ns| ns.to_string());
        taken.push((count, format!("branch - seed:{seed},at:{at}")));
    }
    let marks = user::fault_marks(&schedule);
    let marks = marks.into_iter();
    let mut events: Vec<(u64, String)> = marks
        .map(|(ns, text)| (go + ns.div_ceil(NS_PER_BRANCH), text))
        .collect();
    if !vm.has("no_branch_event") {
        events.extend(taken);
    }
    // What was due by then comes before a new seed's schedule is taken.
    events.sort_by_key(|(at, _)| *at);
    let lines = (1..).zip(events);
    lines
        .map(|(n, (at, text))| (at, format!("HS_EVENT {n} {} {text}", at * NS_PER_BRANCH)))
        .collect()
}

/// `lines` with those of the faults among them, none of them begun before the one before it has ended.
fn with_faults(
    lines: Vec<(u64, String)>,
    faults: Vec<(u64, String)>,
    end: u64,
) -> Vec<(u64, String)> {
    let first = |(at, text): (u64, String)| (at.saturating_sub(text.len() as u64), text);
    let mut all: Vec<(u64, String)> = lines.into_iter().map(first).chain(faults).collect();
    all.sort_by_key(|(at, _)| *at);
    let mut next = 0;
    all.into_iter()
        .map(|(at, text)| {
            let last = at.max(next) + text.len() as u64;
            next = last + 1;
            (last, text)
        })
        .take_while(|(at, _)| at + 40 < end)
        .collect()
}

/// Everything the guest writes, each line with the count its last byte is written at, and the count and code of its exit.
fn script(vm: &Vm, guest: &Guest, from: u64) -> (Vec<(u64, String)>, u64, i32) {
    if let Some(ask) = vm.p.fwcfg.get("ask") {
        return asked(vm, guest, from, ask);
    }
    let mut lines = vec![(guest.origin + JOB_AT, JOB_LINE.to_string())];
    for (at, seed) in guest.seeds.iter().skip(1) {
        if vm.has("no_branch_line") {
            continue;
        }
        let said = seed + u64::from(vm.has("wrong_branch_line"));
        lines.push((at + BRANCH_AT, format!("HS_BRANCH {said}")));
        if vm.has("two_branch_lines") {
            lines.push((at + 2 * BRANCH_AT, format!("HS_BRANCH {said}")));
        }
    }
    let mut end = guest.origin + 1_000_000;
    for line in vm.fake.read("timeline").lines() {
        let Some((offset, text)) = line.split_once(' ') else {
            continue;
        };
        let at = guest.origin + offset.parse::<u64>().unwrap_or(0);
        if text == "exit" {
            end = at;
        } else {
            let text = text.replace("{seed}", &guest.seed_at(at).to_string());
            lines.push((at, text));
        }
    }
    let faults = fault_lines(vm, guest);
    if !faults.is_empty() {
        lines = with_faults(lines, faults, end);
    }
    let code = i32::from(vm.has("exit_odd") && guest.seed_at(end) % 2 == 1);
    if user::is_ready_image(vm.fake) && !user::is_compose_image(vm.fake) {
        lines.push((end - 40, "HS_SEED_READ 1".to_string()));
    }
    lines.push((end - 1, format!("HS_EXIT {code} 0")));
    lines.sort();
    (lines, end, code)
}

fn write_uart(vm: &Vm, bytes: &[u8]) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(vm.uart())
    {
        let _ = f.write_all(bytes);
    }
}

struct Clock {
    count: u64,
    vtime: u64,
}

impl Clock {
    fn to(&mut self, vm: &mut Vm, count: u64) {
        let by = count - self.count;
        if by > 0 {
            let next = self.vtime + 4 * by;
            vm.det(&format!("VTIME {} -> {next} (+{by} branches)", self.vtime));
            self.vtime = next;
            self.count = count;
        }
    }
}

/// Runs the guest of a restored VM from the count of `stop` to its end or to its fence.
pub fn run(vm: &mut Vm, conn: &mut UnixStream, stop: &Message) -> i32 {
    connect_line(vm);
    let from = stop.branch_count;
    let middle = stop.kind() == Some(Kind::Stopped);
    let held = vm.p.restore.as_ref().and_then(|p| std::fs::read(p).ok());
    let Some(mut guest) = held.and_then(|b| Guest::parse(&String::from_utf8_lossy(&b))) else {
        eprintln!("the save holds no timeline guest");
        return 72;
    };
    let seed = super::bhyve::seed_read(vm);
    let looks_again = vm
        .fake
        .read("user_image.log")
        .lines()
        .any(|l| l.starts_with("hs/branch mode="));
    let look = vm.p.fwcfg.get("look");
    let look = look.and_then(|p| std::fs::read_to_string(p).ok()?.parse().ok());
    let look = look.unwrap_or(0);
    if guest.seeds.is_empty() || (looks_again && guest.look != look) {
        guest.seeds.push((from, seed));
        guest.look = look;
    }
    if let Some(faults) = vm.p.fwcfg.get("faults").filter(|_| !vm.has("no_faults")) {
        let _ = std::fs::copy(faults, vm.fake.dir.join(schedule_file(seed)));
    }
    vm.fake.append(
        "trials.log",
        &format!("seed={seed} from={from} look={look} name={}", vm.p.name),
    );
    if word_value(&vm.words, "hold_seed").is_some_and(|h| i32::try_from(seed).ok() == Some(h)) {
        while vm.fake.dir.join("hold").exists() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    let (lines, end, code) = script(vm, &guest, from);
    let end = end + u64::from(middle && vm.has("drift_end")) * 5;
    let fence = fence_target(&vm.p);
    let mut clock = Clock {
        count: from,
        vtime: stop.vtime_ns,
    };
    for (at, text) in &lines {
        let mut text = text.clone();
        if middle && vm.has("drift_line") && text.starts_with("O ") {
            text.push('!');
        }
        let bytes = [text.as_bytes(), b"\n"].concat();
        let first = at + 1 - bytes.len() as u64;
        let part: Vec<u8> = bytes
            .iter()
            .enumerate()
            .filter(|(i, _)| (from..fence).contains(&(first + *i as u64)))
            .map(|(_, b)| *b)
            .collect();
        write_uart(vm, &part);
        if part.last() == Some(&b'\n') {
            clock.to(vm, *at);
            let shown = String::from_utf8_lossy(&part[..part.len() - 1]).into_owned();
            vm.det(&format!("det_uart: TX \"{shown}\""));
        }
    }
    if vm.p.fwcfg.contains_key("ask") && vm.has("ask_hang") {
        return vm.idle_until_destroyed();
    }
    if vm.p.fwcfg.contains_key("ask") && vm.has("ask_killed") {
        // A signal ends it, as when the host has no memory left: there is no exit status.
        std::process::abort();
    }
    let stopped = fence < end;
    clock.to(vm, if stopped { fence } else { end });
    if stopped {
        vm.det("VMEXIT reason=DET_FENCE(29) rip=0x401000");
        write_regs(vm);
    } else {
        vm.det("VMEXIT reason=VMCALL(26) rip=0x4003a7");
        vm.det("VMCALL nr=0xff rbx=0 rcx=0x65 rdx=0xfffffff3");
        vm.det(&format!("VMCALL_EXIT: code={code}"));
    }
    let state = guest.text();
    for (name, word) in [
        ("final_regs", "drift_regs"),
        ("final_mem", "drift_mem"),
        ("final_devices", "drift_devices"),
    ] {
        let drifts = (middle && vm.has(word)) || vm.has(&format!("first_{word}"));
        let drift = if drifts { "drift" } else { "" };
        let h = hash(&[name, &state, &clock.count.to_string(), drift]);
        vm.det(&format!("STATE_HASH {name}=0x{h:016x}"));
    }
    if !stopped {
        // Only the VM's end tells this run from a good one.
        let asked = vm.p.fwcfg.contains_key("ask") && vm.has("ask_wrong_stop");
        if vm.has("wrong_stop") || asked {
            vm.det("WRONG_STOP target=1000 count=1007, exiting");
            return 6;
        }
        return 0;
    }
    hold(vm, &guest);
    let ahead = if vm.has("chain_wrong_seq") { 5 } else { 1 };
    let event = Message {
        kind: Kind::Stopped.code(),
        stop_seq: stop.stop_seq + ahead,
        branch_count: fence,
        vtime_ns: big_word_value(&vm.words, "vtime").unwrap_or(clock.vtime),
        ..*stop
    };
    vm.det(&stop_text_of(Kind::Stopped, event.stop_seq, fence));
    send(conn, &event);
    match recv(conn) {
        Some(m) if m.kind() == Some(Kind::Shutdown) && m.stop_seq == event.stop_seq => 0,
        Some(_) => 65,
        None => 4,
    }
}
