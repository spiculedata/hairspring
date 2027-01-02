use super::*;
use crate::compose_judge::tests::shop;
use crate::compose_judge::Project;
use crate::runlog::LogEnd;
use hairspring_engine::config::Config;
use hairspring_engine::verdict::Verdict;
use hairspring_pack::plan::{Net, Plan, Until};

/// The settings of a `faults` table, as a target has them.
pub(crate) fn faults(table: &str) -> Faults {
    let text = format!(
        "[target.a]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"p\"\n[target.a.faults]\n{table}\n"
    );
    let config = Config::parse(&text).unwrap();
    config.targets["a"].kind.faults().unwrap().clone()
}

/// The plan of `TestPack::shop`, on two networks.
fn pack_plan() -> Plan {
    let pack = crate::test_pack::TestPack::shop();
    let mut plan = Plan::parse(&pack.plan_text()).unwrap();
    plan.networks.push("front".into());
    plan.services[1].nets.push(Net {
        network: 1,
        names: vec!["web".into()],
    });
    plan
}

fn plan() -> FaultPlan {
    FaultPlan::new(&faults("level = \"high\""), &pack_plan()).unwrap()
}

/// What a guest writes that carries `schedule` out up to `until` ns into the window.
fn console(schedule: &Schedule, until: u64) -> Vec<String> {
    let mut marks: Vec<(u64, String)> = Vec::new();
    for f in schedule.faults() {
        let target = match f.target {
            Target::Service(n) => n.to_string(),
            Target::Link(l) => format!("{}/{}", l.service, l.network),
            Target::Machine | Target::Groups(_) => "-".to_string(),
        };
        let (on, off) = match f.kind {
            FaultKind::Kill | FaultKind::Restart => ("stop", "start"),
            FaultKind::Pause => ("pause", "resume"),
            FaultKind::Cut => ("cut", "heal"),
            FaultKind::Delay => ("delay", "delay"),
            FaultKind::Loss => ("loss", "loss"),
            FaultKind::Clock => ("clock", "clock"),
            FaultKind::Partition => ("partition", "partition"),
        };
        marks.push((f.start_ns, format!("{on} {target} on:{}", f.number)));
        if f.kind != FaultKind::Kill {
            marks.push((
                f.start_ns + f.length_ns,
                format!("{off} {target} off:{}", f.number),
            ));
        }
    }
    marks.push((schedule.window_ns(), "over - -".into()));
    marks.retain(|(at, _)| *at <= until);
    marks.sort_by_key(|(at, _)| *at);
    let mut out = vec!["start 2 -".to_string(), "go - -".to_string()];
    out.extend(marks.iter().map(|(_, text)| text.clone()));
    let times = [7, 9].into_iter().chain(marks.iter().map(|(at, _)| at + 9));
    let lines = (1..).zip(times).zip(&out);
    let lines = lines.map(|((n, at), text)| format!("HS_EVENT {n} {at} {text}"));
    std::iter::once("HS_JOB 1 rc=0".to_string())
        .chain(lines)
        .chain(["HS_EXIT 0 0".to_string()])
        .collect()
}

fn serial(lines: &[String]) -> Serial {
    crate::serial::parse(format!("{}\n", lines.join("\n")).as_bytes(), false)
}

#[test]
fn a_seed_always_gives_the_same_faults_and_another_seed_gives_others() {
    let first = plan().field(7).unwrap();
    assert_eq!(first, plan().field(7).unwrap());
    let many: Vec<FaultField> = (0..20).map(|s| plan().field(s).unwrap()).collect();
    assert!(many.iter().filter(|f| **f == many[0]).count() < 3);
    let text = String::from_utf8(plan().field_before_the_save().unwrap().bytes().to_vec());
    assert!(text.unwrap().trim_end().ends_with("end 0"));
}

#[test]
fn faults_come_to_the_links_and_services_of_the_pack_and_never_to_the_test() {
    let plan = plan();
    let mut links = std::collections::BTreeSet::new();
    for seed in 0..200 {
        for f in plan.schedule(seed).unwrap().faults() {
            assert_ne!(f.target.service(), Some(2), "the test");
            if let Target::Link(l) = f.target {
                links.insert((l.service, l.network));
            }
        }
    }
    assert_eq!(
        links.into_iter().collect::<Vec<_>>(),
        [(0, 0), (1, 0), (1, 1)]
    );
}

#[test]
fn a_service_that_the_pack_does_not_have_is_refused_before_anything_starts() {
    let settings = faults("level = \"low\"\n[target.a.faults.services]\nnobody = \"high\"");
    let said = FaultPlan::new(&settings, &pack_plan())
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("a service there isn't") && said.contains("No service was started"),
        "{said}"
    );
    assert!(!said.contains("nobody"), "{said}");
}

#[test]
fn a_guest_that_did_what_was_planned_is_believed_wherever_the_test_ended() {
    let plan = plan();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let ends = schedule.faults().iter().map(|f| f.start_ns);
        for until in ends.chain([0, u64::MAX]) {
            let lines = console(&schedule, until);
            assert_eq!(
                plan.why_not_done(seed, &serial(&lines)),
                None,
                "{seed} {until}"
            );
        }
    }
}

/// A seed with at least three faults.
fn some_seed(plan: &FaultPlan) -> (u64, Schedule) {
    let mut seeds = (1..).map(|s| (s, plan.schedule(s).unwrap()));
    seeds.find(|(_, s)| s.faults().len() > 2).unwrap()
}

#[test]
fn a_guest_that_left_a_fault_out_or_did_another_is_never_believed() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
    let whole = console(&schedule, u64::MAX);
    // Each of these is numbered again, so that only the missing fault gives it away.
    let of = |lines: Vec<String>| {
        let mut n = 0;
        let numbered = lines
            .into_iter()
            .map(|l| match l.strip_prefix("HS_EVENT ") {
                None => l,
                Some(rest) => {
                    n += 1;
                    format!("HS_EVENT {n} {}", rest.split_once(' ').unwrap().1)
                }
            });
        numbered.collect::<Vec<_>>()
    };
    let without = |word: &str| {
        let kept = whole.iter().filter(|l| !l.ends_with(word)).cloned();
        of(kept.collect())
    };
    assert_eq!(says(&whole), None);
    for word in ["on:1", "off:1", "on:2", "off:2", "go - -"] {
        assert!(says(&without(word)).is_some(), "without {word}");
    }
    let other = plan.schedule(seed + 1).unwrap();
    assert!(says(&console(&other, u64::MAX)).is_some(), "another seed's");
    assert!(says(&["HS_JOB 1 rc=0".into(), "HS_EXIT 0 0".into()]).is_some());
    let missing: Vec<String> = whole
        .iter()
        .filter(|l| !l.ends_with("on:2"))
        .cloned()
        .collect();
    assert!(says(&missing).unwrap().contains("missing or repeated"));
}

