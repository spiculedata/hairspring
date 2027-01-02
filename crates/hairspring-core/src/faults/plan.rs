//! Drawing a schedule from a seed. Integer arithmetic only. Changing anything here changes what every seed means.
use super::{
    Carries, Fault, FaultKind, Groups, Level, Link, Schedule, Service, Settings, Target, CLOCK_MS,
    DELAY_US, LOSS_PERMILLE, MAX_NETWORKS, MAX_SERVICES, MAX_WINDOW_MS, MIN_LENGTH_NS,
    MIN_WINDOW_MS, NS_PER_MS,
};
use crate::rng::Rng;
use std::collections::BTreeSet;

/// `hs-fault` in ASCII: what sets this stream apart from the one that picks threads.
const STREAM: u64 = 0x68732d6661756c74;
/// A fault takes this many draws, whatever its kind, so the draws of the next one never move.
const DRAWS: usize = 8;
/// Lengths are drawn from this many doublings of [`MIN_LENGTH_NS`], and delays from this many of the shortest delay.
const LENGTH_DOUBLINGS: u64 = 10;
const DELAY_DOUBLINGS: u64 = 8;
/// The last of them goes past the longest jump, which then stands for all above it.
const CLOCK_DOUBLINGS: u64 = 16;

/// Why no schedule can be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Window,
    NoKinds,
    /// The backend can't fit the window and the quiet time into a trial; the most it can, in milliseconds.
    TooLong(u32),
    /// Kinds the backend can't carry out, and those it can.
    CannotCarry {
        asked: Vec<FaultKind>,
        can: Vec<FaultKind>,
    },
    /// The settings name a service there isn't.
    UnknownService(String),
    /// The settings name the test service, and no kind of fault that could be done to it is allowed.
    TestService(String),
    Services,
    Links,
}

/// The names in `UnknownService` and `TestService` are text from a file, so the message leaves them out.
impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::Window => write!(
                f,
                "the window must be from {MIN_WINDOW_MS} to {MAX_WINDOW_MS} ms"
            ),
            PlanError::TooLong(most) => write!(
                f,
                "a trial of this backend has room for a window and a quiet time of {most} ms together"
            ),
            PlanError::CannotCarry { asked, can } if can.is_empty() => write!(
                f,
                "this backend can't carry out {}, or any other kind of fault",
                names(asked)
            ),
            PlanError::CannotCarry { asked, can } => write!(
                f,
                "this backend can't carry out {}; it can carry out {}",
                names(asked),
                names(can)
            ),
            PlanError::NoKinds => write!(f, "no kind of fault is allowed"),
            PlanError::UnknownService(_) => write!(f, "a level is given for a service there isn't"),
            PlanError::TestService(_) => write!(
                f,
                "only the links of the test service can be broken, and no kind of fault on links is allowed"
            ),
            PlanError::Services => write!(f, "service numbers must differ and be below {MAX_SERVICES}"),
            PlanError::Links => write!(
                f,
                "a link must join a known service to a network below {MAX_NETWORKS}, once"
            ),
        }
    }
}

impl std::error::Error for PlanError {}

fn names(kinds: &[FaultKind]) -> String {
    let words: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
    words.join(", ")
}

impl Settings {
    /// What can be checked before the services are known.
    pub fn check(&self) -> Result<(), PlanError> {
        if !(MIN_WINDOW_MS..=MAX_WINDOW_MS).contains(&self.window_ms) {
            return Err(PlanError::Window);
        }
        if self.kinds.is_empty() {
            return Err(PlanError::NoKinds);
        }
        Ok(())
    }

    /// Whether a backend can carry out all that is asked for. Nothing is left out quietly: one kind it can't do refuses the
    /// whole.
    pub fn check_for(&self, backend: &Carries) -> Result<(), PlanError> {
        self.check()?;
        let asked: Vec<FaultKind> = self.kinds.difference(&backend.kinds).copied().collect();
        if !asked.is_empty() {
            let can = backend.kinds.iter().copied().collect();
            return Err(PlanError::CannotCarry { asked, can });
        }
        if u64::from(self.window_ms) + u64::from(self.quiet_ms) > u64::from(backend.most_ms) {
            return Err(PlanError::TooLong(backend.most_ms));
        }
        Ok(())
    }

    /// The kinds asked for that no seed can ever use, because there is nothing among these that they could be done to.
    pub fn idle_kinds(&self, services: &[Service], links: &[Link]) -> Vec<FaultKind> {
        let targets = targets(self, services, links);
        let kinds = self.kinds.iter().copied();
        kinds.filter(|k| targets.of(*k).is_empty()).collect()
    }

    fn level_of(&self, service: &Service) -> Level {
        let unnamed = if service.is_test {
            Level::Off
        } else {
            self.level
        };
        self.services.get(&service.name).copied().unwrap_or(unnamed)
    }
}

