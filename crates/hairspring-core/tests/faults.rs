//! The fault plan: known answers, limits, the text both sides read, event lines and reduction. The known answers and the texts
//! that must be refused are in guest/dhyve/tests/fault_fixtures.txt, which the guest's C test reads too.
use hairspring_core::faults::{
    reduce, Carries, Event, EventKind, EventLog, EventTarget, Fault, FaultKind, FaultStep, Groups,
    Level, Link, PlanError, Reduction, Schedule, Service, Settings, Start, Taken, TakenAt, Target,
    Tried, FIELD_BYTES, MAX_FAULTS,
};
use std::collections::{BTreeMap, BTreeSet};

const FIXTURES: &str = include_str!("../../../guest/dhyve/tests/fault_fixtures.txt");

fn shop() -> (Vec<Service>, Vec<Link>) {
    let service = |number, name: &str, is_test| Service {
        number,
        name: name.to_string(),
        is_test,
    };
    let services = vec![
        service(0, "db", false),
        service(1, "web", false),
        service(2, "cache", false),
        service(3, "client", true),
    ];
    let links = [(0, 0), (1, 0), (1, 1), (2, 1), (3, 1)]
        .map(|(service, network)| Link { service, network })
        .to_vec();
    (services, links)
}

fn settings(level: Level) -> Settings {
    Settings {
        level,
        ..Settings::default()
    }
}

/// Every kind there was before the clock.
fn all_but_the_clock() -> BTreeSet<FaultKind> {
    let kinds = FaultKind::ALL.into_iter();
    kinds
        .filter(|k| !matches!(k, FaultKind::Clock | FaultKind::Partition))
        .collect()
}

fn links_only() -> BTreeSet<FaultKind> {
    [FaultKind::Cut, FaultKind::Delay, FaultKind::Loss].into()
}

fn named(name: &str, level: Level) -> BTreeMap<String, Level> {
    [(name.to_string(), level)].into()
}

fn plan_of(setup: &str, seed: u64) -> Schedule {
    let (services, links) = shop();
    let (settings, services, links) = match setup {
        "shop-medium" => (settings(Level::Medium), services, links),
        "shop-high-kill" => (
            Settings {
                kinds: all_but_the_clock(),
                window_ms: 8000,
                start: Start::WhenAsked,
                services: named("db", Level::Low),
                ..settings(Level::High)
            },
            services,
            links,
        ),
        "shop-links-of-the-test" => (
            Settings {
                kinds: links_only(),
                window_ms: 1000,
                services: named("client", Level::High),
                ..settings(Level::Off)
            },
            services,
            links,
        ),
        "one-service-low" => (
            Settings {
                kinds: [FaultKind::Restart, FaultKind::Pause].into(),
                window_ms: 100,
                ..settings(Level::Low)
            },
            vec![Service {
                number: 31,
                name: "solo".to_string(),
                is_test: false,
            }],
            vec![],
        ),
        "shop-clock" => (
            Settings {
                kinds: [FaultKind::Cut, FaultKind::Clock].into(),
                services: named("web", Level::Medium),
                ..settings(Level::Off)
            },
            services,
            links,
        ),
        "shop-partition" => (
            Settings {
                kinds: [FaultKind::Cut, FaultKind::Partition].into(),
                services: named("client", Level::High),
                ..settings(Level::Medium)
            },
            services,
            links,
        ),
        "shop-partition-not-the-test" => (
            Settings {
                kinds: [FaultKind::Partition].into(),
                window_ms: 1000,
                start: Start::WhenAsked,
                ..settings(Level::Low)
            },
            services,
            links,
        ),
        other => panic!("no setup {other}"),
    };
    Schedule::plan(seed, &settings, &services, &links).unwrap()
}

/// The blocks of the fixtures: the mark (`==` or `!!`), its words, and the text.
fn blocks() -> Vec<(&'static str, &'static str, String)> {
    let mut out: Vec<(&str, &str, String)> = Vec::new();
    for line in FIXTURES.split_inclusive('\n') {
        if let Some((mark, words)) = line
            .split_once(' ')
            .filter(|(m, _)| ["==", ">>", "!!"].contains(m))
        {
            out.push((mark, words.trim_end(), String::new()));
        } else if let Some((_, _, text)) = out.last_mut() {
            text.push_str(line.strip_suffix("\\\n").unwrap_or(line));
        }
    }
    out
}