/// The right number, kind and order do not make up for the wrong target.
#[test]
fn a_fault_done_to_another_service_or_link_is_not_the_planned_one() {
    let plan = plan();
    let mut tried = std::collections::BTreeSet::new();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let first = schedule.faults()[0];
        let (own, other) = match first.target {
            Target::Service(n) => (n.to_string(), (1 - n).to_string()),
            Target::Link(l) => {
                let own = format!("{}/{}", l.service, l.network);
                let other = if own == "1/1" { "1/0" } else { "1/1" };
                (own, other.to_string())
            }
            Target::Machine | Target::Groups(_) => unreachable!("neither was asked for"),
        };
        tried.insert(matches!(first.target, Target::Link(_)));
        for word in ["on:1", "off:1"] {
            let mut lines = console(&schedule, u64::MAX);
            let line = lines.iter_mut().find(|l| l.ends_with(word)).unwrap();
            *line = line.replace(&format!(" {own} {word}"), &format!(" {other} {word}"));
            let why = plan.why_not_done(seed, &serial(&lines)).unwrap();
            assert!(why.contains("fault 1 is not what was planned"), "{why}");
        }
    }
    assert_eq!(tried.len(), 2, "services and links");
}

#[test]
fn a_test_service_that_is_named_has_only_its_links_cut() {
    let whole = pack_plan();
    let test = whole
        .services
        .iter()
        .find(|s| s.role == Role::Test)
        .unwrap();
    let names = whole.services.iter().filter(|s| s.role != Role::Test);
    let off: String = names.map(|s| format!("{} = \"off\"\n", s.name)).collect();
    let table = format!(
        "level = \"low\"\nkinds = [\"cut\"]\n[target.a.faults.services]\n{off}{} = \"high\"",
        test.name
    );
    let mut whole = whole.clone();
    whole.services[2].nets = vec![Net {
        network: 0,
        names: vec!["check".into()],
    }];
    let plan = FaultPlan::new(&faults(&table), &whole).unwrap();
    for seed in 0..100 {
        let schedule = plan.schedule(seed).unwrap();
        assert!(!schedule.faults().is_empty());
        let its_link = Target::Link(Link {
            service: 2,
            network: 0,
        });
        assert!(schedule.faults().iter().all(|f| f.target == its_link));
    }
}

#[test]
fn a_trial_that_was_cut_off_may_end_in_the_middle_of_a_line() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let mut lines = console(&schedule, schedule.faults()[1].start_ns);
    *lines.last_mut().unwrap() = "HS_EVENT 9".to_string();
    let open = crate::serial::parse(lines.join("\n").as_bytes(), false);
    assert_eq!(plan.why_not_done(seed, &open), None);
    assert!(plan.why_not_done(seed, &serial(&lines)).is_some());
    let early = serial(&["HS_JOB 1 rc=0".into()]);
    assert_eq!(plan.why_not_done(seed, &early), None);
}

#[test]
fn a_whole_last_line_counts_in_a_trial_that_did_not_end() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let undone = [
        "HS_JOB 1 rc=0",
        "HS_EVENT 1 7 go - -",
        "HS_EVENT 2 9 over - -",
    ];
    let undone = undone.map(String::from);
    assert!(plan.why_not_done(seed, &serial(&undone)).is_some());
    let first = schedule.faults()[0];
    let mut lines = console(&schedule, first.start_ns);
    lines.pop();
    let began = plan.bundle_params(seed, &serial(&lines));
    assert!(began[0].1.ends_with("still on when the trial ended"));
}

#[test]
fn a_fault_whose_moment_has_passed_must_have_been_done() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let first = schedule.faults()[0];
    let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
    let trial = |events: &[(u64, String)], exit: bool| {
        let lines = (1..).zip(events);
        let lines = lines.map(|(n, (at, text))| format!("HS_EVENT {n} {at} {text}"));
        let exit = exit.then(|| "HS_EXIT 0 0".to_string());
        lines.chain(exit).collect::<Vec<_>>()
    };
    let (go, healthy) = ("go - -".to_string(), "healthy 0 -".to_string());
    for exit in [true, false] {
        let nothing = |at| trial(&[(10, go.clone()), (at, healthy.clone())], exit);
        let due = 10 + first.start_ns;
        assert_eq!(
            says(&nothing(due + SLACK_NS)),
            None,
            "it may be a little late"
        );
        let why = says(&nothing(due + SLACK_NS + 1)).unwrap();
        assert!(why.contains("fault 1 never came"), "{why}");
    }
    // One fault alone, begun and never ended.
    let alone = schedule.keeping(|f| f.number == 1);
    let begun = console(&alone, first.start_ns);
    let begins = begun.iter().find(|l| l.ends_with("on:1")).unwrap();
    let begins = begins.splitn(4, ' ').nth(3).unwrap().to_string();
    let end = first.start_ns + first.length_ns;
    let stays = |last: u64| {
        let events = [
            (0, go.clone()),
            (first.start_ns, begins.clone()),
            (last, healthy.clone()),
        ];
        let done = Done::read(&serial(&trial(&events, true))).unwrap();
        done.disagrees_with(&alone)
    };
    assert_eq!(stays(end + SLACK_NS), None);
    assert!(stays(end + SLACK_NS + 1)
        .unwrap()
        .contains("fault 1 never ended"));
    // Nothing planned, but the window has to end.
    let none = schedule.without_faults();
    let events = [
        (0, go.clone()),
        (none.window_ns() + SLACK_NS + 1, healthy.clone()),
    ];
    let done = Done::read(&serial(&trial(&events, true))).unwrap();
    assert!(done.disagrees_with(&none).is_some());
}

#[test]
fn a_log_that_was_too_long_is_still_held_against_the_plan() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let long = |lines: &[String]| Serial {
        truncated: true,
        ..serial(lines)
    };
    let mut lines = console(&schedule, schedule.faults()[0].start_ns);
    lines.pop();
    assert_eq!(plan.why_not_done(seed, &long(&lines)), None);
    let other = plan.schedule(seed + 1).unwrap();
    let of_another = console(&other, u64::MAX);
    assert!(plan.why_not_done(seed, &long(&of_another)).is_some());
}

