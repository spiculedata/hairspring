//! The faults of a Compose target (experimental): which ones a seed gives, whether the guest did what it was given, and what a run
//! keeps and says of them. The guest carries them out (`guest/dhyve/src/hs_fault_do.c`); nothing here takes part in a trial.
use crate::compose_judge::jobs;
use crate::compose_log::after_the_save;
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::FaultField;
use crate::judge::Judged;
use crate::serial::Serial;
use hairspring_core::faults::{
    Event, EventKind, EventLog, EventTarget, Fault, FaultKind, FaultStep, Level, Link, Schedule,
    Service, Settings, Start, Target,
};
use hairspring_engine::fault_config::Faults;
use hairspring_engine::kept_faults::{KeptPlan, Names};
use hairspring_engine::verdict::Verdict;
use hairspring_pack::plan::{Plan, Role};

/// A word that only a guest image holds whose supervisor can carry out faults and lets the test ask for none.
pub(crate) const FAULTS_MARK: &[u8] = b"faults-ask";

/// The bundle's mark of a run that left the target's faults out.
pub(crate) const FAULTS_LEFT_OUT: &str = "faults_left_out";

/// How late the guest may be with what is due. It does one thing after the other, and the stop of a large service takes a while.
const SLACK_NS: u64 = 2_000_000_000;

/// What the plan of a seed is drawn from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FaultPlan {
    faults: Faults,
    /// The settings of `faults`, with the services that did their one job before the save left alone: nothing of them is left to break.
    settings: Settings,
    services: Vec<Service>,
    links: Vec<Link>,
    networks: Vec<String>,
    /// This run leaves the faults out: the guest gets a schedule without any. All else, the save too, stays as it is with them.
    is_left_out: bool,
}

const NOTHING_TO_BREAK: &str =
    "there is nothing they could be done to. The service with the test in it is left alone unless it is named, `off` leaves a service \
     alone, one that did its one job before the test has ended, and `cut`, `delay` and `loss` need a service on a network";

/// "`cut`, `delay` need a service on a network, and ...", for kinds that nothing can use.
fn what_they_need(idle: &[FaultKind]) -> String {
    let of = |on_link: bool, need: &str| {
        let kinds = idle.iter().filter(|k| k.on_link() == on_link);
        let kinds: Vec<String> = kinds.map(|k| format!("`{}`", k.as_str())).collect();
        let verb = if kinds.len() == 1 { "needs" } else { "need" };
        (!kinds.is_empty()).then(|| format!("{} {verb} {need}", kinds.join(", ")))
    };
    let needs = [
        of(
            true,
            "a service on a network, and none that faults may touch is on one",
        ),
        of(
            false,
            "a service other than the one with the test, and faults may touch none",
        ),
    ];
    needs.into_iter().flatten().collect::<Vec<_>>().join("; ")
}

fn unusable(why: impl std::fmt::Display) -> InfraError {
    InfraError::new(
        InfraKind::Compose,
        format!("The faults of this target cannot be used: {why}. No service was started."),
    )
}

fn events_in(lines: &[Vec<u8>]) -> impl Iterator<Item = Result<Event, String>> + '_ {
    let mut log = EventLog::default();
    let read = move |l: &Vec<u8>| log.read(l).map_err(|e| e.to_string()).transpose();
    lines.iter().filter_map(read)
}

/// The events of a trial's console, up to the first that cannot be read.
pub(crate) fn events_of_trial(lines: &[Vec<u8>]) -> Vec<Event> {
    events_in(after_the_save(lines).0)
        .map_while(Result::ok)
        .collect()
}

/// The clock of the time for faults, as `go` and `quiet` run and stop it.
#[derive(Default)]
struct Clock {
    stood_ns: u64,
    /// When it last began to run, unless it stands still.
    since_ns: Option<u64>,
}

impl Clock {
    fn at(&self, vtime_ns: u64) -> u64 {
        let ran = self.since_ns.map_or(0, |s| vtime_ns.saturating_sub(s));
        self.stood_ns.saturating_add(ran)
    }

    /// Takes a `go` or a `quiet`; false when it would change nothing, which a guest never reports.
    fn take(&mut self, event: &Event) -> bool {
        let runs = event.kind == EventKind::Go;
        if self.since_ns.is_some() == runs {
            return false;
        }
        self.stood_ns = self.at(event.vtime_ns);
        self.since_ns = runs.then_some(event.vtime_ns);
        true
    }
}