#[test]
fn a_seed_gives_the_known_schedule_and_its_text_reads_back() {
    let mut seen = 0;
    for (_, words, text) in blocks().iter().filter(|(mark, ..)| *mark == "==") {
        let (setup, seed) = words.split_once(' ').unwrap();
        let plan = plan_of(setup, seed.parse().unwrap());
        assert_eq!(plan.to_text(), *text, "{words}");
        assert_eq!(Schedule::parse(text.as_bytes()), Ok(plan), "{words}");
        seen += 1;
    }
    assert_eq!(seen, 26);
}

#[test]
fn a_branch_keeps_what_has_begun_and_takes_the_rest_from_the_new_seed() {
    let mut seen = 0;
    for (_, words, text) in blocks().iter().filter(|(mark, ..)| *mark == ">>") {
        let w: Vec<&str> = words.split(' ').collect();
        let (old, new) = (
            plan_of(w[0], w[1].parse().unwrap()),
            plan_of(w[0], w[2].parse().unwrap()),
        );
        let merged = old.branched(w[3].parse().ok(), &new).unwrap();
        assert_eq!(merged.to_text(), *text, "{words}");
        assert_eq!(Schedule::parse(text.as_bytes()), Ok(merged), "{words}");
        seen += 1;
    }
    assert_eq!(seen, 9);
}

#[test]
fn a_branch_can_be_reduced_from_its_point() {
    // Taking a fault out of the new part changes neither the past nor the number of any other fault.
    let (old, new) = (plan_of("shop-high-kill", 42), plan_of("shop-high-kill", 1));
    let at = Some(2_884_538_316);
    let whole = old.branched(at, &new).unwrap();
    for gone in new.faults() {
        let less = old
            .branched(at, &new.keeping(|f| f.number != gone.number))
            .unwrap();
        assert!(less.faults().len() + 1 >= whole.faults().len());
        assert!(less.faults().iter().all(|f| whole.faults().contains(f)));
    }
    let none = old.branched(at, &new.without_faults()).unwrap();
    assert_eq!(none, old.keeping(|f| f.start_ns <= 2_884_538_316));
}

#[test]
fn branches_of_branches_never_pass_the_limits() {
    let mut now = plan_of("shop-high-kill", 0);
    for (level, seed) in (1..40u64).enumerate() {
        now = now
            .branched(
                Some(200_000_000 * level as u64),
                &plan_of("shop-high-kill", seed),
            )
            .unwrap();
        assert!(now.faults().len() <= MAX_FAULTS);
        assert_eq!(Schedule::parse(now.to_text().as_bytes()), Ok(now.clone()));
    }
}

#[test]
fn a_branch_with_another_window_is_refused() {
    let (a, b) = (plan_of("shop-medium", 1), plan_of("shop-high-kill", 1));
    assert_eq!(a.branched(Some(5), &b), None);
}

#[test]
fn a_text_that_is_not_exactly_right_is_refused() {
    let mut seen = 0;
    for (_, why, text) in blocks().iter().filter(|(mark, ..)| *mark == "!!") {
        assert!(Schedule::parse(text.as_bytes()).is_err(), "{why}");
        seen += 1;
    }
    assert_eq!(seen, 63);
    let good = plan_of("shop-medium", 1).to_text();
    for bad in [
        good.replace('\n', "\r\n"),
        good.replacen("test", "test\0", 1),
    ] {
        assert!(Schedule::parse(bad.as_bytes()).is_err());
    }
}

#[test]
fn every_schedule_keeps_the_limits() {
    let (services, links) = shop();
    let mut kinds_seen = BTreeSet::new();
    for seed in 0..3000 {
        for level in [Level::Low, Level::Medium, Level::High] {
            let s = Settings {
                kinds: FaultKind::ALL.into(),
                ..settings(level)
            };
            let plan = Schedule::plan(seed, &s, &services, &links).unwrap();
            let most = match level {
                Level::Low => 2,
                Level::Medium => 5,
                _ => 12,
            };
            assert!((1..=most).contains(&plan.faults().len()), "{seed}");
            for f in plan.faults() {
                kinds_seen.insert(f.kind);
                assert!(f.start_ns + f.length_ns <= plan.window_ns());
                assert_ne!(
                    f.target.service(),
                    Some(3),
                    "the test service was not named"
                );
            }
            // The reader checks every other limit: order, ranges, and one fault at a time on a target.
            assert_eq!(Schedule::parse(plan.to_text().as_bytes()), Ok(plan));
        }
    }
    assert_eq!(kinds_seen, FaultKind::ALL.into());
}