#[test]
fn faults_that_could_never_happen_are_refused_before_anything_starts() {
    let refused = |table: &str, plan: &Plan| {
        let said = FaultPlan::new(&faults(table), plan).err();
        said.is_some_and(|e| e.to_string().contains("nothing they could be done to"))
    };
    let whole = pack_plan();
    let mut offline = whole.clone();
    offline.services.iter_mut().for_each(|s| s.nets.clear());
    assert!(!refused("level = \"low\"", &whole));
    assert!(!refused("level = \"low\"", &offline));
    for kinds in ["\"cut\"", "\"delay\"", "\"cut\", \"delay\", \"loss\""] {
        let table = format!("level = \"low\"\nkinds = [{kinds}]");
        assert!(refused(&table, &offline), "{kinds}");
    }
    let names = whole.services.iter().filter(|s| s.role != Role::Test);
    let off: String = names.map(|s| format!("{} = \"off\"\n", s.name)).collect();
    let all_off = format!("level = \"low\"\n[target.a.faults.services]\n{off}");
    assert!(refused(&all_off, &whole));
}

#[test]
fn a_finding_names_each_fault_and_what_became_of_it() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let first = schedule.faults()[0];
    let lines = serial(&console(&schedule, first.start_ns));
    let mut params = plan.bundle_params(seed, &lines);
    let held = params.pop().unwrap();
    assert_eq!(held, (format!("fault_plan.{seed}"), schedule.to_text()));
    assert_eq!(params.len(), schedule.faults().len());
    assert_eq!(params[0].0, "fault.1");
    let begins = format!("{} {} at ", first.kind.as_str(), plan.name_of(first.target));
    assert!(params[0].1.starts_with(&begins), "{params:?}");
    assert!(
        params[0].1.ends_with("; still on when the trial ended"),
        "{params:?}"
    );
    assert!(
        params[2].1.ends_with("; the trial had ended by then"),
        "{params:?}"
    );
    let whole = plan.bundle_params(seed, &serial(&console(&schedule, u64::MAX)));
    let end = seconds(first.start_ns + first.length_ns);
    assert!(
        whole[0].1.ends_with(&format!("; over at {end}")),
        "{whole:?}"
    );
}

#[test]
fn a_run_without_the_faults_gives_an_empty_schedule_and_expects_nothing_more() {
    let with = plan();
    let (seed, schedule) = some_seed(&with);
    let without = with.clone().leaving_out(true);
    let empty = without.schedule(seed).unwrap();
    assert!(empty.faults().is_empty() && empty.window_ns() == schedule.window_ns());
    // The settings, which name the input and the save, stay as they are.
    assert_eq!(without.settings_text(), with.settings_text());
    let before = |p: &FaultPlan| p.field_before_the_save().unwrap();
    assert_eq!(before(&without), before(&with));
    let quiet = serial(&console(&empty, u64::MAX));
    assert_eq!(without.why_not_done(seed, &quiet), None);
    let faulty = serial(&console(&schedule, u64::MAX));
    assert!(without.why_not_done(seed, &faulty).is_some());
    let params = without.bundle_params(seed, &quiet);
    assert_eq!(params, [("faults_left_out".to_string(), "yes".to_string())]);
    assert!(without.note().contains("counts in no rate"));
}

#[test]
fn the_events_of_a_trial_are_read_up_to_the_first_bad_one() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let mut lines = vec![
        "HS_EVENT 1 1 healthy 0 -".to_string(),
        "HS_READY".to_string(),
    ];
    lines.extend(console(&schedule, u64::MAX));
    let all = events_of_trial(&serial(&lines).lines);
    assert_eq!(
        all.len(),
        2 * schedule.faults().len() + 3,
        "none from before the save"
    );
    assert_eq!(plan.why_not_done(seed, &serial(&lines)), None);
    lines[5] = "HS_EVENT 90 1 go - -".to_string();
    assert_eq!(events_of_trial(&serial(&lines).lines).len(), 2);
}

/// Whichever reader looks at it: the save is where the judge has it, at the last ready line before the first job line.
#[test]
fn a_ready_line_after_the_job_line_hides_no_event_and_no_missing_fault() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let whole = console(&schedule, u64::MAX);
    let other = console(&plan.schedule(seed + 1).unwrap(), u64::MAX);
    let early = ["HS_READY".to_string(), "HS_READY".to_string()];
    let of = |trial: &[String], late: &[String]| serial(&[&early, trial, late].concat());
    assert_eq!(plan.why_not_done(seed, &of(&whole, &[])), None);
    let hidden = of(
        &other[..other.len() - 1],
        &[&early[..1], &whole[1..]].concat(),
    );
    assert!(plan.why_not_done(seed, &hidden).is_some());
    let events = events_of_trial(&of(&whole, &early[..1]).lines);
    assert_eq!(events.len(), 2 * schedule.faults().len() + 3);
}

#[test]
fn a_service_that_did_its_job_before_the_save_gets_no_faults() {
    let mut whole = pack_plan();
    whole.services[1].after = vec![(0, Until::Completed)];
    for table in [
        "level = \"high\"".to_string(),
        format!(
            "level = \"high\"\n[target.a.faults.services]\n{} = \"high\"",
            whole.services[0].name
        ),
    ] {
        let plan = FaultPlan::new(&faults(&table), &whole).unwrap();
        for seed in 0..100 {
            let schedule = plan.schedule(seed).unwrap();
            assert!(!schedule.faults().is_empty());
            assert!(schedule
                .faults()
                .iter()
                .all(|f| f.target.service() == Some(1)));
        }
        assert_eq!(plan.settings_text(), faults(&table).text());
    }
    // With only such services there is nothing to break.
    let other = whole.services[1].name.clone();
    let off = format!("level = \"high\"\n[target.a.faults.services]\n{other} = \"off\"");
    let refused = FaultPlan::new(&faults(&off), &whole).unwrap_err();
    assert!(refused
        .to_string()
        .contains("nothing they could be done to"));
    // A kind that only such a service could have is refused by its name.
    let named = off.replace("\n[", "\nkinds = [\"restart\", \"clock\"]\n[");
    let refused = FaultPlan::new(&faults(&named), &whole).unwrap_err();
    assert!(
        refused.to_string().contains("`restart` needs a service"),
        "{refused}"
    );
}

