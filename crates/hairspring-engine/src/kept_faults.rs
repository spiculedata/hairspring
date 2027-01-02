//! What a run keeps of the events of one trial with several services, and of the faults that its seed planned (experimental):
//! `events` and `faults` in the trial's kept output. A backend writes them, and the service checks them before it stores or serves them.
//!
//! Every time is guest time in nanoseconds since the test started, which follows the read of the seed at once.
use crate::branch::MAX_BRANCH_LEVELS;
use crate::kept_order::Came;
use crate::kept_output::MAX_SERVICE_NAME_BYTES;
use crate::trial_log::decimal;
use hairspring_core::faults::{
    Event, EventTarget, FaultKind, FaultStep, Schedule, Start, TakenAt, Target, CLOCK_MS, DELAY_US,
    LOSS_PERMILLE, MAX_FAULTS, MAX_SERVICES,
};
use serde::{Deserialize, Serialize};

/// The keys in a trial's kept output.
pub const EVENTS_KEY: &str = "events";
pub const FAULTS_KEY: &str = "faults";
/// Most events that are kept, and most bytes of them as JSON; the first ones are.
pub const MAX_KEPT_EVENTS: usize = 512;
pub const MAX_EVENTS_JSON_BYTES: usize = 64 * 1024;
pub const MAX_EVENT_DETAIL_BYTES: usize = 200;
const MAX_EVENT_KIND_BYTES: usize = 16;

/// The names behind the numbers that the guest uses.
#[derive(Debug, Clone, Copy)]
pub struct Names<'a> {
    pub services: &'a [String],
    pub networks: &'a [String],
}

impl Names<'_> {
    fn of(&self, service: u8, network: Option<u8>) -> Option<(String, Option<String>)> {
        let network = match network {
            None => None,
            Some(n) => Some(kept_name(self.networks.get(usize::from(n))?)),
        };
        let service = self.services.get(usize::from(service))?;
        Some((kept_name(service), network))
    }
}

/// `name` as it is kept: a pack may have a network name of any length and with any character, and what is not sound is refused with
/// the whole result. A name that is too long ends with `...`.
fn kept_name(name: &str) -> String {
    const CUT: &str = "...";
    let plain: String = name
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    if plain.is_empty() {
        return "?".into();
    }
    if plain.len() <= MAX_SERVICE_NAME_BYTES {
        return plain;
    }
    let mut ends = (0..=MAX_SERVICE_NAME_BYTES - CUT.len()).rev();
    let end = ends.find(|at| plain.is_char_boundary(*at)).unwrap_or(0);
    format!("{}{CUT}", &plain[..end])
}