#[test]
fn the_order_services_are_given_in_changes_nothing() {
    let (mut services, mut links) = shop();
    let a = Schedule::plan(9, &settings(Level::High), &services, &links);
    services.reverse();
    links.reverse();
    assert_eq!(
        a,
        Schedule::plan(9, &settings(Level::High), &services, &links)
    );
}

#[test]
fn a_service_that_is_off_is_left_alone_with_its_links() {
    let (services, links) = shop();
    let s = Settings {
        services: named("web", Level::Off),
        ..settings(Level::High)
    };
    for seed in 0..500 {
        let plan = Schedule::plan(seed, &s, &services, &links).unwrap();
        assert!(plan.faults().iter().all(|f| f.target.service() != Some(1)));
    }
}

#[test]
fn a_higher_level_is_picked_more_often() {
    let (services, links) = shop();
    let s = Settings {
        kinds: [FaultKind::Pause].into(),
        services: [
            ("db".to_string(), Level::High),
            ("web".to_string(), Level::Low),
        ]
        .into(),
        ..settings(Level::Off)
    };
    let mut hits = [0u32; 4];
    for seed in 0..2000 {
        for f in Schedule::plan(seed, &s, &services, &links)
            .unwrap()
            .faults()
        {
            hits[usize::from(f.target.service().unwrap())] += 1;
        }
    }
    assert!(
        hits[0] > 3 * hits[1] && hits[1] > 0 && hits[2] == 0,
        "{hits:?}"
    );
}

#[test]
fn the_clock_needs_no_service_and_is_picked_only_when_it_is_asked_for() {
    let clock = |level| Settings {
        kinds: [FaultKind::Clock].into(),
        ..settings(level)
    };
    let plan = |seed, s: &Settings| Schedule::plan(seed, s, &[], &[]).unwrap();
    let high = clock(Level::High);
    assert!(high.idle_kinds(&[], &[]).is_empty());
    assert_eq!(clock(Level::Off).idle_kinds(&[], &[]), [FaultKind::Clock]);
    let (mut back, mut longest) = (0, 0);
    for seed in 0..500 {
        let faults = plan(seed, &high);
        assert!(!faults.faults().is_empty());
        for f in faults.faults() {
            assert_eq!((f.kind, f.target), (FaultKind::Clock, Target::Machine));
            back += i32::from(f.amount < 0);
            longest = longest.max(f.amount.abs());
        }
        assert!(plan(seed, &clock(Level::Off)).faults().is_empty());
    }
    assert!(back > 100 && longest == 3_600_000, "{back} {longest}");
    assert!(!Settings::default().kinds.contains(&FaultKind::Clock));
}