const fn weight(level: Level) -> u64 {
    match level {
        Level::Off => 0,
        Level::Low => 1,
        Level::Medium => 2,
        Level::High => 4,
    }
}

/// The least and the most faults of a schedule whose highest level is this one.
const fn count_range(level: Level) -> (u64, u64) {
    match level {
        Level::Off => (0, 0),
        Level::Low => (1, 2),
        Level::Medium => (2, 5),
        Level::High => (5, 12),
    }
}

/// What may be picked, each with its level, in a fixed order.
type Targets = Vec<(Target, Level)>;

struct AllTargets {
    services: Targets,
    links: Targets,
    machine: Targets,
    /// Each two services that a partition can come between, as two groups of one.
    pairs: Targets,
}

impl AllTargets {
    const fn of(&self, kind: FaultKind) -> &Targets {
        match kind {
            FaultKind::Clock => &self.machine,
            FaultKind::Partition => &self.pairs,
            _ if kind.on_link() => &self.links,
            _ => &self.services,
        }
    }
}

fn targets(s: &Settings, services: &[Service], links: &[Link]) -> AllTargets {
    let any = |on_link: bool| {
        let of_one = |k: &&FaultKind| !matches!(k, FaultKind::Clock | FaultKind::Partition);
        let mut kinds = s.kinds.iter().filter(of_one);
        kinds.any(|k| k.on_link() == on_link)
    };
    let mut of_services: Targets = services
        .iter()
        .filter(|v| any(false) && !v.is_test)
        .map(|v| (Target::Service(v.number), s.level_of(v)))
        .collect();
    let mut of_links: Targets = links
        .iter()
        .filter(|_| any(true))
        .filter_map(|l| {
            let service = services.iter().find(|v| v.number == l.service)?;
            Some((Target::Link(*l), s.level_of(service)))
        })
        .collect();
    // The machine is every service's, so the highest level that is asked for anywhere is its level.
    let highest = s.services.values().copied().fold(s.level, Level::max);
    let of_machine = s.kinds.contains(&FaultKind::Clock);
    let mut machine: Targets = of_machine
        .then_some((Target::Machine, highest))
        .into_iter()
        .collect();
    let mut pairs = if s.kinds.contains(&FaultKind::Partition) {
        pairs(s, services, links)
    } else {
        Targets::new()
    };
    for list in [&mut of_services, &mut of_links, &mut machine, &mut pairs] {
        list.retain(|(_, level)| *level != Level::Off);
        list.sort_unstable();
    }
    AllTargets {
        services: of_services,
        links: of_links,
        machine,
        pairs,
    }
}

/// Every two services that may be touched and share a network, with the higher of their levels.
fn pairs(s: &Settings, services: &[Service], links: &[Link]) -> Targets {
    let touched: Vec<(u8, Level)> = services
        .iter()
        .map(|v| (v.number, s.level_of(v)))
        .filter(|(_, level)| *level != Level::Off)
        .collect();
    let networks = |n: u8| links.iter().filter(move |l| l.service == n);
    let share = |a: u8, b: u8| networks(a).any(|x| networks(b).any(|y| x.network == y.network));
    let mut out = Targets::new();
    for (a, level_a) in &touched {
        for (b, level_b) in touched.iter().filter(|(b, _)| b > a) {
            if let Some(two) = Groups::new(1 << a, 1 << b).filter(|_| share(*a, *b)) {
                out.push((Target::Groups(two), *level_a.max(level_b)));
            }
        }
    }
    out
}

/// The two that were picked on different sides, and every other service of `pairs` on the side that its bit of `draw` says.
/// Whoever is in no pair reaches both groups.
fn split(picked: Target, pairs: &Targets, draw: u64) -> Target {
    let bits = |t: &Target| match t {
        Target::Groups(g) => g.bits(),
        _ => (0, 0),
    };
    let all = pairs.iter().fold(0, |all, (t, _)| {
        let (a, b) = bits(t);
        all | a | b
    });
    let (a, b) = bits(&picked);
    let others = all & !(a | b);
    let to_second = others & draw as u32;
    Groups::new(a | (others & !to_second), b | to_second).map_or(picked, Target::Groups)
}

fn pick(from: &Targets, draw: u64) -> Option<Target> {
    let total: u64 = from.iter().map(|(_, level)| weight(*level)).sum();
    let mut left = draw.checked_rem(total)?;
    for (target, level) in from {
        if left < weight(*level) {
            return Some(*target);
        }
        left -= weight(*level);
    }
    None
}

/// One of `doublings` doublings of `least`, then a value inside it: short ones are as likely as long ones.
const fn spread(least: u64, doublings: u64, which: u64, inside: u64) -> u64 {
    let base = least << (which % doublings);
    base + inside % base
}

