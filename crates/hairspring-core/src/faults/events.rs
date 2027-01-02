//! The guest's `HS_EVENT <seq> <vtime_ns> <kind> <service or link> <detail>` lines. A service is its number, a link is
//! `<service>/<network>`, and neither is `-`. The detail is one word, percent-encoded, or `-` when there is none.
//!
//! What a fault did has `on:<number>`, `off:<number>` or `skip:<number>` as its detail, with its number in the schedule:
//!
//! | fault   | begins            | ends             |
//! |---------|-------------------|------------------|
//! | kill    | `stop` `on:`      |                  |
//! | restart | `stop` `on:`      | `start` `off:`   |
//! | pause   | `pause` `on:`     | `resume` `off:`  |
//! | cut     | `cut` `on:`       | `heal` `off:`    |
//! | delay   | `delay` `on:`     | `delay` `off:`   |
//! | loss    | `loss` `on:`      | `loss` `off:`    |
//! | clock   | `clock` `on:`     | `clock` `off:`   |
//! | partition | `partition` `on:` | `partition` `off:` |
//!
//! `skip:` comes with the word of the beginning: the fault was left out, because its service had ended by itself. The faults of a clock
//! and a partition are about no service, so they are never left out. Which groups a partition has is in the schedule.
//! The guest is not trusted: a line that is not exactly right is an error, and no error repeats what the line held.
use super::text::{fault_number, index, number};
use super::{Link, MAX_NETWORKS, MAX_SERVICES};

/// Longest event line that is read.
pub const MAX_EVENT_LINE: usize = 512;
const MARK: &[u8] = b"HS_EVENT";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// A service was started, was stopped by the supervisor, or ended by itself (the detail is then its exit code).
    Start,
    Stop,
    End,
    /// The health checks of a service that was started again say it is up, or they have given up on it (the detail is then the
    /// check's last exit code).
    Healthy,
    Unhealthy,
    /// Nothing passes on a link, and it does again.
    Cut,
    Heal,
    /// A service gets no processor time, and it does again.
    Pause,
    Resume,
    /// Packets on a link arrive later, or some are dropped: the detail says whether that began or ended.
    Delay,
    Loss,
    /// The machine's wall clock was set wrong, or right again.
    Clock,
    /// Nothing passes between two groups of services, or it does again.
    Partition,
    /// The test asked for no faults, or for faults. `Go` is also the start of a window that begins with the test.
    Quiet,
    Go,
    /// The window is over: no fault is active and none will come.
    Over,
    /// A new seed's schedule was taken: see [`Taken`].
    Branch,
    /// A command helper did something.
    Helper,
}

/// What an event says about a fault of the schedule, with the fault's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultStep {
    Began(u8),
    Ended(u8),
    /// It was left out: its service had ended by itself.
    Skipped(u8),
}

/// What a [`EventKind::Branch`] event says: `seed:<seed>,at:<moment>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub seed: u64,
    pub at: TakenAt,
}

/// When the schedule of a new seed took the place of the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakenAt {
    /// Before the window had begun, so all of its faults are the new seed's: `-`.
    BeforeWindow,
    /// This many nanoseconds into the window.
    Window(u64),
    /// The test had ended, so none of its faults came: `end`.
    AfterTest,
}

impl TakenAt {
    pub fn parse(word: &str) -> Option<TakenAt> {
        match word {
            "-" => Some(TakenAt::BeforeWindow),
            "end" => Some(TakenAt::AfterTest),
            ns => number(ns).map(TakenAt::Window),
        }
    }
}

impl std::fmt::Display for TakenAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TakenAt::BeforeWindow => f.write_str("-"),
            TakenAt::Window(ns) => write!(f, "{ns}"),
            TakenAt::AfterTest => f.write_str("end"),
        }
    }
}