/// What the guest says it did, in order.
struct Done {
    events: Vec<Event>,
    /// The first `go`.
    window_start_ns: Option<u64>,
}

/// Most quiet times that a bundle names.
const MOST_QUIETS_NAMED: usize = 10;

impl Done {
    /// Reads the console of a trial. A last line without its end may be a part of one, and is left out.
    fn read(serial: &Serial) -> Result<Done, String> {
        let (mut lines, _) = after_the_save(&serial.lines);
        if let (true, [whole @ .., _]) = (serial.is_last_line_open, lines) {
            lines = whole;
        }
        let events: Vec<Event> = events_in(lines).collect::<Result<_, _>>()?;
        let go = events.iter().find(|e| e.kind == EventKind::Go);
        Ok(Done {
            window_start_ns: go.map(|e| e.vtime_ns),
            events,
        })
    }

    fn steps(&self) -> impl Iterator<Item = (&Event, FaultStep)> {
        self.events.iter().filter_map(|e| Some((e, e.fault()?)))
    }

    /// The first thing that was said of a fault, and its end.
    fn step_of(&self, fault: &Fault) -> (Option<FaultStep>, Option<&Event>) {
        let of = |step: FaultStep| {
            let (FaultStep::Began(n) | FaultStep::Ended(n) | FaultStep::Skipped(n)) = step;
            n == fault.number
        };
        let steps = || self.steps().filter(|(_, step)| of(*step));
        let first = steps().next().map(|(_, step)| step);
        let end = steps().find(|(_, step)| matches!(step, FaultStep::Ended(_)));
        (first, end.map(|(e, _)| e))
    }

    /// Whether the test wanted no faults when `event` came.
    fn is_in_quiet(&self, event: &Event) -> bool {
        let before = self.events.iter().take_while(|e| e.seq < event.seq);
        let last = before
            .filter(|e| matches!(e.kind, EventKind::Go | EventKind::Quiet))
            .last();
        last.is_some_and(|e| e.kind == EventKind::Quiet)
    }

    /// From when to when the test wanted no faults, after they had begun: `2.100 s to 3.400 s, 5.000 s to the end`.
    fn quiet_times(&self) -> Option<String> {
        let start_ns = self.window_start_ns?;
        let at = |e: &Event| seconds(e.vtime_ns.saturating_sub(start_ns));
        let mut asked = self
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Go | EventKind::Quiet))
            .skip_while(|e| e.kind == EventKind::Go);
        let mut times = Vec::new();
        while let Some(quiet) = asked.next() {
            let end = asked.next().map_or("the end".to_string(), at);
            times.push(format!("{} to {end}", at(quiet)));
        }
        let more = times.len().saturating_sub(MOST_QUIETS_NAMED);
        times.truncate(MOST_QUIETS_NAMED);
        if more > 0 {
            times.push(format!("and {more} more"));
        }
        Some(times.join(", ")).filter(|t| !t.is_empty())
    }

    /// Why this can't be what a guest did that carried out `schedule`; `None` when it can. The faults come in the order of the plan, each
    /// is done to its own target and begins while the clock of the time for faults runs, and at the end of that time none is missing or
    /// still on. Before that, none may be missing or still on whose moment had passed when the last event came; `quiet` is such a moment
    /// for all that are on. A guest that says nothing later than that moment can't be asked.
    fn disagrees_with(&self, schedule: &Schedule) -> Option<String> {
        if self.window_start_ns.is_none() && schedule.start() == Start::WithTest {
            return Some("it never began".to_string());
        }
        let faults = schedule.faults();
        let is_kill = |n: &u8| {
            let mut kills = faults.iter().filter(|f| f.kind == FaultKind::Kill);
            kills.any(|f| f.number == *n)
        };
        let mut first_steps = faults.iter();
        let mut on: Vec<u8> = Vec::new();
        let mut clock = Clock::default();
        let mut is_over = false;
        for event in &self.events {
            let runs = clock.since_ns.is_some();
            match event.kind {
                EventKind::Go | EventKind::Quiet => {
                    if is_over || !clock.take(event) || (!runs && !on.iter().all(is_kill)) {
                        return Some("it does not fit when the test wanted faults".to_string());
                    }
                }
                EventKind::Over if !runs || is_over => {
                    return Some("its time for faults was over at a wrong moment".to_string());
                }
                EventKind::Over => is_over = true,
                _ => {}
            }
            let Some(step) = event.fault() else {
                continue;
            };
            let (number, is_right) = match step {
                FaultStep::Began(n) | FaultStep::Skipped(n) => {
                    let planned = first_steps.next();
                    let is_next = planned.is_some_and(|f| f.number == n && begins_with(f, event));
                    if matches!(step, FaultStep::Began(_)) {
                        on.push(n);
                    }
                    (n, is_next && runs)
                }
                FaultStep::Ended(n) => {
                    let was_on = on.iter().position(|o| *o == n).map(|at| on.remove(at));
                    let planned = faults.iter().find(|f| f.number == n);
                    let is_its_end = planned.is_some_and(|f| ends_with(f, event));
                    (n, was_on.is_some() && is_its_end)
                }
            };
            if !is_right {
                return Some(format!(
                    "what it says of fault {number} is not what was planned"
                ));
            }
        }
        let last_ns = self.events.last().map_or(0, |e| e.vtime_ns);
        let is_past = |ns: u64| clock.at(last_ns) > ns.saturating_add(SLACK_NS);
        let missing = first_steps.next();
        if is_over && (missing.is_some() || !on.iter().all(is_kill)) {
            return Some("its time for faults was over before all of them were done".to_string());
        }
        if let Some(late) = missing.filter(|f| is_past(f.start_ns)) {
            return Some(format!("fault {} never came", late.number));
        }
        let quiet = self.events.iter().rfind(|e| e.kind == EventKind::Quiet);
        let is_long_quiet = clock.since_ns.is_none()
            && quiet.is_some_and(|q| last_ns > q.vtime_ns.saturating_add(SLACK_NS));
        let is_due = |f: &&Fault| {
            on.contains(&f.number)
                && !is_kill(&f.number)
                && (is_long_quiet || is_past(f.start_ns + f.length_ns))
        };
        if let Some(late) = faults.iter().find(is_due) {
            return Some(format!("fault {} never ended", late.number));
        }
        if !is_over && is_past(schedule.window_ns()) {
            return Some("its time for faults never ended".to_string());
        }
        None
    }
}