#[test]
fn a_planned_kill_has_to_come_and_never_ends() {
    let table = "level = \"high\"\nkinds = [\"kill\"]";
    let plan = FaultPlan::new(&faults(table), &pack_plan()).unwrap();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let [kill] = schedule.faults() else {
            panic!("{:?}", schedule.faults());
        };
        let (n, service) = (kill.number, kill.target.service().unwrap());
        let whole = console(&schedule, u64::MAX);
        let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
        assert_eq!(says(&whole), None);
        let text = whole.join("\n");
        let stop = format!("stop {service} on:{n}");
        let started = text.replace("over - -", &format!("start {service} off:{n}"));
        let other = text.replace(&stop, &format!("stop {} on:{n}", 1 - service));
        let left_out = text.replace(&stop, &format!("stop {service} skip:{n}"));
        let nothing = text.replace(&stop, &format!("healthy {service} -"));
        let of = |t: &str| t.split('\n').map(String::from).collect::<Vec<_>>();
        for wrong in [started, other, nothing] {
            assert!(says(&of(&wrong)).is_some(), "{wrong}");
        }
        assert_eq!(says(&of(&left_out)), None);
        let line = &plan.bundle_params(seed, &serial(&whole))[0].1;
        let name = &pack_plan().services[usize::from(service)].name;
        let want = format!(
            "kill {name} at {}; not started again",
            seconds(kill.start_ns)
        );
        assert_eq!(*line, want);
    }
}

#[test]
fn a_clock_jump_is_the_whole_machines_and_has_to_come_and_to_be_set_right() {
    let table = "level = \"high\"\nkinds = [\"clock\"]";
    let plan = FaultPlan::new(&faults(table), &pack_plan()).unwrap();
    let mut ways = std::collections::BTreeSet::new();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let whole = console(&schedule, u64::MAX);
        let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
        assert_eq!(says(&whole), None);
        let text = whole.join("\n");
        let of = |t: &str| t.split('\n').map(String::from).collect::<Vec<_>>();
        for (was, is) in [
            ("clock - on:1", "quiet - -"),
            ("clock - off:1", "quiet - -"),
            ("clock - on:1", "pause 0 on:1"),
        ] {
            assert!(text.contains(was));
            assert!(says(&of(&text.replace(was, is))).is_some(), "{was}: {is}");
        }
        let lines = plan.bundle_params(seed, &serial(&whole));
        for (fault, (_, line)) in schedule.faults().iter().zip(&lines) {
            assert_eq!(fault.target, Target::Machine);
            let way = if fault.amount < 0 { "back" } else { "ahead" };
            let ms = fault.amount.abs();
            let step = format!("{way} by {}.{:03} s", ms / 1000, ms % 1000);
            let (at, long) = (seconds(fault.start_ns), seconds(fault.length_ns));
            let want = format!("clock of the whole machine {step} at {at} for {long}; over at ");
            assert!(line.starts_with(&want), "{line}");
            ways.insert(way);
        }
        // The test ends while the clock is wrong: that is no error, and the bundle says it.
        let first = &schedule.faults()[0];
        let early = console(&schedule, first.start_ns + first.length_ns - 1);
        assert_eq!(says(&early), None);
        let line = &plan.bundle_params(seed, &serial(&early))[0].1;
        assert!(line.ends_with("; still on when the trial ended"), "{line}");
    }
    assert_eq!(ways.len(), 2);
}

#[test]
fn a_partition_has_to_come_and_to_end_and_the_bundle_names_both_groups() {
    let table = "level = \"high\"\nkinds = [\"partition\"]";
    let plan = FaultPlan::new(&faults(table), &pack_plan()).unwrap();
    let (seed, schedule) = some_seed(&plan);
    let whole = console(&schedule, u64::MAX);
    let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
    assert_eq!(says(&whole), None);
    let text = whole.join("\n");
    for (was, is) in [
        ("partition - on:1", "quiet - -"),
        ("partition - off:1", "quiet - -"),
        ("partition - on:1", "clock - on:1"),
    ] {
        assert!(text.contains(was));
        let other: Vec<String> = text.replace(was, is).split('\n').map(Into::into).collect();
        assert!(says(&other).is_some(), "{was}: {is}");
    }
    let (_, line) = &plan.bundle_params(seed, &serial(&whole))[0];
    assert!(
        line.starts_with("partition db from web at ") && line.contains("; over at "),
        "{line}"
    );
}

#[test]
fn a_bundle_gives_its_partition_back_and_none_of_a_service_that_is_not_there() {
    let table = "level = \"high\"\nkinds = [\"partition\"]";
    let plan = FaultPlan::new(&faults(table), &pack_plan()).unwrap();
    let (seed, schedule) = some_seed(&plan);
    let with = |text: String| {
        let bundle = Bundle::new(seed, "t", vec![]).with_param(format!("fault_plan.{seed}"), text);
        plan.clone().given_by(&bundle, &[seed], true)
    };
    let given = with(schedule.to_text()).unwrap();
    assert_eq!(given.schedule(seed).unwrap(), schedule);
    assert!(!given.would_draw_others());

    let fault = schedule.faults()[0];
    let Target::Groups(groups) = fault.target else {
        panic!("{fault:?}")
    };
    let (first, second) = groups.bits();
    let was = format!(" partition {first} {second} ");
    let text = schedule.to_text();
    assert!(text.contains(&was), "{text}");
    let nobody = format!(" partition {first} {} ", second | 1 << 9);
    let refused = with(text.replacen(&was, &nobody, 1)).unwrap_err();
    assert!(refused.contains("is not for this target"), "{refused}");
}

#[test]
fn a_partition_needs_two_services_that_share_a_network() {
    let only = "level = \"low\"\nkinds = [\"partition\"]";
    let both = "level = \"low\"\nkinds = [\"cut\", \"partition\"]";
    let apart = |table: &str| {
        let mut plan = pack_plan();
        plan.services[1].nets.retain(|n| n.network == 1);
        let made = FaultPlan::new(&faults(table), &plan);
        made.map(|p| p.note()).unwrap_err().to_string()
    };
    assert!(apart(only).contains("`partition` two services that share one"));
    let said = apart(both);
    assert!(
        said.contains("`partition` needs two services that share a network"),
        "{said}"
    );
    assert!(FaultPlan::new(&faults(both), &pack_plan()).is_ok());
}