fn check_names(s: &Settings, services: &[Service], links: &[Link]) -> Result<(), PlanError> {
    let numbers: BTreeSet<u8> = services.iter().map(|v| v.number).collect();
    if numbers.len() != services.len() || numbers.iter().any(|n| usize::from(*n) >= MAX_SERVICES) {
        return Err(PlanError::Services);
    }
    let distinct: BTreeSet<&Link> = links.iter().collect();
    if distinct.len() != links.len()
        || links
            .iter()
            .any(|l| !numbers.contains(&l.service) || usize::from(l.network) >= MAX_NETWORKS)
    {
        return Err(PlanError::Links);
    }
    for (name, level) in &s.services {
        let Some(service) = services.iter().find(|v| v.name == *name) else {
            return Err(PlanError::UnknownService(name.clone()));
        };
        if service.is_test
            && *level != Level::Off
            && !s
                .kinds
                .iter()
                .any(|k| k.on_link() || *k == FaultKind::Partition)
        {
            return Err(PlanError::TestService(name.clone()));
        }
    }
    Ok(())
}

impl Schedule {
    /// The faults `seed` gives. A fault that would touch a target another one is already on is left out, so there may be fewer
    /// than the level's least.
    pub fn plan(
        seed: u64,
        settings: &Settings,
        services: &[Service],
        links: &[Link],
    ) -> Result<Schedule, PlanError> {
        settings.check()?;
        check_names(settings, services, links)?;
        let window_ns = u64::from(settings.window_ms) * NS_PER_MS;
        let targets = targets(settings, services, links);
        let kinds: Vec<FaultKind> = FaultKind::ALL
            .into_iter()
            .filter(|k| settings.kinds.contains(k) && !targets.of(*k).is_empty())
            .collect();
        let lists = [
            &targets.services,
            &targets.links,
            &targets.machine,
            &targets.pairs,
        ];
        let levels = lists.into_iter().flatten().map(|(_, level)| *level);
        let highest = levels.max().unwrap_or(Level::Off);

        let mut faults: Vec<Fault> = Vec::new();
        if !kinds.is_empty() {
            let mut rng = Rng::new(Rng::new(seed ^ STREAM).next_u64());
            let (least, most) = count_range(highest);
            let count = least + rng.next_u64() % (most - least + 1);
            for _ in 0..count {
                let draws: [u64; DRAWS] = std::array::from_fn(|_| rng.next_u64());
                let kind = kinds[(draws[0] % kinds.len() as u64) as usize];
                let Some(target) = pick(targets.of(kind), draws[1]) else {
                    continue;
                };
                let target = match kind {
                    FaultKind::Partition => split(target, &targets.pairs, draws[7]),
                    _ => target,
                };
                let fault = draw_fault(kind, target, window_ns, &draws);
                if !faults.iter().any(|f| f.clashes(&fault)) {
                    faults.push(fault);
                }
            }
        }
        // A stable sort: two faults at one moment stay in the order they were drawn.
        faults.sort_by_key(|f| f.start_ns);
        for (number, fault) in (1..).zip(&mut faults) {
            fault.number = number;
        }
        Ok(Schedule {
            window_ns,
            start: settings.start,
            faults,
        })
    }
}

/// A fault without its number.
fn draw_fault(kind: FaultKind, target: Target, window_ns: u64, draws: &[u64; DRAWS]) -> Fault {
    let length_ns = match kind {
        FaultKind::Kill => 0,
        _ => spread(MIN_LENGTH_NS, LENGTH_DOUBLINGS, draws[2], draws[3]).min(window_ns / 2),
    };
    let (delay_least, loss_least) = (*DELAY_US.start(), *LOSS_PERMILLE.start());
    let loss_values = LOSS_PERMILLE.end().abs_diff(loss_least) + 1;
    // All are far below 2^31: at most 256,000, 500 and 6,553,600.
    let drawn = |least: i32, doublings: u64| {
        spread(least.unsigned_abs().into(), doublings, draws[5], draws[6]) as i32
    };
    let amount = match kind {
        FaultKind::Delay => drawn(delay_least, DELAY_DOUBLINGS),
        FaultKind::Loss => loss_least + (draws[5] % u64::from(loss_values)) as i32,
        FaultKind::Clock => {
            let size = drawn(*CLOCK_MS.start(), CLOCK_DOUBLINGS).min(*CLOCK_MS.end());
            if draws[7].is_multiple_of(2) {
                size
            } else {
                -size
            }
        }
        _ => 0,
    };
    Fault {
        number: 0,
        kind,
        target,
        start_ns: draws[4] % (window_ns - length_ns + 1),
        length_ns,
        amount,
        seed: if kind == FaultKind::Loss { draws[7] } else { 0 },
    }
}