fn is_about(fault: &Fault, event: &Event) -> bool {
    match (fault.target, event.target) {
        (Target::Service(n), EventTarget::Service(m)) => n == m,
        (Target::Link(l), EventTarget::Link(m)) => l == m,
        (Target::Machine, EventTarget::None) => true,
        _ => false,
    }
}

fn begins_with(fault: &Fault, event: &Event) -> bool {
    let kind = match fault.kind {
        FaultKind::Kill | FaultKind::Restart => EventKind::Stop,
        FaultKind::Pause => EventKind::Pause,
        FaultKind::Cut => EventKind::Cut,
        FaultKind::Delay => EventKind::Delay,
        FaultKind::Loss => EventKind::Loss,
        FaultKind::Clock => EventKind::Clock,
    };
    event.kind == kind && is_about(fault, event)
}

fn ends_with(fault: &Fault, event: &Event) -> bool {
    let kind = match fault.kind {
        FaultKind::Kill => return false,
        FaultKind::Restart => EventKind::Start,
        FaultKind::Pause => EventKind::Resume,
        FaultKind::Cut => EventKind::Heal,
        FaultKind::Delay => EventKind::Delay,
        FaultKind::Loss => EventKind::Loss,
        FaultKind::Clock => EventKind::Clock,
    };
    event.kind == kind && is_about(fault, event)
}

/// `1.204 s`.
fn seconds(ns: u64) -> String {
    format!("{}.{:03} s", ns / 1_000_000_000, ns / 1_000_000 % 1000)
}

impl FaultPlan {
    pub(crate) fn new(faults: &Faults, plan: &Plan) -> Result<FaultPlan, InfraError> {
        let numbered = || (0u8..).zip(&plan.services);
        let mut settings = faults.settings().clone();
        let done = plan.services.iter().zip(jobs(&plan.services));
        let done = done.filter(|(_, is_job)| *is_job);
        settings
            .services
            .extend(done.map(|(s, _)| (s.name.clone(), Level::Off)));
        let made = FaultPlan {
            faults: faults.clone(),
            settings,
            services: numbered()
                .map(|(number, s)| Service {
                    number,
                    name: s.name.clone(),
                    is_test: s.role == Role::Test,
                })
                .collect(),
            links: numbered()
                .flat_map(|(service, s)| {
                    s.nets.iter().map(move |net| Link {
                        service,
                        network: u8::try_from(net.network).unwrap_or(u8::MAX),
                    })
                })
                .collect(),
            networks: plan.networks.clone(),
            is_left_out: false,
        };
        // What can be wrong does not depend on the seed.
        made.draw(0).map_err(unusable)?;
        let idle = made.idle_kinds();
        if idle.len() == made.settings.kinds.len() {
            return Err(unusable(NOTHING_TO_BREAK));
        }
        if !idle.is_empty() && !made.faults.has_usual_kinds() {
            let why = what_they_need(&idle);
            return Err(unusable(format!(
                "{why}. Take what can't be used out of `kinds`"
            )));
        }
        Ok(made)
    }