#[test]
fn a_partition_splits_services_that_share_a_network_and_comes_only_when_it_is_asked_for() {
    let (services, links) = shop();
    let partition = |services| Settings {
        kinds: [FaultKind::Partition].into(),
        services,
        ..settings(Level::High)
    };
    assert!(!Settings::default().kinds.contains(&FaultKind::Partition));
    let joined = |a: u8, b: u8| {
        let on = |s: u8| links.iter().filter(move |l| l.service == s);
        on(a).any(|x| on(b).any(|y| x.network == y.network))
    };
    let mut seen = BTreeSet::new();
    for seed in 0..500 {
        // The test service is not named, so it reaches both groups.
        let plan = Schedule::plan(seed, &partition(BTreeMap::new()), &services, &links).unwrap();
        assert!(!plan.faults().is_empty());
        for f in plan.faults() {
            let Target::Groups(g) = f.target else {
                panic!("{f}");
            };
            let (first, second): (Vec<u8>, Vec<u8>) = (g.first().collect(), g.second().collect());
            assert_eq!(first[0], 0, "the first group holds the first service");
            assert_eq!(first.len() + second.len(), 3, "{f}");
            assert!(first.iter().all(|a| !second.contains(a)));
            assert!(first.iter().any(|a| second.iter().any(|b| joined(*a, *b))));
            assert_eq!((f.target.service(), f.amount, f.seed), (None, 0, 0));
            seen.insert((first, second));
        }
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
    // A service that is off reaches both groups too. What is left has no network together, so there is nothing to split.
    let without_web = partition(named("web", Level::Off));
    assert_eq!(
        without_web.idle_kinds(&services, &links),
        [FaultKind::Partition]
    );
    let none = Schedule::plan(1, &without_web, &services, &links).unwrap();
    assert!(none.faults().is_empty());
    assert!(partition(named("client", Level::Low))
        .idle_kinds(&services, &links)
        .is_empty());
    // Naming the test service means something to this kind, as to those on links.
    assert!(Schedule::plan(
        1,
        &partition(named("client", Level::Low)),
        &services,
        &links
    )
    .is_ok());
}

#[test]
fn groups_are_told_apart_and_named_in_one_way() {
    assert_eq!(Groups::new(0b10, 0b101), Groups::new(0b101, 0b10));
    let g = Groups::new(0b10, 1 << 31 | 1).unwrap();
    assert_eq!(g.first().collect::<Vec<_>>(), [0, 31]);
    assert_eq!(g.second().collect::<Vec<_>>(), [1]);
    for (a, b) in [(0, 1), (1, 0), (3, 2), (0, 0)] {
        assert_eq!(Groups::new(a, b), None);
    }
}

#[test]
fn level_off_and_nothing_to_break_give_no_faults() {
    let (services, links) = shop();
    let off = Schedule::plan(5, &settings(Level::Off), &services, &links).unwrap();
    assert!(off.faults().is_empty());
    let alone = Settings {
        kinds: links_only(),
        ..settings(Level::High)
    };
    assert!(Schedule::plan(5, &alone, &services, &[])
        .unwrap()
        .faults()
        .is_empty());
    // The control run: the same window, so the guest still says when it is over.
    let control = plan_of("shop-medium", 1).without_faults();
    assert_eq!(
        control.to_text(),
        "hs-faults 1\nrun 5000000000 test\nend 0\n"
    );
    assert_eq!(Schedule::parse(control.to_text().as_bytes()), Ok(control));
}

#[test]
fn settings_that_cannot_be_kept_are_refused() {
    let (services, links) = shop();
    let base = settings(Level::Low);
    let bad = |s: Settings, services: &[Service], links: &[Link]| {
        Schedule::plan(1, &s, services, links).unwrap_err()
    };
    for window_ms in [99, 600_001, u32::MAX] {
        let s = Settings {
            window_ms,
            ..base.clone()
        };
        assert_eq!(bad(s, &services, &links), PlanError::Window, "{window_ms}");
    }
    let s = Settings {
        kinds: BTreeSet::new(),
        ..base.clone()
    };
    assert_eq!(bad(s, &services, &links), PlanError::NoKinds);
    let s = Settings {
        services: named("dbb", Level::Low),
        ..base.clone()
    };
    assert_eq!(
        bad(s, &services, &links),
        PlanError::UnknownService("dbb".to_string())
    );
    // Only the links of the test service may be broken, so naming it with no link kind would do nothing without saying so.
    let s = Settings {
        kinds: [FaultKind::Pause].into(),
        services: named("client", Level::Low),
        ..base.clone()
    };
    assert_eq!(
        bad(s, &services, &links),
        PlanError::TestService("client".to_string())
    );
    let mut twice = services.clone();
    twice[1].number = 0;
    assert_eq!(bad(base.clone(), &twice, &links), PlanError::Services);
    let mut far = services.clone();
    far[1].number = 32;
    assert_eq!(bad(base.clone(), &far, &[]), PlanError::Services);
    let link = |service, network| Link { service, network };
    for l in [
        vec![link(9, 0)],
        vec![link(0, 16)],
        vec![link(0, 0), link(0, 0)],
    ] {
        assert_eq!(bad(base.clone(), &services, &l), PlanError::Links);
    }
}

#[test]
fn a_backend_that_cannot_carry_out_all_of_it_refuses_the_whole() {
    let asked = settings(Level::Low);
    let carries = |kinds: &[FaultKind], most_ms| Carries {
        kinds: kinds.iter().copied().collect(),
        most_ms,
    };
    assert_eq!(asked.check_for(&carries(&FaultKind::ALL, 7000)), Ok(()));
    let e = asked
        .check_for(&carries(&FaultKind::ALL, 6999))
        .unwrap_err();
    assert_eq!(e, PlanError::TooLong(6999));
    let endless = Settings {
        quiet_ms: u32::MAX,
        ..asked.clone()
    };
    assert!(endless.check_for(&carries(&FaultKind::ALL, 7000)).is_err());
    let some = carries(&[FaultKind::Restart, FaultKind::Pause], 7000);
    assert_eq!(
        asked.check_for(&some).unwrap_err().to_string(),
        "this backend can't carry out cut, delay, loss; it can carry out restart, pause"
    );
    let e = asked.check_for(&carries(&[], 7000)).unwrap_err();
    assert!(e.to_string().ends_with("or any other kind of fault"), "{e}");
}

#[test]
fn the_text_always_fits_its_field() {
    // The longest lines there can be, one for each fault there may be.
    let f = Fault {
        number: MAX_FAULTS as u8,
        kind: FaultKind::Loss,
        target: Target::Link(Link {
            service: 31,
            network: 15,
        }),
        start_ns: 598_000_000_000,
        length_ns: 1_024_000_000,
        amount: 500,
        seed: u64::MAX,
    };
    let lines = f.to_string().len() + 1;
    let frame = "hs-faults 1\nrun 600000000000 asked\nend 32\n".len();
    assert!(frame + MAX_FAULTS * lines <= FIELD_BYTES);

    let plan = plan_of("shop-high-kill", 1);
    let field = plan.to_field();
    assert_eq!(field.len(), FIELD_BYTES);
    assert_eq!(Schedule::parse(&field), Ok(plan));
    let mut dirty = field.clone();
    dirty[FIELD_BYTES - 1] = b'x';
    assert!(Schedule::parse(&dirty).is_err());
    let mut long = field;
    long.push(b' ');
    assert!(Schedule::parse(&long).is_err());
}

// ---- events ----

fn log(lines: &[&str]) -> Result<Vec<Event>, String> {
    let mut log = EventLog::default();
    lines
        .iter()
        .map(|l| {
            log.read(l.as_bytes())
                .map(|e| e.expect("an event line"))
                .map_err(|e| e.to_string())
        })
        .collect()
}

#[test]
fn event_lines_are_read() {
    let events = log(&[
        "HS_EVENT 1 5000 cut 1/0 on:2",
        "HS_EVENT 2 5000 stop 0 on:1",
        "HS_EVENT 3 9000 start 0 off:1",
        "HS_EVENT 4 9001 quiet - test%20asked",
        "HS_EVENT 5 9001 end 0 139",
        "HS_EVENT 6 9001 pause 0 skip:99",
        "HS_EVENT 7 9001 start 0 -",
    ])
    .unwrap();
    assert_eq!(
        events[0],
        Event {
            seq: 1,
            vtime_ns: 5000,
            kind: EventKind::Cut,
            target: EventTarget::Link(Link {
                service: 1,
                network: 0
            }),
            detail: b"on:2".to_vec(),
        }
    );
    assert_eq!(events[1].target, EventTarget::Service(0));
    assert_eq!(events[3].target, EventTarget::None);
    assert_eq!(events[3].detail, b"test asked");
    assert_eq!(events[6].detail, b"");
    assert_eq!(
        events.iter().map(Event::fault).collect::<Vec<_>>(),
        [
            Some(FaultStep::Began(2)),
            Some(FaultStep::Began(1)),
            Some(FaultStep::Ended(1)),
            None,
            None,
            Some(FaultStep::Skipped(99)),
            None,
        ]
    );
    let branch = log(&["HS_EVENT 1 5 branch - seed:7,at:7"]).unwrap();
    assert_eq!(branch[0].kind, EventKind::Branch);
}

/// Printed by the supervisor in QEMU (`guest/dhyve/tests/qemu_faults.py`), with a pause, a restart and a cut in the schedule.
#[test]
fn the_lines_of_a_real_guest_are_read() {
    let events = log(&[
        "HS_EVENT 1 5584093600 start 1 -",
        "HS_EVENT 2 5598910600 go - -",
        "HS_EVENT 3 6621663600 pause 0 on:1",
        "HS_EVENT 4 7606555600 resume 0 off:1",
        "HS_EVENT 5 8638467600 stop 0 on:2",
        "HS_EVENT 6 9660146600 start 0 off:2",
        "HS_EVENT 7 11109010600 cut 0/0 on:4",
        "HS_EVENT 8 12129163600 heal 0/0 off:4",
        "HS_EVENT 9 12603758600 over - -",
    ])
    .unwrap();
    let steps: Vec<FaultStep> = events.iter().filter_map(Event::fault).collect();
    let pair = |n| [FaultStep::Began(n), FaultStep::Ended(n)];
    assert_eq!(steps, [pair(1), pair(2), pair(4)].concat());
}

#[test]
fn a_fault_says_when_it_began_and_ended_in_the_words_of_its_kind() {
    let both = ["delay 1/0", "loss 1/0"];
    // The clock is no service's, so nothing can leave its fault out.
    assert!(log(&["HS_EVENT 1 5 clock - on:1", "HS_EVENT 2 6 clock - off:1"]).is_ok());
    assert!(log(&[
        "HS_EVENT 1 5 partition - on:1",
        "HS_EVENT 2 6 partition - off:1"
    ])
    .is_ok());
    for wrong in [
        "clock - skip:1",
        "clock 1 on:1",
        "clock 1/0 on:1",
        "partition - skip:1",
        "partition 1 on:1",
        "partition 1/0 on:1",
    ] {
        assert!(log(&[&format!("HS_EVENT 1 5 {wrong}")]).is_err(), "{wrong}");
    }
    let begins = ["stop 1", "pause 1", "cut 1/0"];
    let ends = ["start 1", "resume 1", "heal 1/0"];
    let neither = [
        "end 1",
        "healthy 1",
        "unhealthy 1",
        "helper 1",
        "go -",
        "quiet -",
        "over -",
    ];
    let takes = |what: &str, detail: &str| log(&[&format!("HS_EVENT 1 5 {what} {detail}")]).is_ok();
    for (words, on, off) in [
        (&both[..], true, true),
        (&begins, true, false),
        (&ends, false, true),
        (&neither, false, false),
    ] {
        for what in words {
            assert_eq!(takes(what, "on:3"), on, "{what}");
            assert_eq!(takes(what, "skip:3"), on, "{what}");
            assert_eq!(takes(what, "off:3"), off, "{what}");
            assert!(takes(what, "-") && takes(what, "one"), "{what}");
            for bad in ["on:0", "off:100", "skip:", "on:03", "off:x"] {
                assert!(!takes(what, bad), "{what} {bad}");
            }
        }
    }
}

#[test]
fn other_lines_are_no_events_and_a_bad_event_line_is_an_error() {
    let mut l = EventLog::default();
    assert_eq!(l.read(b"HS_JOB 1 rc=0"), Ok(None));
    assert_eq!(l.read(b"O HS_EVENT 1 5 cut 1/0 -"), Ok(None));
    assert_eq!(l.read(b"HS_EVENTS"), Ok(None));
    for bad in [
        "HS_EVENT",
        "HS_EVENT 1 5 cut 1/0",
        "HS_EVENT 1 5 cut 1/0 - -",
        "HS_EVENT 1  5 cut 1/0 -",
        "HS_EVENT 01 5 cut 1/0 -",
        "HS_EVENT 2 5 cut 1/0 -",
        "HS_EVENT 1 -5 cut 1/0 -",
        "HS_EVENT 1 18446744073709551616 cut 1/0 -",
        "HS_EVENT 1 5 burn 1 -",
        "HS_EVENT 1 5 cut 1 -",
        "HS_EVENT 1 5 kill 1 -",
        "HS_EVENT 1 5 restart 1 -",
        "HS_EVENT 1 5 pause 1/0 -",
        "HS_EVENT 1 5 cut 32/0 -",
        "HS_EVENT 1 5 cut 1/16 -",
        "HS_EVENT 1 5 cut 1/0/0 -",
        "HS_EVENT 1 5 end - -",
        "HS_EVENT 1 5 quiet 1 -",
        "HS_EVENT 1 5 branch 1 seed:7,at:7",
        "HS_EVENT 1 5 branch - -",
        "HS_EVENT 1 5 branch - at:7",
        "HS_EVENT 1 5 branch - seed:7",
        "HS_EVENT 1 5 branch - seed:07,at:7",
        "HS_EVENT 1 5 branch - seed:7,at:07",
        "HS_EVENT 1 5 branch - seed:7,at:start",
        "HS_EVENT 1 5 branch - seed:7,at:7,at:8",
        "HS_EVENT 1 5 branch - seed:18446744073709551616,at:7",
        "HS_EVENT 1 5 cut 1/0 a%2",
        "HS_EVENT 1 5 cut 1/0 a%zz",
        "HS_EVENT 1 5 cut 1/0 a%41",
        "HS_EVENT 1 5 cut 1/0 a*b",
        "HS_EVENT 1 5 cut 1/0 \u{e9}",
    ] {
        assert!(log(&[bad]).is_err(), "{bad}");
    }
    let long = format!("HS_EVENT 1 5 cut 1/0 {}", "a".repeat(600));
    assert!(log(&[&long]).is_err());
}

#[test]
fn a_new_seed_says_which_it_is_and_when_it_was_taken() {
    for (words, seed, at) in [
        ("seed:0,at:-", 0, TakenAt::BeforeWindow),
        (
            "seed:18446744073709551615,at:1204000000",
            u64::MAX,
            TakenAt::Window(1_204_000_000),
        ),
        ("seed:77,at:end", 77, TakenAt::AfterTest),
    ] {
        let events = log(&[&format!("HS_EVENT 1 5 branch - {words}")]).unwrap();
        assert_eq!(events[0].taken(), Some(Taken { seed, at }), "{words}");
        assert_eq!(TakenAt::parse(&at.to_string()), Some(at));
    }
    let other = log(&["HS_EVENT 1 5 start 1 seed:7,at:7"]).unwrap();
    assert_eq!(other[0].taken(), None);
}

#[test]
fn events_must_count_on_and_not_go_back_in_time() {
    let first = "HS_EVENT 1 5 cut 1/0 on:1";
    assert!(log(&[first, "HS_EVENT 1 5 heal 1/0 off:1"]).is_err());
    assert!(log(&[first, "HS_EVENT 3 5 heal 1/0 off:1"]).is_err());
    assert!(log(&[first, "HS_EVENT 2 4 heal 1/0 off:1"]).is_err());
    assert!(log(&[first, "HS_EVENT 2 5 heal 1/0 off:1"]).is_ok());
}

// ---- reduction ----

/// A run that fails when all of `needed` are in the schedule.
fn needs(needed: &[u8]) -> impl FnMut(&Schedule) -> Tried + '_ {
    move |s| {
        let have = numbers(s);
        match needed.iter().all(|n| have.contains(n)) {
            true => Tried::Fails,
            false => Tried::Passes,
        }
    }
}