/// What the guest says that happened. All of it is its own word: it is shown, and no verdict rests on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptEvents {
    pub list: Vec<KeptEvent>,
    /// How many more there were.
    pub lost: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptEvent {
    pub seq: u64,
    pub at_ns: u64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// The number of the planned fault it belongs to. `detail` says whether that begins (`on:`), ends (`off:`) or was left out (`skip:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<u8>,
    /// As the guest wrote it, for `end` and `unhealthy` a code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

fn is_line(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && !text.chars().any(char::is_control)
}

fn is_name(name: &str) -> bool {
    is_line(name, MAX_SERVICE_NAME_BYTES)
}

impl KeptEvent {
    /// `None` for one about a service or network that there is not.
    fn of(event: &Event, start_ns: u64, names: Names) -> Option<KeptEvent> {
        let (service, network) = match event.target {
            EventTarget::None => (None, None),
            EventTarget::Service(n) => (Some(names.of(n, None)?.0), None),
            EventTarget::Link(link) => {
                let (service, network) = names.of(link.service, Some(link.network))?;
                (Some(service), network)
            }
        };
        let fault = event.fault().map(|step| match step {
            FaultStep::Began(n) | FaultStep::Ended(n) | FaultStep::Skipped(n) => n,
        });
        let detail = String::from_utf8_lossy(&event.detail);
        Some(KeptEvent {
            seq: event.seq,
            at_ns: event.vtime_ns.saturating_sub(start_ns),
            kind: event.kind.as_str().to_string(),
            service,
            network,
            fault,
            detail: Some(detail.into_owned())
                .filter(|d| d != "-" && is_line(d, MAX_EVENT_DETAIL_BYTES)),
        })
    }

    fn is_sound(&self) -> bool {
        let is_word = |k: &str| {
            (1..=MAX_EVENT_KIND_BYTES).contains(&k.len())
                && k.bytes().all(|b| b.is_ascii_lowercase())
        };
        is_word(&self.kind)
            && self.service.as_deref().is_none_or(is_name)
            && self.network.as_deref().is_none_or(is_name)
            && self
                .detail
                .as_deref()
                .is_none_or(|d| is_line(d, MAX_EVENT_DETAIL_BYTES))
    }
}

impl KeptEvents {
    /// The events of a trial, all of them since its save.
    pub fn new(events: &[Event], names: Names) -> KeptEvents {
        let start_ns = events.first().map_or(0, |e| e.vtime_ns);
        let (mut list, mut bytes) = (Vec::new(), 0);
        for event in events.iter().take(MAX_KEPT_EVENTS) {
            let Some(kept) = KeptEvent::of(event, start_ns, names) else {
                break;
            };
            bytes += serde_json::json!(kept).to_string().len() + 1;
            if bytes > MAX_EVENTS_JSON_BYTES {
                break;
            }
            list.push(kept);
        }
        let lost = (events.len() - list.len()) as u64;
        KeptEvents { list, lost }
    }

    /// Whether it can be stored and shown. It comes from a worker, so nothing about it is a given.
    pub fn is_sound(&self) -> bool {
        self.list.len() <= MAX_KEPT_EVENTS && self.list.iter().all(KeptEvent::is_sound)
    }
}

/// The only word that [`KeptPlan::start`] may hold.
pub const ASKED: &str = "asked";

/// The faults that a trial's seed planned. The host writes it from its own schedule. Of the guest's words only the moments in
/// `seeds` take part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptPlan {
    /// How long the time for faults is. It begins with the test, or as `start` says, and stands still from a `quiet` event to the next `go`.
    pub window_ns: u64,
    /// [`ASKED`] when it begins at the test's first `go`. A trial without that event then met no fault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// For a trial that went on from a point of another. With the target's settings it gives `planned` again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seeds: Option<PlannedSeeds>,
    pub planned: Vec<PlannedFault>,
}

/// The seeds that `planned` was drawn from: what had begun when a seed was taken stays, and what comes later is that seed's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedSeeds {
    /// The one that the first trial started with.
    #[serde(with = "decimal")]
    pub first: u64,
    /// Those that were taken after it, in order. The last is the trial's own.
    pub taken: Vec<TakenSeed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakenSeed {
    #[serde(with = "decimal")]
    pub seed: u64,
    /// The moment on the clock of the time for faults: a whole number of nanoseconds, `-` before that time had begun, or `end` when
    /// the test had ended.
    pub at: String,
}

impl TakenSeed {
    pub fn new(seed: u64, at: TakenAt) -> TakenSeed {
        TakenSeed {
            seed,
            at: at.to_string(),
        }
    }

    pub fn at(&self) -> Option<TakenAt> {
        TakenAt::parse(&self.at)
    }
}

impl PlannedSeeds {
    fn is_sound(&self) -> bool {
        (1..=MAX_BRANCH_LEVELS).contains(&self.taken.len())
            && self.taken.iter().all(|t| t.at().is_some())
    }