/// Two seconds, as the docs say: not less, for a guest may be late, and not more, or a fault that never came would pass.
#[test]
fn a_fault_that_is_missing_is_missed_two_seconds_after_its_moment() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let due = 9 + schedule.faults()[0].start_ns;
    let last_word_at = |ns: u64| {
        let lines = [
            "HS_JOB 1 rc=0".to_string(),
            "HS_EVENT 1 7 start 2 -".into(),
            "HS_EVENT 2 9 go - -".into(),
            format!("HS_EVENT 3 {} healthy 0 -", due + ns),
            "HS_EXIT 0 0".into(),
        ];
        plan.why_not_done(seed, &serial(&lines))
    };
    assert_eq!(last_word_at(1_999_000_000), None);
    let said = last_word_at(2_001_000_000).unwrap();
    assert!(said.contains("never came"), "{said}");
}

/// The judge asks two things of a trial's lines: that they are all there, and that the faults were done. Whichever asks for more decides.
#[test]
fn a_trial_with_faults_has_to_satisfy_both_rules_of_its_judge() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let mut whole = console(&schedule, u64::MAX);
    whole.insert(1, "HS_SVC 2 check".into());
    let without = shop();
    let with = Project {
        faults: Some(plan),
        ..shop()
    };
    let verdict = |project: &Project, lines: &[String]| {
        let judged = project.judge_log(&serial(lines), false, LogEnd::Unchecked, 30, seed);
        judged.unwrap().verdict
    };
    assert_eq!(verdict(&with, &whole), Verdict::Pass);
    // The faults were done, but nothing says that the test was started.
    let mut unstarted = whole.clone();
    unstarted.remove(1);
    let said = verdict(&with, &unstarted);
    assert!(matches!(said, Verdict::Inconclusive(_)), "{said:?}");
    // A gap in the events is an error of the tooling here. Without faults it only is no answer.
    let mut gap = whole.clone();
    let over = gap.iter().position(|l| l.ends_with("over - -")).unwrap();
    gap[over] = "HS_EVENT 99 9000000000 over - -".into();
    assert!(matches!(verdict(&with, &gap), Verdict::Infra(_)));
    assert!(matches!(verdict(&without, &gap), Verdict::Inconclusive(_)));
    // It is no finding either, even when the test failed.
    *gap.last_mut().unwrap() = "HS_EXIT 1 0".into();
    assert!(matches!(verdict(&with, &gap), Verdict::Infra(_)));
    // Two exits are never a pass, faults or not.
    let twice = [&whole[..], &["HS_EXIT 0 0".into()]].concat();
    assert_ne!(verdict(&with, &twice), Verdict::Pass);
}

#[test]
fn a_delay_and_a_loss_begin_and_end_at_their_link_and_the_bundle_says_how_strong_they_were() {
    let table = "level = \"high\"\nkinds = [\"delay\", \"loss\"]";
    let plan = FaultPlan::new(&faults(table), &pack_plan()).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let whole = console(&schedule, u64::MAX);
        let says = |lines: &[String]| plan.why_not_done(seed, &serial(lines));
        assert_eq!(says(&whole), None);
        let text = whole.join("\n");
        let swapped = text
            .replace("delay", "?")
            .replace("loss", "delay")
            .replace('?', "loss");
        let swapped: Vec<String> = swapped.split('\n').map(String::from).collect();
        assert!(says(&swapped).is_some(), "the other kind is another fault");
        let lines = plan.bundle_params(seed, &serial(&whole));
        for (fault, (_, line)) in schedule.faults().iter().zip(&lines) {
            let much = match fault.kind {
                FaultKind::Delay => format!(
                    " by {}.{:03} ms at ",
                    fault.amount / 1000,
                    fault.amount % 1000
                ),
                _ => format!(" of {}.{}% at ", fault.amount / 10, fault.amount % 10),
            };
            assert!(
                line.contains(&much) && line.contains(" on network "),
                "{line}"
            );
            assert!(line.contains("; over at "), "{line}");
            seen.insert(fault.kind);
        }
    }
    assert_eq!(seen.len(), 2);
}

/// The lines `texts` as events, each at its own time.
fn trial_of(texts: &[(u64, String)]) -> Vec<String> {
    let lines = (1..).zip(texts);
    let lines = lines.map(|(n, (at, text))| format!("HS_EVENT {n} {at} {text}"));
    lines.chain(["HS_EXIT 0 0".to_string()]).collect()
}

/// What the guest says of `schedule` when the test asks for quiet `into_ns` after fault 1 began and for faults again `long_ns` later.
/// Every event comes when it is due on the clock of the time for faults.
fn with_quiet(schedule: &Schedule, into_ns: u64, long_ns: u64) -> Vec<(u64, String)> {
    const GO: u64 = 1_000;
    let quiet = schedule.faults()[0].start_ns + into_ns;
    let mut out = vec![(GO, "go - -".to_string())];
    let mut ends = Vec::new();
    for line in console(schedule, u64::MAX) {
        let words: Vec<&str> = line.splitn(4, ' ').collect();
        let ["HS_EVENT", _, at, text] = words[..] else {
            continue;
        };
        let at = at.parse::<u64>().unwrap().saturating_sub(9);
        if text.starts_with("go") || text.starts_with("start 2 -") {
            continue;
        }
        let number = text
            .split_once("off:")
            .map(|(_, n)| n.parse::<u8>().unwrap());
        let was_on = number.is_some_and(|n| {
            let mut all = schedule.faults().iter();
            all.any(|f| f.number == n && f.start_ns <= quiet)
        });
        if at <= quiet {
            out.push((GO + at, text.to_string()));
        } else if was_on {
            ends.push((GO + quiet + 2, text.to_string()));
        } else {
            out.push((GO + at + long_ns, text.to_string()));
        }
    }
    let from = out.iter().position(|(at, _)| *at > GO + quiet);
    let from = from.unwrap_or(out.len());
    let mut asked = vec![(GO + quiet + 1, "quiet - -".to_string())];
    asked.extend(ends);
    asked.push((GO + quiet + long_ns, "go - -".to_string()));
    out.splice(from..from, asked);
    out
}

