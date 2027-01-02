//! Which faults a trial injects into the services of a system: a plan drawn from the seed before the trial starts.
//!
//! No backend owns this module. A backend says what it can carry out with [`Carries`], and settings that ask for more are
//! refused ([`Settings::check_for`]), never quietly cut down. Experimental. The same seed, settings, services and links give the same [`Schedule`] for
//! ever. The random numbers come from a stream of their own, so drawing a plan never moves the numbers that pick threads.
//! Pure: no clock, no I/O. All times are the trial's own (virtual) time. A schedule has a text form for programs that carry it
//! out elsewhere; the C reader is `guest/dhyve/src/hs_faults.c`, and both are tested against
//! `guest/dhyve/tests/fault_fixtures.txt`.
mod events;
mod groups;
mod plan;
mod reduce;
mod text;

pub use events::{
    Event, EventError, EventKind, EventLog, EventTarget, FaultStep, Taken, TakenAt, MAX_EVENT_LINE,
};
pub use groups::Groups;
pub use plan::PlanError;
pub use reduce::{reduce, Reduction, Tried};
pub use text::{TextError, FIELD_BYTES};

use std::collections::{BTreeMap, BTreeSet};

pub const MAX_SERVICES: usize = 32;
pub const MAX_NETWORKS: usize = 16;
/// Most faults a schedule may hold. A plan of the highest level has at most 12; branches add to it.
pub const MAX_FAULTS: usize = 32;
/// The highest number a fault may have.
pub const MAX_FAULT_NUMBER: u8 = 99;

const NS_PER_MS: u64 = 1_000_000;
/// The time in which faults may be active, in milliseconds: the least and the most a schedule can say. A backend may
/// allow less.
pub const MIN_WINDOW_MS: u32 = 100;
pub const MAX_WINDOW_MS: u32 = 600_000;
/// How long a fault lasts, in nanoseconds: the least and the most.
pub const MIN_LENGTH_NS: u64 = NS_PER_MS;
pub const MAX_LENGTH_NS: u64 = 1024 * NS_PER_MS;
/// What a delay adds to each packet, in microseconds, and how many packets in a thousand a loss drops.
pub const DELAY_US: std::ops::RangeInclusive<i32> = 1000..=256_000;
pub const LOSS_PERMILLE: std::ops::RangeInclusive<i32> = 10..=500;
/// How far a clock jumps, in milliseconds, forwards or backwards.
pub const CLOCK_MS: std::ops::RangeInclusive<i32> = 100..=3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaultKind {
    /// The service is killed and stays away.
    Kill,
    /// The service is killed, and started again after the fault's length.
    Restart,
    /// The service gets no processor time.
    Pause,
    /// Nothing passes on the link.
    Cut,
    /// Every packet on the link arrives later.
    Delay,
    /// Some packets on the link are dropped.
    Loss,
    /// The wall clock of the whole machine is wrong. The monotonic clock is not touched.
    Clock,
    /// The services are in two groups, and nothing passes from one to the other on any network.
    Partition,
}

impl FaultKind {
    /// In the order the plan counts them, which is part of what a seed means: a new one goes last.
    pub const ALL: [FaultKind; 8] = [
        FaultKind::Kill,
        FaultKind::Restart,
        FaultKind::Pause,
        FaultKind::Cut,
        FaultKind::Delay,
        FaultKind::Loss,
        FaultKind::Clock,
        FaultKind::Partition,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            FaultKind::Kill => "kill",
            FaultKind::Restart => "restart",
            FaultKind::Pause => "pause",
            FaultKind::Cut => "cut",
            FaultKind::Delay => "delay",
            FaultKind::Loss => "loss",
            FaultKind::Clock => "clock",
            FaultKind::Partition => "partition",
        }
    }

    pub fn parse(word: &str) -> Option<FaultKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == word)
    }

    /// Whether it is done to a service's link and not to the service.
    pub const fn on_link(self) -> bool {
        matches!(self, FaultKind::Cut | FaultKind::Delay | FaultKind::Loss)
    }
}

/// How often faults come, and how much more often one service is picked than another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off,
    Low,
    Medium,
    High,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Off, Level::Low, Level::Medium, Level::High];

    pub const fn as_str(self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::Low => "low",
            Level::Medium => "medium",
            Level::High => "high",
        }
    }

    pub fn parse(word: &str) -> Option<Level> {
        Self::ALL.into_iter().find(|l| l.as_str() == word)
    }
}

/// When the window begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// As the test service starts.
    WithTest,
    /// When the test asks for it.
    WhenAsked,
}

impl Start {
    pub const fn as_str(self) -> &'static str {
        match self {
            Start::WithTest => "test",
            Start::WhenAsked => "asked",
        }
    }

    pub fn parse(word: &str) -> Option<Start> {
        [Start::WithTest, Start::WhenAsked]
            .into_iter()
            .find(|s| s.as_str() == word)
    }
}

