//! The schedule's text, for a program that carries it out elsewhere (a guest). There is one way to write a schedule, and anything else is refused, on both sides.
//!
//! ```text
//! hs-faults 1
//! run <window ns> <test|asked>
//! fault <number> <kind> <service> <network or -> <start ns> <length ns> <amount> <seed>
//! end <count>
//! ```
//!
//! The clock's fault is done to the whole machine: its service is `-` too, and its amount may have a minus sign.
//! A partition has its two groups in place of a service and a network. Each is a number with one bit for each service, the lowest
//! for service 0, and the first group is the one with the lowest service.
//!
//! In its field the text is followed by spaces up to [`FIELD_BYTES`], so that a schedule never changes how much is read.
use super::{
    Fault, FaultKind, Groups, Link, Schedule, Start, Target, CLOCK_MS, DELAY_US, LOSS_PERMILLE,
    MAX_FAULTS, MAX_FAULT_NUMBER, MAX_LENGTH_NS, MAX_NETWORKS, MAX_SERVICES, MAX_WINDOW_MS,
    MIN_LENGTH_NS, MIN_WINDOW_MS, NS_PER_MS,
};
use std::fmt;

/// The size of the field.
pub const FIELD_BYTES: usize = 4096;
const FIRST: &str = "hs-faults 1";

/// The line a schedule's text is wrong at, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextError(pub usize);

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the fault schedule is wrong at line {}", self.0)
    }
}

impl std::error::Error for TextError {}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fault {} {} ", self.number, self.kind.as_str())?;
        match self.target {
            Target::Service(n) => write!(f, "{n} -")?,
            Target::Link(l) => write!(f, "{} {}", l.service, l.network)?,
            Target::Machine => write!(f, "- -")?,
            Target::Groups(g) => {
                let (first, second) = g.bits();
                write!(f, "{first} {second}")?;
            }
        }
        write!(
            f,
            " {} {} {} {}",
            self.start_ns, self.length_ns, self.amount, self.seed
        )
    }
}

/// A decimal number the way it is written here: digits only, no zero in front.
pub(super) fn number(word: &str) -> Option<u64> {
    let digits = word.bytes().all(|b| b.is_ascii_digit());
    let plain = digits && (word.len() == 1 || !word.starts_with('0'));
    word.parse().ok().filter(|_| plain)
}

/// A number below `limit`.
pub(super) fn index(word: &str, limit: usize) -> Option<u8> {
    let n = number(word)?;
    u8::try_from(n).ok().filter(|_| n < limit as u64)
}

/// The number of a fault.
pub(super) fn fault_number(word: &str) -> Option<u8> {
    index(word, usize::from(MAX_FAULT_NUMBER) + 1).filter(|n| *n > 0)
}

fn read_groups(first: &str, second: &str) -> Option<Groups> {
    let bits = |word| u32::try_from(number(word)?).ok();
    let groups = (bits(first)?, bits(second)?);
    Groups::new(groups.0, groups.1).filter(|g| g.bits() == groups)
}

fn read_fault(line: &str, window_ns: u64) -> Option<Fault> {
    let words: Vec<&str> = line.split(' ').collect();
    let ["fault", nr, kind, service, network, start, length, amount, seed] = words[..] else {
        return None;
    };
    let kind = FaultKind::parse(kind)?;
    let target = match (service, network) {
        ("-", "-") if kind == FaultKind::Clock => Target::Machine,
        _ if kind == FaultKind::Clock => return None,
        _ if kind == FaultKind::Partition => Target::Groups(read_groups(service, network)?),
        _ if kind.on_link() => Target::Link(Link {
            service: index(service, MAX_SERVICES)?,
            network: index(network, MAX_NETWORKS)?,
        }),
        (_, "-") => Target::Service(index(service, MAX_SERVICES)?),
        _ => return None,
    };
    let (sign, amount) = match amount.strip_prefix('-') {
        Some(size) if kind == FaultKind::Clock => (-1, size),
        _ => (1, amount),
    };
    let fault = Fault {
        number: fault_number(nr)?,
        kind,
        target,
        start_ns: number(start)?,
        length_ns: number(length)?,
        amount: sign * i32::try_from(number(amount)?).ok()?,
        seed: number(seed)?,
    };
    in_range(&fault, window_ns).then_some(fault)
}

