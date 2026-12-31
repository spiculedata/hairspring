//! What a run says when the program never took the seed in ready mode. A program that is saved once it is ready has to open and
//! read `/dev/hs/seed` after it says `ready`; one that does not runs every trial the same way, whatever the seed is, and a pass
//! from it says little about seeds. The launcher says at the end of each trial whether a process had the pipe open when the
//! seed was offered (`HS_SEED_READ 1`) or not (`0`); the line is a hint, because a program can write to the console itself.
use crate::judge::Judged;
use crate::serial::Serial;
use crate::user_judge::seed_read;
use hairspring_engine::verdict::Verdict;

/// How many trials of a run were counted, and how many of them never handed the seed over.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeedTally {
    counted: u64,
    never: u64,
}

impl SeedTally {
    /// Counts one judged trial of a target in ready mode. A pass, or a finding, that has an exit report is counted: it is
    /// "never handed over" when the line says `0` or is not there. A trial with no exit report (it hit a time or work limit, or
    /// memory) is not counted either way, and nor is one the host could not judge.
    pub(crate) fn add(&mut self, judged: &Judged, serial: Option<&Serial>) {
        let counts = matches!(
            judged.verdict,
            Verdict::Pass | Verdict::Violation(_) | Verdict::Deadlock(_)
        );
        let has_exit_report = judged.exit_code.is_some() || judged.signal.is_some();
        let Some(serial) = serial.filter(|_| counts && has_exit_report) else {
            return;
        };
        self.counted += 1;
        if seed_read(serial, true) != Some(true) {
            self.never += 1;
        }
    }

    /// The warning for the user, when some counted trial never handed the seed over.
    pub(crate) fn warning(&self) -> Option<String> {
        (self.never > 0).then(|| {
            format!(
                "In {} of {} trials the program never picked up its seed, so its own choices (input, test case) were the same in every one of them. The seed still steers the guest's random numbers and thread switching, but a pass from these trials says little. The program must open and read /dev/hs/seed after it has said `ready`.",
                self.never, self.counted
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(seed_line: Option<&str>) -> Serial {
        let mut text = String::from("HS_RUNNER 1 rc=0\nHS_JOB 1 rc=0\nO hello\n");
        if let Some(line) = seed_line {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str("HS_EXIT 0 0\n");
        crate::serial::parse(text.as_bytes(), false)
    }

    fn judged(verdict: Verdict, exit: bool) -> Judged {
        Judged {
            verdict,
            exit_code: exit.then_some(0),
            signal: None,
            started: true,
        }
    }

    fn tally_of(trials: &[(Verdict, bool, Option<&str>)]) -> SeedTally {
        let mut tally = SeedTally::default();
        for (verdict, exit, line) in trials {
            tally.add(&judged(verdict.clone(), *exit), Some(&log(*line)));
        }
        tally
    }

    #[test]
    fn a_pass_and_a_finding_with_zero_or_no_line_are_never_handed_over() {
        let t = tally_of(&[
            (Verdict::Pass, true, Some("HS_SEED_READ 0")),
            (Verdict::Pass, true, None),
            (Verdict::Violation("v".into()), true, Some("HS_SEED_READ 0")),
            (Verdict::Deadlock("d".into()), true, None),
            (Verdict::Pass, true, Some("HS_SEED_READ 1")),
        ]);
        assert_eq!((t.counted, t.never), (5, 4));
    }

    #[test]
    fn a_trial_that_handed_the_seed_over_is_not_a_warning() {
        let t = tally_of(&[
            (Verdict::Pass, true, Some("HS_SEED_READ 1")),
            (Verdict::Violation("v".into()), true, Some("HS_SEED_READ 1")),
        ]);
        assert_eq!((t.counted, t.never), (2, 0));
        assert_eq!(t.warning(), None);
    }

    #[test]
    fn a_trial_with_no_exit_report_is_counted_neither_way() {
        let t = tally_of(&[
            (Verdict::Pass, false, None),
            (Verdict::Hang("h".into()), true, None),
            (Verdict::Inconclusive("i".into()), true, None),
            (Verdict::Infra("x".into()), true, None),
        ]);
        assert_eq!((t.counted, t.never), (0, 0));
        assert_eq!(t.warning(), None);
        let mut none = SeedTally::default();
        none.add(&judged(Verdict::Pass, true), None);
        assert_eq!(none, SeedTally::default());
    }

    #[test]
    fn a_signal_is_an_exit_report() {
        let mut t = SeedTally::default();
        let j = Judged {
            verdict: Verdict::Violation("v".into()),
            exit_code: None,
            signal: Some(11),
            started: true,
        };
        t.add(&j, Some(&log(None)));
        assert_eq!((t.counted, t.never), (1, 1));
    }

    #[test]
    fn the_warning_says_how_many_of_how_many_what_it_means_and_what_to_do() {
        let t = tally_of(&[
            (Verdict::Pass, true, None),
            (Verdict::Pass, true, Some("HS_SEED_READ 1")),
            (Verdict::Pass, true, None),
        ]);
        let text = t.warning().unwrap();
        assert!(text.starts_with("In 2 of 3 trials"), "{text}");
        assert!(text.contains("never picked up its seed"), "{text}");
        assert!(text.contains("were the same in every one"), "{text}");
        assert!(!text.contains("no effect"), "{text}");
        assert!(
            text.contains("open and read /dev/hs/seed after it has said `ready`"),
            "{text}"
        );
    }
}