#[test]
fn a_quiet_time_moves_the_faults_after_it_and_ends_the_one_that_is_on() {
    const LONG: u64 = 7_000_000_000;
    let plan = plan();
    for seed in 0..50 {
        let schedule = plan.schedule(seed).unwrap();
        let events = with_quiet(&schedule, 500_000, LONG);
        let lines = trial_of(&events);
        assert_eq!(plan.why_not_done(seed, &serial(&lines)), None, "{lines:#?}");
        // Without the word `go` nothing may come any more, and without `quiet` it is all much too late.
        for word in ["quiet - -", "go - -"] {
            let at = events.iter().rposition(|(_, t)| t == word).unwrap();
            let mut fewer = events.clone();
            fewer.remove(at);
            let why = plan.why_not_done(seed, &serial(&trial_of(&fewer)));
            assert!(why.is_some(), "without {word}: {fewer:#?}");
        }
        let mut params = plan.bundle_params(seed, &serial(&lines));
        assert_eq!(params.pop().unwrap().1, schedule.to_text());
        assert!(
            params[0].1.contains("; ended early at ")
                && params[0].1.ends_with(", because the test asked for quiet"),
            "{params:?}"
        );
        let (key, times) = params.last().unwrap();
        let quiet = schedule.faults()[0].start_ns + 500_000;
        let want = format!("{} to {}", seconds(quiet + 1), seconds(quiet + LONG));
        assert_eq!((key.as_str(), times), ("faults_quiet", &want));
        assert!(params.iter().all(|(k, _)| k != "faults_never_asked"));
    }
}

#[test]
fn a_fault_that_begins_or_stays_on_in_a_quiet_time_is_an_error() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let says = |events: &[(u64, String)]| plan.why_not_done(seed, &serial(&trial_of(events)));
    let first = schedule.faults()[0];
    let began = with_quiet(&schedule, 0, 1).remove(1).1;
    let go = (10, "go - -".to_string());
    let on = (10 + first.start_ns, began);
    let quiet_ns = on.0 + 5;
    let quiet = (quiet_ns, "quiet - -".to_string());
    let last = |ns: u64| (quiet_ns + ns, "healthy 0 -".to_string());
    assert_eq!(
        says(&[go.clone(), on.clone(), quiet.clone(), last(SLACK_NS)]),
        None
    );
    let why = says(&[go.clone(), on.clone(), quiet.clone(), last(SLACK_NS + 1)]);
    assert!(why.unwrap().contains("fault 1 never ended"));
    // Faults may come again only when the last one has ended.
    let again = (quiet_ns + 5, go.1.clone());
    let why = says(&[go.clone(), on.clone(), quiet.clone(), again]);
    assert!(why.unwrap().contains("when the test wanted faults"));
    let early = (first.start_ns, quiet.1.clone());
    let why = says(&[go.clone(), early, on]);
    assert!(why.unwrap().contains("fault 1 is not what was planned"));
    // A long quiet time with nothing on is as it should be.
    let at_once = (11, quiet.1.clone());
    let much_later = (60_000_000_000, last(0).1);
    assert_eq!(says(&[go.clone(), at_once.clone(), much_later]), None);
    // The time for faults can't end while it stands still, and a word that changes nothing is never reported.
    let over = (12, "over - -".to_string());
    let why = says(&[go.clone(), at_once.clone(), over]);
    assert!(why.unwrap().contains("wrong moment"));
    for twice in [
        vec![go.clone(), go.clone()],
        vec![go, at_once.clone(), at_once],
    ] {
        assert!(says(&twice).is_some(), "{twice:?}");
    }
}

#[test]
fn a_test_that_never_asks_met_no_faults_and_everything_says_so() {
    let plan =
        FaultPlan::new(&faults("level = \"high\"\nstart = \"asked\""), &pack_plan()).unwrap();
    assert!(plan.note().contains("from the moment the test asks"));
    let (seed, schedule) = some_seed(&plan);
    assert_eq!(schedule.start(), Start::WhenAsked);
    let never = serial(&trial_of(&[(60_000_000_000, "healthy 0 -".to_string())]));
    let asked = serial(&console(&schedule, u64::MAX));
    for (trial, never_asked) in [(&never, true), (&asked, false)] {
        assert_eq!(plan.why_not_done(seed, trial), None);
        assert_eq!(plan.was_never_asked(trial), never_asked);
        let params = plan.bundle_params(seed, trial);
        let said = params.contains(&("faults_never_asked".into(), "yes".into()));
        assert_eq!(said, never_asked, "{params:?}");
        let faults = params.iter().filter(|(k, _)| k.starts_with("fault."));
        for (_, line) in faults {
            let never_came = line.ends_with("; never came, the test did not ask for faults");
            assert_eq!(never_came, never_asked, "{line}");
        }
    }
    // A fault before the first `go` was not asked for.
    let mut early = console(&schedule, u64::MAX);
    let go = early.iter().position(|l| l.ends_with("go - -")).unwrap();
    early[go] = early[go].replace("go - -", "healthy 0 -");
    assert!(plan.why_not_done(seed, &serial(&early)).is_some());
    let judged = |verdict| Judged {
        verdict,
        exit_code: Some(0),
        signal: None,
        started: true,
    };
    let mut tally = AskTally::default();
    tally.add(&judged(Verdict::Pass), &plan, &asked);
    assert_eq!(tally.warning(), None);
    tally.add(&judged(Verdict::Violation("v".into())), &plan, &never);
    tally.add(&judged(Verdict::Hang("h".into())), &plan, &never);
    assert!(tally
        .warning()
        .unwrap()
        .starts_with("In 1 of 2 trials there were NO faults"));
    // Where the faults are left out, or begin with the test, there is nothing to ask for.
    assert!(!plan.leaving_out(true).was_never_asked(&never));
}

#[test]
fn a_kind_that_nothing_can_use_is_refused_when_it_is_named_and_said_when_it_is_not() {
    let whole = pack_plan();
    let mut offline = whole.clone();
    offline.services.iter_mut().for_each(|s| s.nets.clear());
    let made =
        |table: &str, plan: &Plan| FaultPlan::new(&faults(table), plan).map_err(|e| e.to_string());
    for (kinds, named) in [
        ("\"restart\", \"cut\"", "`cut` needs"),
        ("\"pause\", \"delay\", \"loss\"", "`delay`, `loss` need"),
        ("\"clock\", \"loss\"", "`loss` needs"),
    ] {
        let table = format!("level = \"low\"\nkinds = [{kinds}]");
        assert!(made(&table, &whole).is_ok(), "{kinds}");
        let said = made(&table, &offline).unwrap_err();
        assert!(
            said.contains(named)
                && said.contains("on a network")
                && said.contains("No service was started"),
            "{said}"
        );
    }
    // Only the test's link is left: there is no service to stop.
    let names = whole.services.iter().filter(|s| s.role != Role::Test);
    let off: String = names.map(|s| format!("{} = \"off\"\n", s.name)).collect();
    let mut linked = whole.clone();
    linked.services[2].nets = vec![Net {
        network: 0,
        names: vec!["check".into()],
    }];
    let test = &whole.services[2].name;
    let table = format!(
        "level = \"low\"\nkinds = [\"kill\", \"cut\"]\n[target.a.faults.services]\n{off}{test} = \"high\""
    );
    let said = made(&table, &linked).unwrap_err();
    assert!(
        said.contains("`kill` needs a service other than the one with the test"),
        "{said}"
    );
    // The usual kinds, which nobody named, are used as far as they can be, and the run says which can't.
    let usual = made("level = \"low\"", &offline).unwrap();
    assert!(
        usual.note().contains("There will be no `cut`"),
        "{}",
        usual.note()
    );
    let all = made("level = \"low\"", &whole).unwrap();
    assert!(!all.note().contains("There will be no"), "{}", all.note());
}