    /// The schedule of a trial that took these seeds, when `draw` gives a seed's own. `None` when they can't belong together.
    pub fn schedule<E>(
        &self,
        mut draw: impl FnMut(u64) -> Result<Schedule, E>,
    ) -> Result<Option<Schedule>, E> {
        let mut schedule = draw(self.first)?;
        for taken in &self.taken {
            let new = draw(taken.seed)?;
            let next = match taken.at() {
                Some(TakenAt::BeforeWindow) => schedule.branched(None, &new),
                Some(TakenAt::Window(ns)) => schedule.branched(Some(ns), &new),
                Some(TakenAt::AfterTest) => Some(schedule),
                None => None,
            };
            let Some(next) = next else {
                return Ok(None);
            };
            schedule = next;
        }
        Ok(Some(schedule))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedFault {
    pub number: u8,
    pub kind: String,
    /// None for a clock, which is the whole machine's, and for a partition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// For a fault of a service's link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// The services on each side of a partition, which no other kind has. Whoever is in neither reaches both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<[Vec<String>; 2]>,
    /// On the clock of the time for faults.
    pub start_ns: u64,
    pub length_ns: u64,
    /// Microseconds that a delay adds, packets in a thousand that a loss drops, or milliseconds that a clock jumps, below 0 for
    /// backwards. Other kinds have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i32>,
}

impl PlannedFault {
    fn is_sound_partition(&self) -> bool {
        let is_group = |g: &Vec<String>| !g.is_empty() && g.iter().all(|n| is_name(n));
        let has_groups = self
            .groups
            .as_ref()
            .is_some_and(|[a, b]| is_group(a) && is_group(b) && a.len() + b.len() <= MAX_SERVICES);
        has_groups && self.service.is_none() && self.network.is_none() && self.amount.is_none()
    }

    fn is_sound(&self) -> bool {
        let kind = FaultKind::parse(&self.kind);
        if kind == Some(FaultKind::Partition) {
            return self.is_sound_partition();
        }
        if self.groups.is_some() {
            return false;
        }
        let amount = match kind {
            None => return false,
            Some(FaultKind::Delay) => self.amount.is_some_and(|a| DELAY_US.contains(&a)),
            Some(FaultKind::Loss) => self.amount.is_some_and(|a| LOSS_PERMILLE.contains(&a)),
            Some(FaultKind::Clock) => {
                let is_in_range = |a: i32| CLOCK_MS.contains(&a.saturating_abs());
                let has_target = self.service.is_some() || self.network.is_some();
                return self.amount.is_some_and(is_in_range) && !has_target;
            }
            Some(_) => self.amount.is_none(),
        };
        amount
            && self.service.as_deref().is_some_and(is_name)
            && self.network.as_deref().is_none_or(is_name)
    }
}

impl KeptPlan {
    pub fn new(schedule: &Schedule, names: Names) -> KeptPlan {
        let planned = schedule.faults().iter().filter_map(|f| {
            let (mut service, mut network, mut groups) = (None, None, None);
            match f.target {
                Target::Service(n) => service = Some(names.of(n, None)?.0),
                Target::Link(link) => {
                    let (of, on) = names.of(link.service, Some(link.network))?;
                    (service, network) = (Some(of), on);
                }
                Target::Machine => {}
                Target::Groups(g) => {
                    let name = |n| Some(names.of(n, None)?.0);
                    let first: Option<Vec<String>> = g.first().map(name).collect();
                    let second: Option<Vec<String>> = g.second().map(name).collect();
                    groups = Some([first?, second?]);
                }
            }
            Some(PlannedFault {
                number: f.number,
                kind: f.kind.as_str().to_string(),
                service,
                network,
                groups,
                start_ns: f.start_ns,
                length_ns: f.length_ns,
                amount: Some(f.amount).filter(|a| *a != 0),
            })
        });
        KeptPlan {
            window_ns: schedule.window_ns(),
            start: (schedule.start() == Start::WhenAsked).then(|| ASKED.to_string()),
            seeds: None,
            planned: planned.collect(),
        }
    }

    pub fn from_seeds(self, seeds: Option<PlannedSeeds>) -> KeptPlan {
        KeptPlan { seeds, ..self }
    }

    pub fn is_sound(&self) -> bool {
        self.start.as_deref().is_none_or(|s| s == ASKED)
            && self.seeds.as_ref().is_none_or(PlannedSeeds::is_sound)
            && self.planned.len() <= MAX_FAULTS
            && self.planned.iter().all(PlannedFault::is_sound)
    }
}

/// What a backend has of these for a trial, and in which order output and events came. A trial without them has none of the keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptHappenings {
    pub events: Option<KeptEvents>,
    pub faults: Option<KeptPlan>,
    /// Every line of every stream, and the events.
    pub order: Option<Vec<Came>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_core::faults::EventLog;

    fn events(lines: &[String]) -> Vec<Event> {
        let mut log = EventLog::default();
        let read = lines.iter().map(|l| log.read(l.as_bytes()));
        read.map(|e| e.unwrap().unwrap()).collect()
    }

    fn texts(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    fn some() -> (KeptEvents, KeptPlan) {
        let (services, networks) = (texts(&["db", "web"]), texts(&["back"]));
        let names = Names {
            services: &services,
            networks: &networks,
        };
        let text = "hs-faults 1\nrun 5000000000 test\nfault 1 restart 0 - 1000000 2000000 0 0\nfault 3 cut 1 0 7000000 8000000 0 0\nend 2\n";
        let lines = texts(&[
            "HS_EVENT 1 30 start 1 -",
            "HS_EVENT 2 40 go - -",
            "HS_EVENT 3 1000050 stop 0 on:1",
            "HS_EVENT 4 1000060 end 1 139",
            "HS_EVENT 5 7000050 cut 1/0 skip:3",
        ]);
        let schedule = Schedule::parse(text.as_bytes()).unwrap();
        (
            KeptEvents::new(&events(&lines), names),
            KeptPlan::new(&schedule, names),
        )
    }

    #[test]
    fn events_and_plan_are_kept_with_names_as_json_that_reads_back() {
        let (events, plan) = some();
        assert!(events.is_sound() && plan.is_sound());
        let json = serde_json::json!({"events": events, "faults": plan});
        assert_eq!(
            json,
            serde_json::json!({
                "events": {"lost": 0, "list": [
                    {"seq": 1, "at_ns": 0, "kind": "start", "service": "web"},
                    {"seq": 2, "at_ns": 10, "kind": "go"},
                    {"seq": 3, "at_ns": 1_000_020, "kind": "stop", "service": "db", "fault": 1, "detail": "on:1"},
                    {"seq": 4, "at_ns": 1_000_030, "kind": "end", "service": "web", "detail": "139"},
                    {"seq": 5, "at_ns": 7_000_020, "kind": "cut", "service": "web", "network": "back", "fault": 3, "detail": "skip:3"}]},
                "faults": {"window_ns": 5_000_000_000u64, "planned": [
                    {"number": 1, "kind": "restart", "service": "db", "start_ns": 1_000_000, "length_ns": 2_000_000},
                    {"number": 3, "kind": "cut", "service": "web", "network": "back", "start_ns": 7_000_000, "length_ns": 8_000_000}]}
            })
        );
        let read: KeptEvents = serde_json::from_value(json["events"].clone()).unwrap();
        assert_eq!(read, events);
        let read: KeptPlan = serde_json::from_value(json["faults"].clone()).unwrap();
        assert_eq!(read, plan);
    }

    #[test]
    fn what_could_not_be_shown_as_plain_text_is_not_sound() {
        let event = |change: &dyn Fn(&mut KeptEvent)| {
            let mut events = some().0;
            change(&mut events.list[4]);
            events.is_sound()
        };
        assert!(event(&|_| ()));
        assert!(!event(&|e| e.kind = "<b>".into()));
        assert!(!event(&|e| e.service = Some("a\nb".into())));
        assert!(!event(&|e| e.network = Some(String::new())));
        assert!(!event(&|e| e.detail = Some("x".repeat(201))));
        let plan = |change: &dyn Fn(&mut KeptPlan)| {
            let mut plan = some().1;
            change(&mut plan);
            plan.is_sound()
        };
        assert!(plan(&|_| ()));
        assert!(plan(&|p| p.start = Some("asked".into())));
        assert!(!plan(&|p| p.start = Some("test".into())));
        assert!(!plan(&|p| p.planned[0].kind = "x".into()));
        assert!(!plan(&|p| p.planned[0].service = Some("a\u{7}".into())));
        assert!(!plan(&|p| p.planned = vec![p.planned[0].clone(); 33]));
        assert!(!plan(&|p| p.planned[0].amount = Some(5)));
    }

    #[test]
    fn the_seeds_of_a_trial_from_a_point_are_kept_and_checked() {
        let seeds = PlannedSeeds {
            first: u64::MAX,
            taken: vec![TakenSeed::new(7, TakenAt::Window(1_204_000_000))],
        };
        let plan = some().1.from_seeds(Some(seeds.clone()));
        assert!(plan.is_sound());
        let json = serde_json::json!(plan);
        let wanted = serde_json::json!({
            "first": "18446744073709551615",
            "taken": [{"seed": "7", "at": "1204000000"}],
        });
        assert_eq!(json["seeds"], wanted);
        assert_eq!(serde_json::from_value::<KeptPlan>(json).unwrap(), plan);
        let with = |change: &dyn Fn(&mut PlannedSeeds)| {
            let mut seeds = seeds.clone();
            change(&mut seeds);
            plan.clone().from_seeds(Some(seeds)).is_sound()
        };
        assert!(!with(&|s| s.taken.clear()));
        assert!(!with(&|s| s.taken = vec![s.taken[0].clone(); 3]));
        assert!(!with(&|s| s.taken[0].at = "soon".into()));
        assert!(with(&|s| s.taken[0].at = "end".into()));
    }

    #[test]
    fn a_plan_that_waits_for_the_test_says_so() {
        let names = Names {
            services: &[],
            networks: &[],
        };
        let kept = |start: &str| {
            let text = format!("hs-faults 1\nrun 5000000000 {start}\nend 0\n");
            let plan = KeptPlan::new(&Schedule::parse(text.as_bytes()).unwrap(), names);
            assert!(plan.is_sound());
            let json = serde_json::json!(plan);
            assert_eq!(
                serde_json::from_value::<KeptPlan>(json.clone()).unwrap(),
                plan
            );
            json
        };
        assert_eq!(kept("asked")["start"], "asked");
        assert!(kept("test").get("start").is_none());
    }

    #[test]
    fn how_strong_a_delay_or_a_loss_was_is_kept_and_checked() {
        let schedule = "hs-faults 1\nrun 5000000000 test\nfault 1 delay 0 0 1000000 2000000 12500 0\nfault 2 loss 0 0 7000000 8000000 235 9\nend 2\n";
        let schedule = Schedule::parse(schedule.as_bytes()).unwrap();
        let (services, networks) = (texts(&["web"]), texts(&["back"]));
        let names = Names {
            services: &services,
            networks: &networks,
        };
        let plan = KeptPlan::new(&schedule, names);
        assert!(plan.is_sound());
        let json = serde_json::json!(plan);
        assert_eq!(json["planned"][0]["amount"], 12_500);
        assert_eq!(json["planned"][1]["amount"], 235);
        assert_eq!(serde_json::from_value::<KeptPlan>(json).unwrap(), plan);
        for (at, amount) in [
            (0, None),
            (0, Some(999)),
            (0, Some(256_001)),
            (1, None),
            (1, Some(9)),
            (1, Some(501)),
        ] {
            let mut wrong = plan.clone();
            wrong.planned[at].amount = amount;
            assert!(!wrong.is_sound(), "{at} {amount:?}");
        }
    }

    #[test]
    fn a_clock_jump_is_kept_with_its_direction_and_without_a_service() {
        let schedule =
            "hs-faults 1\nrun 5000000000 test\nfault 1 clock - - 1000000 2000000 -90500 0\nend 1\n";
        let schedule = Schedule::parse(schedule.as_bytes()).unwrap();
        let names = Names {
            services: &[],
            networks: &[],
        };
        let plan = KeptPlan::new(&schedule, names);
        assert!(plan.is_sound());
        assert_eq!(
            serde_json::json!(plan)["planned"][0],
            serde_json::json!({"number": 1, "kind": "clock", "start_ns": 1_000_000, "length_ns": 2_000_000, "amount": -90_500})
        );
        let wrong = |change: &dyn Fn(&mut PlannedFault)| {
            let mut plan = plan.clone();
            change(&mut plan.planned[0]);
            !plan.is_sound()
        };
        assert!(wrong(&|f| f.service = Some("db".into())));
        assert!(wrong(&|f| f.amount = None));
        assert!(wrong(&|f| f.amount = Some(-99)));
        assert!(wrong(&|f| f.amount = Some(i32::MIN)));
        assert!(wrong(&|f| f.kind = "pause".into()));
    }

    #[test]
    fn a_partition_is_kept_with_the_names_of_its_two_groups() {
        let schedule =
            "hs-faults 1\nrun 5000000000 test\nfault 2 partition 5 2 1000000 2000000 0 0\nend 1\n";
        let schedule = Schedule::parse(schedule.as_bytes()).unwrap();
        let services = texts(&["db", "web", "cache"]);
        let names = Names {
            services: &services,
            networks: &[],
        };
        let plan = KeptPlan::new(&schedule, names);
        assert!(plan.is_sound());
        let json = serde_json::json!(plan);
        assert_eq!(
            json["planned"][0],
            serde_json::json!({"number": 2, "kind": "partition", "groups": [["db", "cache"], ["web"]], "start_ns": 1_000_000, "length_ns": 2_000_000})
        );
        assert_eq!(serde_json::from_value::<KeptPlan>(json).unwrap(), plan);
        let wrong = |change: &dyn Fn(&mut PlannedFault)| {
            let mut plan = plan.clone();
            change(&mut plan.planned[0]);
            !plan.is_sound()
        };
        let groups = |a: &[&str], b: &[&str]| Some([texts(a), texts(b)]);
        assert!(!wrong(&|f| f.groups = groups(&["db"], &["web"])));
        assert!(wrong(&|f| f.groups = None));
        assert!(wrong(&|f| f.groups = groups(&["db"], &[])));
        assert!(wrong(&|f| f.groups = groups(&["db"], &["a\nb"])));
        assert!(wrong(&|f| f.groups = groups(&["db"; 32], &["web"])));
        assert!(wrong(&|f| f.service = Some("db".into())));
        assert!(wrong(&|f| f.network = Some("back".into())));
        assert!(wrong(&|f| f.amount = Some(1)));
        assert!(wrong(&|f| f.kind = "clock".into()));
        assert!(wrong(&|f| f.kind = "pause".into()));
        // No other kind has groups, whatever else is right about it.
        let mut other = some().1;
        other.planned[0].groups = groups(&["db"], &["web"]);
        assert!(!other.is_sound());
        // A schedule about a service there is not gives no such fault.
        let fewer = Names {
            services: &services[..2],
            networks: &[],
        };
        assert!(KeptPlan::new(&schedule, fewer).planned.is_empty());
    }

    #[test]
    fn whatever_a_network_is_called_the_result_can_be_stored() {
        let schedule =
            "hs-faults 1\nrun 5000000000 test\nfault 3 cut 0 0 7000000 8000000 0 0\nend 1\n";
        let schedule = Schedule::parse(schedule.as_bytes()).unwrap();
        let services = texts(&["web"]);
        let of = |name: String| {
            let networks = [name];
            let names = Names {
                services: &services,
                networks: &networks,
            };
            let events = KeptEvents::new(&events(&texts(&["HS_EVENT 1 5 cut 0/0 on:3"])), names);
            let plan = KeptPlan::new(&schedule, names);
            assert!(events.is_sound() && plan.is_sound(), "{networks:?}");
            assert_eq!(events.list[0].network, plan.planned[0].network);
            plan.planned[0].network.clone().unwrap()
        };
        assert_eq!(of("n".repeat(128)), "n".repeat(128));
        assert_eq!(of("n".repeat(200)), "n".repeat(125) + "...");
        // 2 bytes each: the cut never goes through one.
        assert_eq!(of("\u{e9}".repeat(100)), "\u{e9}".repeat(62) + "...");
        assert_eq!(of("a\nb".into()), "a?b");
        assert_eq!(of(String::new()), "?");
    }

    #[test]
    fn events_past_the_most_that_are_kept_are_counted() {
        let line = |n: usize| format!("HS_EVENT {n} {n} healthy 0 -");
        let all = events(&(1..=600).map(line).collect::<Vec<_>>());
        let short = texts(&["a"]);
        let kept = |services: &[String]| {
            let names = Names {
                services,
                networks: &[],
            };
            KeptEvents::new(&all, names)
        };
        let few = kept(&short);
        assert_eq!((few.list.len(), few.lost), (512, 88));
        // A long name fills the bytes first.
        let long = kept(&[String::from_utf8(vec![b'n'; 100]).unwrap()]);
        assert!(serde_json::json!(long.list).to_string().len() <= MAX_EVENTS_JSON_BYTES);
        assert!(long.list.len() < 512 && long.list.len() as u64 + long.lost == 600);
        assert!(few.is_sound() && long.is_sound());
        // A service that there is not is the guest's mistake: nothing after it is taken.
        assert_eq!(kept(&[]).lost, 600);
    }
}