fn numbers(s: &Schedule) -> Vec<u8> {
    s.faults().iter().map(|f| f.number).collect()
}

/// What is left of `plan`, how often it was asked about, and whether that is the whole answer.
fn needed_of(
    plan: &Schedule,
    max: usize,
    run: impl FnMut(&Schedule) -> Tried,
) -> (Schedule, usize, bool) {
    match reduce(plan, max, run) {
        Reduction::Needs {
            schedule,
            tries,
            complete,
        } => (schedule, tries, complete),
        other => panic!("it does need faults: {other:?}"),
    }
}

#[test]
fn a_schedule_is_cut_down_to_the_faults_that_matter() {
    let plan = plan_of("shop-high-kill", 1);
    assert_eq!(plan.faults().len(), 11);
    for needed in [vec![4], vec![1, 11], vec![2, 5, 9]] {
        let (schedule, tries, complete) = needed_of(&plan, 200, needs(&needed));
        assert_eq!(numbers(&schedule), needed, "a fault keeps its number");
        assert!(complete && tries < 60, "{tries}");
        // What is left is a schedule like any other: the guest takes it.
        assert_eq!(Schedule::parse(schedule.to_text().as_bytes()), Ok(schedule));
    }
}

#[test]
fn a_finding_without_any_fault_is_told_apart() {
    let plan = plan_of("shop-high-kill", 1);
    assert_eq!(
        reduce(&plan, 200, needs(&[])),
        Reduction::FailsWithout { tries: 2 }
    );
    assert_eq!(reduce(&plan, 200, |_| Tried::Passes), Reduction::DidNotFail);
}