fn in_range(f: &Fault, window_ns: u64) -> bool {
    let length = match f.kind {
        FaultKind::Kill => f.length_ns == 0,
        _ => (MIN_LENGTH_NS..=MAX_LENGTH_NS).contains(&f.length_ns),
    };
    let amount = match f.kind {
        FaultKind::Delay => DELAY_US.contains(&f.amount),
        FaultKind::Loss => LOSS_PERMILLE.contains(&f.amount),
        FaultKind::Clock => CLOCK_MS.contains(&f.amount.abs()),
        _ => f.amount == 0,
    };
    let seed = f.kind == FaultKind::Loss || f.seed == 0;
    let end = f.start_ns.checked_add(f.length_ns);
    length && amount && seed && end.is_some_and(|end| end <= window_ns)
}

fn read_run(line: &str) -> Option<(u64, Start)> {
    let (window, start) = line.strip_prefix("run ")?.split_once(' ')?;
    let range = u64::from(MIN_WINDOW_MS) * NS_PER_MS..=u64::from(MAX_WINDOW_MS) * NS_PER_MS;
    let window = number(window).filter(|w| range.contains(w))?;
    Some((window, Start::parse(start)?))
}

impl Schedule {
    pub fn to_text(&self) -> String {
        let mut out = format!("{FIRST}\nrun {} {}\n", self.window_ns, self.start.as_str());
        for fault in &self.faults {
            out.push_str(&format!("{fault}\n"));
        }
        out.push_str(&format!("end {}\n", self.faults.len()));
        out
    }

    /// The text, filled up with spaces to [`FIELD_BYTES`].
    pub fn to_field(&self) -> Vec<u8> {
        let mut out = self.to_text().into_bytes();
        debug_assert!(out.len() <= FIELD_BYTES);
        out.resize(FIELD_BYTES, b' ');
        out
    }

    /// Reads a schedule's text, with or without the spaces after it.
    pub fn parse(bytes: &[u8]) -> Result<Schedule, TextError> {
        if bytes.len() > FIELD_BYTES || !bytes.is_ascii() {
            return Err(TextError(1));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| TextError(1))?;
        // What follows the last newline: the spaces, or a line that was not ended.
        let (body, rest) = text.rsplit_once('\n').ok_or(TextError(1))?;
        let lines: Vec<&str> = body.split('\n').collect();
        if !rest.bytes().all(|b| b == b' ') {
            return Err(TextError(lines.len() + 1));
        }
        if lines[0] != FIRST {
            return Err(TextError(1));
        }
        let (window_ns, start) = lines.get(1).and_then(|l| read_run(l)).ok_or(TextError(2))?;
        let mut faults: Vec<Fault> = Vec::new();
        for (at, line) in lines.iter().enumerate().skip(2) {
            let wrong = TextError(at + 1);
            if let Some(count) = line.strip_prefix("end ") {
                let right = number(count) == Some(faults.len() as u64) && at + 1 == lines.len();
                return right
                    .then_some(Schedule {
                        window_ns,
                        start,
                        faults,
                    })
                    .ok_or(wrong);
            }
            let fault = read_fault(line, window_ns).ok_or(wrong)?;
            let follows = faults
                .last()
                .is_none_or(|l| l.number < fault.number && l.start_ns <= fault.start_ns);
            if !follows || faults.len() == MAX_FAULTS || faults.iter().any(|f| f.clashes(&fault)) {
                return Err(wrong);
            }
            faults.push(fault);
        }
        Err(TextError(lines.len() + 1))
    }
}