/// What a target asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// For every service without a level of its own, except the test service.
    pub level: Level,
    pub kinds: BTreeSet<FaultKind>,
    pub window_ms: u32,
    /// Time the trial must have left after the window, so that the system may recover before the last check.
    pub quiet_ms: u32,
    pub start: Start,
    /// Levels of single services, by name. The test service is left alone unless it is named, and then only its links are
    /// broken.
    pub services: BTreeMap<String, Level>,
}

impl Default for Settings {
    /// Off. The kinds leave out `kill`, because a system with one database can't live without it, and `clock`, which every service sees
    /// at once. `partition` came later and would change what every seed means, so it has to be asked for.
    fn default() -> Self {
        Settings {
            level: Level::Off,
            kinds: FaultKind::ALL
                .into_iter()
                .filter(|k| !matches!(k, FaultKind::Kill | FaultKind::Clock | FaultKind::Partition))
                .collect(),
            window_ms: 5000,
            quiet_ms: 2000,
            start: Start::WithTest,
            services: BTreeMap::new(),
        }
    }
}

/// What a backend can carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carries {
    pub kinds: BTreeSet<FaultKind>,
    /// The most the window and the quiet time after it may be together, in milliseconds.
    pub most_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// Its number, below [`MAX_SERVICES`].
    pub number: u8,
    pub name: String,
    pub is_test: bool,
}

/// The cable between a service and a network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub service: u8,
    pub network: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Service(u8),
    Link(Link),
    /// All of it at once.
    Machine,
    /// The services of two groups, whose ways to each other are all closed.
    Groups(Groups),
}

impl Target {
    /// The service it is, or whose link it is.
    pub const fn service(self) -> Option<u8> {
        match self {
            Target::Service(n) => Some(n),
            Target::Link(l) => Some(l.service),
            Target::Machine | Target::Groups(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    /// Its number in the plan, from 1. It keeps it when other faults are taken out.
    pub number: u8,
    pub kind: FaultKind,
    pub target: Target,
    /// From the start of the window.
    pub start_ns: u64,
    /// 0 for a kill, which does not end.
    pub length_ns: u64,
    /// Microseconds for a delay, packets in a thousand for a loss, milliseconds for a clock (below 0 for backwards), 0 for the others.
    pub amount: i32,
    /// The number the packet loss draws from; 0 for the others.
    pub seed: u64,
}

impl Fault {
    /// Whether both cannot be in one schedule: they would touch the same target at the same time, or both are kills. Two
    /// partitions are on the same target whatever their groups are.
    fn clashes(&self, other: &Fault) -> bool {
        let kill = |f: &Fault| f.kind == FaultKind::Kill;
        if kill(self) && kill(other) {
            return true;
        }
        let partition = |f: &Fault| f.kind == FaultKind::Partition;
        let same = self.target == other.target
            || (partition(self) && partition(other))
            || (self.target.service() == other.target.service() && (kill(self) || kill(other)));
        let starts_in =
            |a: &Fault, b: &Fault| kill(b) || a.start_ns <= b.start_ns.saturating_add(b.length_ns);
        same && starts_in(self, other) && starts_in(other, self)
    }
}

/// The faults of one trial, in the order they start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    window_ns: u64,
    start: Start,
    faults: Vec<Fault>,
}

impl Schedule {
    pub fn faults(&self) -> &[Fault] {
        &self.faults
    }

    pub const fn window_ns(&self) -> u64 {
        self.window_ns
    }

    pub const fn start(&self) -> Start {
        self.start
    }

    /// The control: the same window with nothing in it.
    pub fn without_faults(&self) -> Schedule {
        self.keeping(|_| false)
    }

    /// The same window with only the faults `keep` says yes to, each at its own moment and with its own number.
    pub fn keeping(&self, keep: impl Fn(&Fault) -> bool) -> Schedule {
        Schedule {
            faults: self.faults.iter().copied().filter(|f| keep(f)).collect(),
            ..*self
        }
    }

    /// What this trial's schedule becomes when it goes on with a new seed whose own schedule is `new`. `at_ns` is how far into
    /// the window the trial was when it took the seed, or `None` before the window had begun. What has begun stays, with its
    /// end; what had not is dropped; of `new`, whatever starts later is taken unless it clashes with what stays. A new fault's
    /// number is its own plus the highest that stays. The C reader has the same rule (`hs_faults_branch`), so this says what it did.
    /// `None` when the two windows are not the same.
    pub fn branched(&self, at_ns: Option<u64>, new: &Schedule) -> Option<Schedule> {
        if (self.window_ns, self.start) != (new.window_ns, new.start) {
            return None;
        }
        let begun = |f: &Fault| at_ns.is_some_and(|at| f.start_ns <= at);
        let mut merged = self.keeping(begun);
        let last = merged.faults.last().map_or(0, |f| f.number);
        for fault in new.faults.iter().filter(|f| !begun(f)) {
            let number = last.saturating_add(fault.number);
            if number <= MAX_FAULT_NUMBER
                && merged.faults.len() < MAX_FAULTS
                && !merged.faults.iter().any(|f| f.clashes(fault))
            {
                merged.faults.push(Fault { number, ..*fault });
            }
        }
        Some(merged)
    }
}