#[test]
fn reduction_never_runs_the_same_schedule_twice_and_keeps_to_its_limit() {
    let plan = plan_of("shop-high-kill", 1);
    let mut seen = BTreeSet::new();
    let mut fails = needs(&[2, 5, 9]);
    let (_, tries, _) = needed_of(&plan, 200, |s| {
        assert!(seen.insert(s.to_text()), "run twice");
        fails(s)
    });
    assert!(seen.len() > 3 && seen.len() == tries);
    let (schedule, tries, complete) = needed_of(&plan, 4, needs(&[2, 5, 9]));
    assert!(tries == 4 && !complete);
    assert_eq!(needs(&[2, 5, 9])(&schedule), Tried::Fails, "it still fails");
}

#[test]
fn a_run_without_an_answer_takes_no_fault_out_and_the_answer_is_not_whole() {
    let plan = plan_of("shop-high-kill", 1);
    let gives_none = |which: &'static [u8]| {
        move |s: &Schedule| match numbers(s) == which {
            true => Tried::NoAnswer,
            false => needs(&[4])(s),
        }
    };
    // Whether it fails with none at all was never seen.
    let (left, _, complete) = needed_of(&plan, 200, gives_none(&[]));
    assert_eq!((numbers(&left), complete), (vec![4], false));
    // One that gave none on the way does not matter when the end was seen.
    let (left, _, complete) = needed_of(&plan, 200, gives_none(&[7, 8, 9, 10, 11]));
    assert_eq!((numbers(&left), complete), (vec![4], true));
    let whole = numbers(&plan);
    let of_whole = reduce(&plan, 200, |s| match numbers(s) == whole {
        true => Tried::NoAnswer,
        false => panic!("nothing else is asked then"),
    });
    assert_eq!(of_whole, Reduction::NotKnown);
}

