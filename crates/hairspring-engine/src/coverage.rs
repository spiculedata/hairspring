//! What a sweep says about the seeds it was asked to run: how many were asked for, how many ran, why it stopped and
//! where to go on. Without it a sweep that stopped at its wall-clock limit reads as a pass of the whole range.
use crate::trial_log::decimal;
use serde::{Deserialize, Serialize};

/// Why a sweep ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndedBecause {
    /// Every seed asked for ran.
    Complete,
    /// It reached its wall-clock or step limit, as the server counts it, before the last seed.
    TimeOrStepLimit,
    /// It stopped before the last seed without reaching a limit the server can verify (a cancel, a worker that
    /// predates sweeps, or a worker memory limit).
    EndedEarly,
    /// The run ended in an error or was cancelled.
    Aborted,
}

impl EndedBecause {
    pub fn as_str(self) -> &'static str {
        match self {
            EndedBecause::Complete => "complete",
            EndedBecause::TimeOrStepLimit => "time_or_step_limit",
            EndedBecause::EndedEarly => "ended_early",
            EndedBecause::Aborted => "aborted",
        }
    }
}

mod decimal_opt {
    use super::decimal;
    use serde::{de, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(n) => s.serialize_str(&n.to_string()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|t| decimal::parse(&t).map_err(de::Error::custom))
            .transpose()
    }
}

/// The seeds of a sweep: `seeds_requested` from `first_seed`, of which `seeds_run` ran. Seeds travel as decimal
/// strings, as everywhere else in an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedCoverage {
    pub seeds_requested: u64,
    pub seeds_run: u64,
    #[serde(with = "decimal")]
    pub first_seed: u64,
    /// The first seed that did not run, to go on from. `None` when every seed ran.
    #[serde(with = "decimal_opt")]
    pub next_seed: Option<u64>,
    pub ended_because: EndedBecause,
    /// True when the caller named the range (`--seeds`, or `--trials`), so that a sweep that did not finish it is
    /// inconclusive. Over HTTP and MCP, a sweep started with `max_trials` counts as named.
    #[serde(default)]
    pub range_named: bool,
}

impl SeedCoverage {
    /// The coverage of a sweep that asked for `requested` seeds from `first` and judged `run` of them. A sweep that
    /// judged every seed is complete whatever else was recorded.
    pub fn new(first: u64, requested: u64, run: u64, why: EndedBecause) -> SeedCoverage {
        let run = run.min(requested);
        let all = run == requested;
        SeedCoverage {
            seeds_requested: requested,
            seeds_run: run,
            first_seed: first,
            next_seed: (!all).then(|| first.wrapping_add(run)),
            ended_because: if all { EndedBecause::Complete } else { why },
            range_named: false,
        }
    }

    /// The coverage of a sweep whose `rows` trial rows include `cuts` seeds that the run's own budget cut short (see
    /// `ReportedVerdict::Cut`), the first of them at sequence number `first_cut`. A cut seed did not run. `next_seed` is
    /// the lowest seed that did not run, so with trials running side by side a seed after it may already have run and
    /// will run again if the sweep goes on from there.
    pub fn with_cuts(
        first: u64,
        requested: u64,
        rows: u64,
        cuts: u64,
        first_cut: Option<u64>,
        why: EndedBecause,
    ) -> SeedCoverage {
        let run = rows.saturating_sub(cuts);
        let base = SeedCoverage::new(first, requested, run, why);
        if base.is_complete() {
            return base;
        }
        let next_seq = first_cut.map_or(rows, |q| q.min(rows));
        // A cut seed means the run's own limit ended it, whatever else the run's state says.
        let why = if cuts > 0 {
            EndedBecause::TimeOrStepLimit
        } else {
            why
        };
        SeedCoverage {
            next_seed: Some(first.wrapping_add(next_seq)),
            ended_because: why,
            ..base
        }
    }

    /// Whether every seed asked for ran.
    pub fn is_complete(&self) -> bool {
        self.seeds_run >= self.seeds_requested
    }