    fn idle_kinds(&self) -> Vec<FaultKind> {
        self.settings.idle_kinds(&self.services, &self.links)
    }

    /// The same plan for a run that leaves its faults out.
    pub(crate) fn leaving_out(self, is_left_out: bool) -> FaultPlan {
        FaultPlan {
            is_left_out,
            ..self
        }
    }

    fn draw(&self, seed: u64) -> Result<Schedule, String> {
        let drawn = Schedule::plan(seed, &self.settings, &self.services, &self.links);
        let drawn = drawn.map_err(|e| e.to_string())?;
        Ok(if self.is_left_out {
            drawn.without_faults()
        } else {
            drawn
        })
    }

    /// The faults of `seed`: always the same for the same target and pack.
    pub(crate) fn schedule(&self, seed: u64) -> Result<Schedule, InfraError> {
        self.draw(seed).map_err(unusable)
    }

    /// What the guest is given for `seed`.
    pub(crate) fn field(&self, seed: u64) -> Result<FaultField, InfraError> {
        Ok(FaultField::of(&self.schedule(seed)?))
    }

    /// What it is given before the save, where it does not look at it: the same for every run.
    pub(crate) fn field_before_the_save(&self) -> Result<FaultField, InfraError> {
        Ok(FaultField::of(&self.schedule(0)?.without_faults()))
    }

    /// All settings on one line, for the input id and the bundle.
    pub(crate) fn settings_text(&self) -> String {
        self.faults.text()
    }

    /// Said once at the start of a run.
    pub(crate) fn note(&self) -> String {
        if self.is_left_out {
            return format!(
                "this run leaves the target's faults out ({}). All else is as in a run with them. It counts in no rate.",
                self.settings_text()
            );
        }
        let window = u64::from(self.faults.settings().window_ms) * 1_000_000;
        let idle = self.idle_kinds();
        let names: Vec<String> = idle.iter().map(|k| format!("`{}`", k.as_str())).collect();
        let missing = match names.is_empty() {
            true => String::new(),
            false => format!(
                " There will be no {}: {}.",
                names.join(", "),
                what_they_need(&idle)
            ),
        };
        format!(
            "faults are on (experimental): {}. Each seed draws its own, in {}.{missing}",
            self.settings_text(),
            match self.faults.settings().start {
                Start::WithTest => format!("the first {} of its trial", seconds(window)),
                Start::WhenAsked =>
                    format!("{} from the moment the test asks for them", seconds(window)),
            }
        )
    }

    /// Whether faults waited for the test to ask for them, and it never did: the trial met none, whatever its seed had planned.
    pub(crate) fn was_never_asked(&self, serial: &Serial) -> bool {
        self.waits_for_the_test()
            && Done::read(serial).is_ok_and(|done| done.window_start_ns.is_none())
    }

    fn waits_for_the_test(&self) -> bool {
        !self.is_left_out && self.faults.settings().start == Start::WhenAsked
    }

    /// Why a trial's console does not show that the guest carried out the faults of `seed`; `None` when it does. Such a trial
    /// is an error of the tooling, whatever else it shows: never a pass, and never a finding.
    pub(crate) fn why_not_done(&self, seed: u64, serial: &Serial) -> Option<String> {
        let has_ended = serial.exit.is_some() && !serial.truncated;
        let why = match (self.draw(seed), Done::read(serial)) {
            (Err(why), _) | (_, Err(why)) => Some(why),
            (Ok(schedule), Ok(done)) => {
                let has_begun = has_ended || done.window_start_ns.is_some();
                done.disagrees_with(&schedule).filter(|_| has_begun)
            }
        };
        why.map(|why| format!("the guest does not show that it carried out its faults: {why}"))
    }

    /// The plan of `seed`, for the trial's kept output.
    pub(crate) fn kept(&self, seed: u64, names: Names) -> Option<KeptPlan> {
        self.draw(seed).ok().map(|s| KeptPlan::new(&s, names))
    }