impl EventKind {
    pub const ALL: [EventKind; 18] = [
        EventKind::Start,
        EventKind::Stop,
        EventKind::End,
        EventKind::Healthy,
        EventKind::Unhealthy,
        EventKind::Cut,
        EventKind::Heal,
        EventKind::Pause,
        EventKind::Resume,
        EventKind::Delay,
        EventKind::Loss,
        EventKind::Clock,
        EventKind::Partition,
        EventKind::Quiet,
        EventKind::Go,
        EventKind::Over,
        EventKind::Branch,
        EventKind::Helper,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            EventKind::Start => "start",
            EventKind::Stop => "stop",
            EventKind::End => "end",
            EventKind::Healthy => "healthy",
            EventKind::Unhealthy => "unhealthy",
            EventKind::Cut => "cut",
            EventKind::Heal => "heal",
            EventKind::Pause => "pause",
            EventKind::Resume => "resume",
            EventKind::Delay => "delay",
            EventKind::Loss => "loss",
            EventKind::Clock => "clock",
            EventKind::Partition => "partition",
            EventKind::Quiet => "quiet",
            EventKind::Go => "go",
            EventKind::Over => "over",
            EventKind::Branch => "branch",
            EventKind::Helper => "helper",
        }
    }

    pub fn parse(word: &str) -> Option<EventKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == word)
    }

    /// Whether this kind of event may be about `target`.
    fn suits(self, target: EventTarget) -> bool {
        match self {
            EventKind::Cut | EventKind::Heal | EventKind::Delay | EventKind::Loss => {
                matches!(target, EventTarget::Link(_))
            }
            EventKind::Start
            | EventKind::Stop
            | EventKind::End
            | EventKind::Healthy
            | EventKind::Unhealthy
            | EventKind::Pause
            | EventKind::Resume
            | EventKind::Helper => matches!(target, EventTarget::Service(_)),
            EventKind::Clock
            | EventKind::Partition
            | EventKind::Quiet
            | EventKind::Go
            | EventKind::Over
            | EventKind::Branch => target == EventTarget::None,
        }
    }

    /// Whether this kind of event may say `step`.
    const fn may_say(self, step: FaultStep) -> bool {
        match step {
            FaultStep::Began(_) if matches!(self, EventKind::Clock | EventKind::Partition) => true,
            FaultStep::Began(_) | FaultStep::Skipped(_) => matches!(
                self,
                EventKind::Stop
                    | EventKind::Pause
                    | EventKind::Cut
                    | EventKind::Delay
                    | EventKind::Loss
            ),
            FaultStep::Ended(_) => matches!(
                self,
                EventKind::Start
                    | EventKind::Resume
                    | EventKind::Heal
                    | EventKind::Delay
                    | EventKind::Loss
                    | EventKind::Clock
                    | EventKind::Partition
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventTarget {
    None,
    Service(u8),
    Link(Link),
}

impl EventTarget {
    fn parse(word: &str) -> Option<EventTarget> {
        if word == "-" {
            return Some(EventTarget::None);
        }
        let Some((service, network)) = word.split_once('/') else {
            return index(word, MAX_SERVICES).map(EventTarget::Service);
        };
        Some(EventTarget::Link(Link {
            service: index(service, MAX_SERVICES)?,
            network: index(network, MAX_NETWORKS)?,
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub seq: u64,
    pub vtime_ns: u64,
    pub kind: EventKind,
    pub target: EventTarget,
    /// Decoded, and from the guest: any bytes.
    pub detail: Vec<u8>,
}

impl Event {
    /// What it says about a fault of the schedule, or `None` when it is about something else.
    pub fn fault(&self) -> Option<FaultStep> {
        let detail = std::str::from_utf8(&self.detail).ok()?;
        let (word, number) = detail.split_once(':')?;
        let number = || fault_number(number);
        match word {
            "on" => number().map(FaultStep::Began),
            "off" => number().map(FaultStep::Ended),
            "skip" => number().map(FaultStep::Skipped),
            _ => None,
        }
    }

    /// The new seed that the trial went on with, when that is what the event is about.
    pub fn taken(&self) -> Option<Taken> {
        let detail = std::str::from_utf8(&self.detail).ok()?;
        let (seed, at) = detail.strip_prefix("seed:")?.split_once(",at:")?;
        let taken = Taken {
            seed: number(seed)?,
            at: TakenAt::parse(at)?,
        };
        (self.kind == EventKind::Branch).then_some(taken)
    }

    /// Whether the kind, the target and the detail go together.
    fn holds_together(&self) -> bool {
        let of_fault = [&b"on:"[..], b"off:", b"skip:"]
            .iter()
            .any(|p| self.detail.starts_with(p));
        self.kind.suits(self.target)
            && (self.kind != EventKind::Branch || self.taken().is_some())
            && (!of_fault || self.fault().is_some_and(|step| self.kind.may_say(step)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventError {
    /// The line is not written the way an event is.
    Form,
    /// Its number is not one more than the last one's.
    Sequence,
    /// Its time is before the last one's.
    Time,
}

impl std::fmt::Display for EventError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EventError::Form => "an event line of the guest is malformed",
            EventError::Sequence => "an event line of the guest is missing or repeated",
            EventError::Time => "an event line of the guest goes back in time",
        })
    }
}

impl std::error::Error for EventError {}

/// Reads one trial's lines in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventLog {
    seq: u64,
    vtime_ns: u64,
}

impl EventLog {
    /// The event `line` holds (without its newline), or `None` for any other line.
    pub fn read(&mut self, line: &[u8]) -> Result<Option<Event>, EventError> {
        match line.strip_prefix(MARK) {
            None => return Ok(None),
            Some([]) => return Err(EventError::Form),
            Some([b' ', ..]) => {}
            Some(_) => return Ok(None),
        }
        let event = parse(line).ok_or(EventError::Form)?;
        if self.seq.checked_add(1) != Some(event.seq) {
            return Err(EventError::Sequence);
        }
        if event.vtime_ns < self.vtime_ns {
            return Err(EventError::Time);
        }
        self.seq = event.seq;
        self.vtime_ns = event.vtime_ns;
        Ok(Some(event))
    }
}

fn parse(line: &[u8]) -> Option<Event> {
    if line.len() > MAX_EVENT_LINE {
        return None;
    }
    let words: Vec<&str> = std::str::from_utf8(line).ok()?.split(' ').collect();
    let [_, seq, vtime, kind, target, detail] = words[..] else {
        return None;
    };
    let event = Event {
        seq: number(seq)?,
        vtime_ns: number(vtime)?,
        kind: EventKind::parse(kind)?,
        target: EventTarget::parse(target)?,
        detail: decode(detail)?,
    };
    event.holds_together().then_some(event)
}

const fn is_plain(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'.' | b'_' | b'/' | b':' | b'=' | b',' | b'@' | b'+' | b'-'
        )
}

/// Undoes the percent-encoding. A byte that needn't be encoded and is, or the other way round, is refused.
fn decode(word: &str) -> Option<Vec<u8>> {
    if word == "-" {
        return Some(Vec::new());
    }
    let hex = |b: Option<u8>| match b? {
        d @ b'0'..=b'9' => Some(d - b'0'),
        d @ b'A'..=b'F' => Some(d - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(word.len());
    let mut bytes = word.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let value = hex(bytes.next())? << 4 | hex(bytes.next())?;
            out.push(Some(value).filter(|v| !is_plain(*v))?);
        } else {
            out.push(Some(b).filter(|b| is_plain(*b))?);
        }
    }
    Some(out).filter(|o| !o.is_empty())
}