/// What the real guest wrote for a schedule with every kind of fault. `guest/dhyve/tests/qemu_faults.py` checks that it still writes it.
const CONSOLES: &str = include_str!("../../../guest/dhyve/tests/fault_consoles.txt");

/// The console that dhyve would leave. There the guest ends by a call to dhyve; QEMU has no such call, so the guest turns the machine
/// off and the kernel says so in one more line.
fn as_on_dhyve(console: &str) -> Serial {
    let ours = match console.trim_end().rsplit_once('\n') {
        Some((ours, last)) if last.ends_with("] reboot: Power down") => ours,
        _ => console,
    };
    crate::serial::parse(format!("{}\n", ours.trim_end()).as_bytes(), false)
}

#[test]
fn what_the_real_guest_writes_for_every_kind_of_fault_is_judged() {
    let (mut kinds, mut quiets) = (Vec::new(), 0);
    for block in CONSOLES.split("== ").skip(1) {
        let (head, console) = block.split_once("-- console\n").unwrap();
        let (name, schedule) = head.split_once('\n').unwrap();
        let schedule = Schedule::parse(schedule.as_bytes()).unwrap();
        kinds.extend(schedule.faults().iter().map(|f| f.kind));
        quiets += Done::read(&as_on_dhyve(console))
            .unwrap()
            .quiet_times()
            .iter()
            .count();
        let judged = |console: &str| {
            let serial = as_on_dhyve(console);
            let why = Done::read(&serial).map(|done| done.disagrees_with(&schedule));
            assert_eq!(why, Ok(None), "{name}");
            shop()
                .judge_log(&serial, false, LogEnd::Unchecked, 30, 0)
                .unwrap()
                .verdict
        };
        assert_eq!(judged(console), Verdict::Pass, "{name}");
        let failed = judged(&console.replace("HS_EXIT 0 0", "HS_EXIT 1 0"));
        assert!(
            matches!(failed, Verdict::Violation(_)),
            "{name}: {failed:?}"
        );
    }
    let missing: Vec<_> = FaultKind::ALL
        .iter()
        .filter(|k| !kinds.contains(k))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!(quiets, 1, "one of the consoles has a time without faults");
}

// ---- a trial that went on from a point with other seeds ----

/// The console of a trial that took the seeds `taken` at their moments, on the plan that comes of it, and that plan.
fn went_on(plan: &FaultPlan, first: u64, taken: &[(u64, u64)]) -> (Vec<(u64, String)>, Schedule) {
    let mut schedule = plan.schedule(first).unwrap();
    for (seed, at) in taken {
        let new = plan.schedule(*seed).unwrap();
        schedule = schedule.branched(Some(*at), &new).unwrap();
    }
    let mut events: Vec<(u64, String)> = console(&schedule, u64::MAX)
        .iter()
        .filter_map(|l| {
            l.strip_prefix("HS_EVENT ")?
                .split_once(' ')?
                .1
                .split_once(' ')
        })
        .map(|(at, text)| (at.parse().unwrap(), text.to_string()))
        .collect();
    for (seed, at) in taken {
        // Right after what was due by then: the window begins at 9.
        let place = events.iter().rposition(|(t, _)| *t <= at + 9).unwrap();
        events.insert(place + 1, (at + 9, format!("branch - seed:{seed},at:{at}")));
    }
    (events, schedule)
}

fn from_point(before: &[u64], events: &[(u64, String)]) -> Serial {
    Serial {
        seeds_before: before.to_vec(),
        ..serial(&trial_of(events))
    }
}

/// Moments of a trial of `seed`: before, at, inside and after its faults.
fn moments(plan: &FaultPlan, seed: u64) -> Vec<u64> {
    let schedule = plan.schedule(seed).unwrap();
    let faults = schedule.faults().iter();
    let of = faults.flat_map(|f| [f.start_ns, f.start_ns + f.length_ns / 2 + 1]);
    of.chain([1, schedule.window_ns() - 1]).collect()
}

const NAMES: [&str; 3] = ["a", "b", "c"];

fn kept(plan: &FaultPlan, seed: u64, serial: &Serial) -> Option<KeptPlan> {
    let services = NAMES.map(String::from);
    let networks = ["n".to_string(), "m".to_string()];
    let names = Names {
        services: &services,
        networks: &networks,
    };
    plan.kept(seed, serial, names)
}

#[test]
fn a_trial_from_a_point_is_judged_on_what_had_begun_and_the_new_seeds_rest() {
    let plan = plan();
    let mut mixed = 0;
    for seed in 0..40 {
        for at in moments(&plan, seed) {
            let (events, schedule) = went_on(&plan, seed, &[(seed + 100, at)]);
            let serial = from_point(&[seed], &events);
            assert_eq!(
                plan.why_not_done(seed + 100, &serial),
                None,
                "{seed} {at}: {events:#?}"
            );
            let (own, new) = (plan.schedule(seed), plan.schedule(seed + 100));
            mixed += u32::from(schedule != own.unwrap() && schedule != new.unwrap());
        }
    }
    assert!(mixed > 40, "{mixed}");
}