    /// What is done to which service: `cut web from network back`, `delay web on network back by 12.500 ms`.
    fn words_of(&self, fault: &Fault) -> String {
        let (kind, amount) = (fault.kind.as_str(), fault.amount);
        let name = self.name_of(fault.target);
        let on = name.replacen(" from network ", " on network ", 1);
        match fault.kind {
            FaultKind::Delay => format!("{kind} {on} by {}.{:03} ms", amount / 1000, amount % 1000),
            FaultKind::Loss => format!("{kind} {on} of {}.{}%", amount / 10, amount % 10),
            FaultKind::Clock => {
                let way = if amount < 0 { "back" } else { "ahead" };
                let ms = amount.unsigned_abs();
                format!("{kind} of {name} {way} by {}.{:03} s", ms / 1000, ms % 1000)
            }
            _ => format!("{kind} {name}"),
        }
    }

    fn name_of(&self, target: Target) -> String {
        let service = |n: u8| {
            let mut found = self.services.iter().filter(|s| s.number == n);
            found.next().map_or("?", |s| s.name.as_str())
        };
        match target {
            Target::Service(n) => service(n).to_string(),
            Target::Link(l) => {
                let network = self.networks.get(usize::from(l.network));
                let network = network.map_or("?", String::as_str);
                format!("{} from network {network}", service(l.service))
            }
            Target::Machine => "the whole machine".to_string(),
        }
    }

    /// For the bundle of a finding: a line for each fault, with what became of it.
    pub(crate) fn bundle_params(&self, seed: u64, serial: &Serial) -> Vec<(String, String)> {
        let (Ok(schedule), Ok(done)) = (self.draw(seed), Done::read(serial)) else {
            return Vec::new();
        };
        if self.is_left_out {
            return vec![(FAULTS_LEFT_OUT.to_string(), "yes".to_string())];
        }
        let never_asked = self.waits_for_the_test() && done.window_start_ns.is_none();
        let from_start = |ns: u64| seconds(ns.saturating_sub(done.window_start_ns.unwrap_or(ns)));
        let line = |fault: &Fault| {
            let is_kill = fault.kind == FaultKind::Kill;
            let what = format!("{} at {}", self.words_of(fault), seconds(fault.start_ns));
            let what = if is_kill {
                what
            } else {
                format!("{what} for {}", seconds(fault.length_ns))
            };
            let became = match done.step_of(fault) {
                (None, _) if never_asked => {
                    "never came, the test did not ask for faults".to_string()
                }
                (None, _) => "the trial had ended by then".to_string(),
                (Some(FaultStep::Skipped(_)), _) => {
                    "left out, the service had ended by itself".to_string()
                }
                (_, None) if is_kill => "not started again".to_string(),
                (_, None) => "still on when the trial ended".to_string(),
                (_, Some(end)) if done.is_in_quiet(end) => format!(
                    "ended early at {}, because the test asked for quiet",
                    from_start(end.vtime_ns)
                ),
                (_, Some(end)) => format!("over at {}", from_start(end.vtime_ns)),
            };
            (
                format!("fault.{}", fault.number),
                format!("{what}; {became}"),
            )
        };
        let mut params: Vec<(String, String)> = schedule.faults().iter().map(line).collect();
        if never_asked {
            params.push(("faults_never_asked".to_string(), "yes".to_string()));
        }
        params.extend(done.quiet_times().map(|t| ("faults_quiet".to_string(), t)));
        params
    }
}

/// How many trials of a run gave an answer, and in how many of them the test never asked for the faults that waited for it.
#[derive(Debug, Default)]
pub(crate) struct AskTally {
    counted: u64,
    never: u64,
}

impl AskTally {
    pub(crate) fn add(&mut self, judged: &Judged, faults: &FaultPlan, serial: &Serial) {
        if matches!(
            judged.verdict,
            Verdict::Pass | Verdict::Violation(_) | Verdict::Deadlock(_)
        ) {
            self.counted += 1;
            self.never += u64::from(faults.was_never_asked(serial));
        }
    }

    /// Said beside the result, so that nobody takes such a trial for one with faults.
    pub(crate) fn warning(&self) -> Option<String> {
        (self.never > 0).then(|| {
            format!(
                "In {} of {} trials there were NO faults: the target has `faults.start` = \"asked\", and the test never wrote `go` to /dev/hs/faults. These trials say nothing about faults.",
                self.never, self.counted
            )
        })
    }
}

#[cfg(test)]
#[path = "compose_faults_tests.rs"]
pub(crate) mod tests;