#[test]
fn a_stop_ends_it_with_what_is_known_by_then() {
    let plan = plan_of("shop-high-kill", 1);
    for runs in 0..12 {
        let mut left = runs;
        let got = reduce(&plan, 200, |s| {
            if left == 0 {
                return Tried::Stop;
            }
            left -= 1;
            needs(&[2, 5, 9])(s)
        });
        match got {
            Reduction::NotKnown => assert_eq!(runs, 0),
            Reduction::Needs {
                schedule,
                tries,
                complete,
            } => {
                assert_eq!((tries, complete), (runs, false));
                assert_eq!(needs(&[2, 5, 9])(&schedule), Tried::Fails);
            }
            other => panic!("{other:?}"),
        }
    }
}

/// For any way in which a failure can hang on its faults, also one where fewer faults fail and more do not.
#[test]
fn what_is_left_always_failed_and_when_it_is_whole_each_of_it_was_tried() {
    let plan = plan_of("shop-high-kill", 1);
    for world in 0..300u64 {
        let mut asked = std::collections::BTreeMap::new();
        let got = reduce(&plan, 60, |s| {
            let mask = numbers(s).iter().fold(0u64, |m, n| m | 1 << n);
            let mixed = (mask ^ world.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                .wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let tried = match mixed >> 60 {
                _ if s.faults().len() == plan.faults().len() => Tried::Fails,
                0..=6 => Tried::Fails,
                7 => Tried::NoAnswer,
                _ => Tried::Passes,
            };
            asked.insert(numbers(s), tried);
            tried
        });
        assert!(asked.len() <= 60);
        let (left, complete) = match got {
            Reduction::FailsWithout { .. } => {
                assert_eq!(asked[&vec![]], Tried::Fails);
                continue;
            }
            Reduction::Needs {
                schedule, complete, ..
            } => (numbers(&schedule), complete),
            other => panic!("{other:?}"),
        };
        assert_eq!(asked[&left], Tried::Fails, "{world}");
        let passed_without = |n: &u8| {
            let rest: Vec<u8> = left.iter().copied().filter(|m| m != n).collect();
            asked.get(&rest) == Some(&Tried::Passes)
        };
        let all_tried = asked[&vec![]] == Tried::Passes && left.iter().all(passed_without);
        assert_eq!(complete, all_tried, "{world}");
    }
}