#[test]
fn the_stored_record_of_a_trial_from_a_point_gives_its_plan_again() {
    let plan = plan();
    for seed in 0..40 {
        for at in moments(&plan, seed) {
            let later = at + 1_000_000;
            let (events, _) = went_on(&plan, seed, &[(seed + 100, at), (u64::MAX, later)]);
            let serial = from_point(&[seed, seed + 100], &events);
            let stored = serde_json::to_string(&kept(&plan, u64::MAX, &serial).unwrap()).unwrap();
            // Only the record and the target's settings are left.
            let record: KeptPlan = serde_json::from_str(&stored).unwrap();
            assert!(record.is_sound(), "{stored}");
            let seeds = record.seeds.clone().unwrap();
            let again = seeds.schedule(|s| plan.schedule(s)).unwrap().unwrap();
            let start = from_point(&[], &[]);
            let names = kept(&plan, 0, &start).unwrap();
            assert_eq!(names.seeds, None);
            let services = NAMES.map(String::from);
            let networks = ["n".to_string(), "m".to_string()];
            let names = Names {
                services: &services,
                networks: &networks,
            };
            let again = KeptPlan::new(&again, names).from_seeds(record.seeds.clone());
            assert_eq!(again, record, "{seed} {at}");
        }
    }
}

#[test]
fn a_trial_from_a_point_that_does_not_show_its_plan_is_not_believed() {
    let plan = plan();
    // A fault that the first seed had begun, one of its that never comes, and one of the new seed's.
    let (seed, at) = (0..100)
        .flat_map(|s| moments(&plan, s).into_iter().map(move |at| (s, at)))
        .find(|(s, at)| {
            let own = plan.schedule(*s).unwrap();
            let (_, merged) = went_on(&plan, *s, &[(77, *at)]);
            let stays = own.faults().iter().filter(|f| f.start_ns <= *at).count();
            (1..own.faults().len()).contains(&stays) && merged.faults().len() > stays
        })
        .unwrap();
    let (events, _) = went_on(&plan, seed, &[(77, at)]);
    let says = |before: &[u64], events: &[(u64, String)]| {
        plan.why_not_done(77, &from_point(before, events))
    };
    assert_eq!(says(&[seed], &events), None);
    let place = events
        .iter()
        .position(|(_, t)| t.starts_with("branch"))
        .unwrap();
    let with = |text: String| {
        let mut events = events.clone();
        events[place].1 = text;
        events
    };
    let mut silent = events.clone();
    silent.remove(place);
    assert!(says(&[seed], &silent)
        .unwrap()
        .contains("does not say that it took"));
    assert!(says(&[], &events).unwrap().contains("was given none"));
    for wrong in [
        format!("branch - seed:78,at:{at}"),
        format!("branch - seed:77,at:{}", at + 3_000_000_000),
        "branch - seed:77,at:-".to_string(),
    ] {
        assert!(says(&[seed], &with(wrong.clone())).is_some(), "{wrong}");
    }
    // The first seed's plan goes on as if there were no new one.
    let (old, _) = went_on(&plan, seed, &[]);
    let mut old = old;
    let after = old.iter().rposition(|(t, _)| *t <= at + 9).unwrap();
    old.insert(after + 1, events[place].clone());
    assert!(says(&[seed], &old).is_some());
    // What had begun by then comes only after the new seed was taken.
    let mut late = events.clone();
    late.swap(place - 1, place);
    late[place - 1].0 = late[place].0;
    assert!(says(&[seed], &late).is_some());
}

#[test]
fn a_seed_on_the_way_that_was_never_taken_changes_nothing_and_the_last_must_be() {
    let plan = plan();
    let (seed, at) = (3, moments(&plan, 3)[1]);
    let (events, _) = went_on(&plan, seed, &[(77, at)]);
    // The machine was saved before it could say that it took 50.
    let serial = from_point(&[seed, 50], &events);
    assert_eq!(plan.why_not_done(77, &serial), None);
    let seeds = kept(&plan, 77, &serial).unwrap().seeds.unwrap();
    assert_eq!((seeds.first, seeds.taken.len()), (seed, 1));
    // The same number twice, and one of them not taken, is the same plan.
    let twice = from_point(&[seed, 77], &events);
    assert_eq!(plan.why_not_done(77, &twice), None);
    let serial = from_point(&[seed, 77], &events);
    assert!(plan.why_not_done(50, &serial).is_some());
    assert_eq!(kept(&plan, 50, &serial), None);
}

#[test]
fn a_seed_taken_before_the_time_for_faults_or_after_the_test_is_judged_too() {
    let plan = plan();
    let (own, new) = (plan.schedule(3).unwrap(), plan.schedule(77).unwrap());
    let all = |schedule: &Schedule, place: usize, text: &str| {
        let (mut events, _) = went_on(&plan, 3, &[]);
        if schedule != &own {
            events = went_on(&plan, 77, &[]).0;
        }
        let at = events[place.min(events.len() - 1)].0;
        events.insert(place.min(events.len()), (at, text.to_string()));
        from_point(&[3], &events)
    };
    let early = all(&new, 1, "branch - seed:77,at:-");
    assert_eq!(plan.why_not_done(77, &early), None);
    let late = all(&own, usize::MAX, "branch - seed:77,at:end");
    assert_eq!(plan.why_not_done(77, &late), None);
    let params = plan.bundle_params(77, &late);
    let said = params.iter().find(|(k, _)| k == "faults_seeds").unwrap();
    assert_eq!(said.1, "3, then 77 after the test had ended");
}

#[test]
fn a_seed_taken_in_a_time_without_faults_is_judged_on_the_clock_that_stands_still() {
    let plan = plan();
    let (seed, schedule) = some_seed(&plan);
    let first = schedule.faults()[0];
    let (quiet, long) = (first.start_ns + 1_000_000, 900_000_000);
    let new = plan.schedule(77).unwrap();
    let merged = schedule.branched(Some(quiet), &new).unwrap();
    let mut events = with_quiet(&merged, 1_000_000, long);
    let place = events
        .iter()
        .position(|(_, t)| t.starts_with("quiet"))
        .unwrap();
    let next_go = (place..events.len())
        .find(|i| events[*i].1.starts_with("go"))
        .unwrap();
    let middle = events[place].0 + long / 2;
    let says = |at: u64| {
        let mut events = events.clone();
        events.insert(next_go, (middle, format!("branch - seed:77,at:{at}")));
        plan.why_not_done(77, &from_point(&[seed], &events))
    };
    assert_eq!(says(quiet), None, "{events:#?}");
    assert!(says(quiet + 3_000_000_000).is_some());
    // Before the fault that had begun.
    assert!(says(first.start_ns - 1).is_some());
    events.truncate(next_go);
    events.push((middle, format!("branch - seed:77,at:{quiet}")));
    assert_eq!(plan.why_not_done(77, &from_point(&[seed], &events)), None);
}