    /// The one plain line for people, or `None` when every seed ran. Says what ran, why it stopped, what did not run,
    /// that the result is not one for the range asked for, and how to go on.
    pub fn line(&self) -> Option<String> {
        let next = self.next_seed?;
        let end = u128::from(self.first_seed) + u128::from(self.seeds_requested);
        let ran_to = u128::from(self.first_seed) + u128::from(self.seeds_run);
        // The seeds that ran are one run of seeds from the first only when the lowest seed not run comes right after
        // them; a cut seed with later seeds that did run leaves a hole, and no range is named for a hole.
        let whole = u128::from(next) == ran_to;
        let why = match self.ended_because {
            EndedBecause::Complete => "it ran every seed",
            EndedBecause::TimeOrStepLimit => "it reached its step or wall-clock limit",
            EndedBecause::EndedEarly => "it stopped without reaching a limit the server can verify",
            EndedBecause::Aborted => "it ended in an error or was cancelled",
        };
        Some(match whole {
            true => format!(
                "{} of {} seeds ran ({}..{ran_to}) because {why}; seeds {next}..{end} were not run, so this is not a result for the seeds {}..{end} (go on with --seeds {next}..{end})",
                self.seeds_run, self.seeds_requested, self.first_seed, self.first_seed
            ),
            false => format!(
                "{} of {} seeds ran because {why}; the lowest seed that did not run is {next}, so this is not a result for the seeds {}..{end} (go on with --seeds {next}..{end}; seeds after {next} that already ran will run again)",
                self.seeds_run, self.seeds_requested, self.first_seed
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_that_ran_every_seed_is_complete_whatever_reason_was_recorded() {
        let c = SeedCoverage::new(5, 10, 10, EndedBecause::EndedEarly);
        assert!(c.is_complete());
        assert_eq!(
            (c.next_seed, c.ended_because),
            (None, EndedBecause::Complete)
        );
        assert_eq!(c.line(), None);
    }

    #[test]
    fn a_short_sweep_goes_on_from_the_first_seed_it_did_not_run() {
        let c = SeedCoverage::new(51, 500, 121, EndedBecause::TimeOrStepLimit);
        assert_eq!(c.next_seed, Some(172));
        let line = c.line().unwrap();
        assert!(line.contains("121 of 500 seeds ran (51..172)"), "{line}");
        assert!(line.contains("seeds 172..551 were not run"), "{line}");
        assert!(line.contains("--seeds 172..551"), "{line}");
    }

    #[test]
    fn a_cut_seed_did_not_run_and_is_where_to_go_on_even_when_later_seeds_ran() {
        // Seeds 1..5 asked for; rows for all four of 1..5 exist, seeds 3 and 4 were cut, seed 5 ended by itself.
        let c = SeedCoverage::with_cuts(1, 5, 5, 2, Some(2), EndedBecause::Complete);
        assert_eq!((c.seeds_run, c.next_seed), (3, Some(3)));
        assert_eq!(c.ended_because, EndedBecause::TimeOrStepLimit);
        assert!(!c.is_complete());
    }

    #[test]
    fn with_no_cut_the_next_seed_follows_the_last_row() {
        let c = SeedCoverage::with_cuts(10, 20, 5, 0, None, EndedBecause::EndedEarly);
        assert_eq!((c.seeds_run, c.next_seed), (5, Some(15)));
        assert_eq!(c.ended_because, EndedBecause::EndedEarly);
    }

    #[test]
    fn more_seeds_run_than_asked_for_counts_as_all_of_them() {
        assert_eq!(
            SeedCoverage::new(1, 3, 9, EndedBecause::Aborted).seeds_run,
            3
        );
    }

    #[test]
    fn seeds_travel_as_strings_and_read_back() {
        let c = SeedCoverage::new(u64::MAX - 5, 3, 1, EndedBecause::Aborted);
        let json = serde_json::to_string(&c).unwrap();
        assert!(
            json.contains(r#""first_seed":"18446744073709551610""#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<SeedCoverage>(&json).unwrap(), c);
    }
}
