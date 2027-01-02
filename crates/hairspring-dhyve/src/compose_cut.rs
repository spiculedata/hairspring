//! What is said of the trials that have an answer although the log of a service was cut: whose it was and from when.
use crate::compose_faults::seconds;
use crate::compose_judge::Project;
use crate::compose_log::{after_the_save, ComposeLog};
use crate::judge::Judged;
use crate::serial::Serial;
use hairspring_engine::verdict::Verdict;
use std::collections::BTreeMap;

/// At most this many services are named, so that the warning is not itself cut by the service that stores it.
const MOST_NAMED: usize = 4;

/// The first trial in which a service's log was cut, and how many there were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cuts {
    trials: u64,
    seed: u64,
    at_ns: u64,
    /// In how many of them a report was lost too, and the first seed of those.
    lost: u64,
    lost_seed: u64,
}

/// The trials of a run that have an answer and lack a part of a log.
#[derive(Debug, Default)]
pub(crate) struct CutTally {
    answered: u64,
    /// By the number of the service, with its name.
    cuts: BTreeMap<usize, (String, Cuts)>,
}

impl CutTally {
    pub(crate) fn add(&mut self, seed: u64, judged: &Judged, project: &Project, serial: &Serial) {
        let has_answer = matches!(
            judged.verdict,
            Verdict::Pass | Verdict::Violation(_) | Verdict::Deadlock(_)
        );
        if !has_answer {
            return;
        }
        self.answered += 1;
        let is_cut = |l: &Vec<u8>| l.starts_with(b"HS_CUT ");
        if !after_the_save(&serial.lines).0.iter().any(is_cut) {
            return;
        }
        let log = ComposeLog::of_trial(&serial.lines, project.names.len());
        for (n, name) in project.names.iter().enumerate() {
            let Some(at_ns) = log.cut_at_ns(n) else {
                continue;
            };
            let first = Cuts {
                trials: 0,
                seed,
                at_ns,
                lost: 0,
                lost_seed: seed,
            };
            let entry = self.cuts.entry(n).or_insert((name.clone(), first));
            entry.1.trials += 1;
            if log.services[n].lost_report {
                if entry.1.lost == 0 {
                    entry.1.lost_seed = seed;
                }
                entry.1.lost += 1;
            }
        }
    }

    /// Said beside the result, so that nobody takes what is left of a log for all of it.
    pub(crate) fn warning(&self) -> Option<String> {
        if self.cuts.is_empty() {
            return None;
        }
        let more = self.cuts.len().saturating_sub(MOST_NAMED);
        let mut whose: Vec<String> = self
            .cuts
            .values()
            .take(MOST_NAMED)
            .map(|(name, c)| {
                let lost = match c.lost {
                    0 => String::new(),
                    n => format!(
                        ", and reports of it were lost too in {n} (first seed {})",
                        c.lost_seed
                    ),
                };
                format!(
                    "{name} in {} of {} (first seed {}, from {} of the test on){lost}",
                    c.trials,
                    self.answered,
                    c.seed,
                    seconds(c.at_ns)
                )
            })
            .collect();
        if more > 0 {
            whose.push(format!("and {more} more, which the trials' pages name"));
        }
        Some(format!(
            "Logs of services were cut in trials that have an answer, because they were longer than what is kept: {}. Of what came after, only violations and properties were kept, as far as they fitted. The services' ends were seen as always, but not what a service printed of a crash that it lived through. To see the rest, make the service print less.",
            whose.join("; ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose_judge::tests::shop;
    use crate::runlog::LogEnd;
    use crate::serial::parse;

    fn add(tally: &mut CutTally, seed: u64, body: &str) {
        let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{body}");
        let serial = parse(text.as_bytes(), false);
        let judged = shop().judge_log(&serial, false, LogEnd::Unchecked, 30, seed);
        tally.add(seed, &judged.unwrap(), &shop(), &serial);
    }

    #[test]
    fn it_says_whose_log_was_cut_in_how_many_trials_and_from_when() {
        let mut tally = CutTally::default();
        add(&mut tally, 6, "HS_EXIT 0 0\n");
        // A program that prints the supervisor's words, and trials without an answer, are not counted.
        add(&mut tally, 7, "O1 HS_CUT 1 9\nHS_EXIT 0 0\n");
        add(&mut tally, 8, "HS_CUT 2 9\nHS_EXIT 0 0\n");
        add(&mut tally, 9, "HS_CUT 1\nHS_EXIT 0 0\n");
        assert_eq!(tally.warning(), None);
        add(&mut tally, 10, "HS_CUT 1 4807000005\nHS_EXIT 0 0\n");
        add(
            &mut tally,
            11,
            "HS_CUT 0 1000005\nHS_CUT 1 5\nHS_EXIT 3 0\n",
        );
        let said = tally.warning().unwrap();
        for part in [
            "db in 1 of 4 (first seed 11, from 0.001 s of the test on)",
            "web in 2 of 4 (first seed 10, from 4.807 s of the test on)",
        ] {
            assert!(said.contains(part), "{said}");
        }
    }

    #[test]
    fn it_says_when_reports_were_lost_too() {
        let mut tally = CutTally::default();
        add(&mut tally, 3, "HS_CUT 1 1000005\nHS_EXIT 3 0\n");
        assert!(!tally.warning().unwrap().contains("lost"));
        add(&mut tally, 4, "HS_CUT 1 5\nHS_LOST 1\nHS_EXIT 3 0\n");
        add(&mut tally, 5, "HS_CUT 1 5\nHS_LOST 1\nHS_EXIT 3 0\n");
        let said = tally.warning().unwrap();
        let part = "web in 3 of 3 (first seed 3, from 0.001 s of the test on), and reports of it were lost too in 2 (first seed 4)";
        assert!(said.contains(part), "{said}");
    }

    #[test]
    fn a_warning_about_many_services_stays_short() {
        let cuts = Cuts {
            trials: 1,
            seed: u64::MAX,
            at_ns: 1,
            lost: 1,
            lost_seed: u64::MAX,
        };
        let name = |n: usize| (n, (format!("{n}{}", "x".repeat(126)), cuts));
        let tally = CutTally {
            answered: 1,
            cuts: (0..31).map(name).collect(),
        };
        let said = tally.warning().unwrap();
        assert!(said.contains("; and 27 more, which the trials' pages name"));
        assert!(said.chars().count() < 2000, "{}", said.chars().count());
    }
}
