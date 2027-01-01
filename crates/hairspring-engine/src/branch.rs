//! Running from a chosen moment of a finished trial (experimental): what is asked for, and what the backend says it checked.
//!
//! A branch run repeats one trial of an earlier run up to a point, checks on the way that it is the same trial again, saves
//! the machine there and runs other seeds from that save. The request carries what the earlier run stored, so that the
//! backend can refuse when the repeated trial is another one. The receipt says what was repeated and checked; a server
//! accepts no result of a branch run without it.
use crate::trial_log::ReportedVerdict;
use serde::{Deserialize, Serialize};

/// The most stops on the way to a point: a branch of a run, and a branch of a branch.
pub const MAX_BRANCH_LEVELS: usize = 2;
/// The most seeds one branch run tries.
pub const MAX_BRANCH_SEEDS: u64 = 1000;
/// The most branch runs one run may have, over all of its points.
pub const MAX_BRANCH_RUNS: u32 = 1000;
/// The longest text a point may be named by, in characters.
pub const MAX_POINT_LINE_CHARS: usize = 200;
const NO_BEHAVIOUR: &str = "the trial has no record of its output and its state at the end, so its repeat could not be compared with it: the run is of an older version, or the trial did not come to an end of its own, or it printed more than is read. Run it again, and branch from a trial of the new run";
const SHORT_ID_CHARS: usize = 12;
const FULL_ID_CHARS: usize = 64;

/// Where in the trial the point is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointAt {
    /// This many branches after the save the trial started from.
    Branches(u64),
    /// Right after the program printed the line that is the `occurrence`th (from 1) to hold `text`.
    AfterLine { text: String, occurrence: u32 },
}

impl std::fmt::Display for PointAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PointAt::Branches(n) => write!(f, "{n} branches after the save"),
            PointAt::AfterLine { text, occurrence } => {
                write!(f, "after output line {occurrence} that holds `{text}`")
            }
        }
    }
}

/// One stop on the way: the trial's seed, where it is stopped, and how the trial ended when it ran to its end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchStep {
    #[serde(with = "crate::trial_log::decimal")]
    pub seed: u64,
    pub at: PointAt,
    pub verdict: ReportedVerdict,
    pub reason: String,
    /// What the trial stored of its behaviour ([`TrialReport::behaviour_hash`](crate::trial_log::TrialReport)). A trial
    /// without it cannot be branched from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behaviour: Option<String>,
}

/// What a branch run is asked to do before its own seeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRequest {
    /// The run and the trial that are branched from, for the record.
    pub run_id: String,
    pub trial: u64,
    /// The seed the first run was started with, which its machine was made ready under.
    #[serde(with = "crate::trial_log::decimal")]
    pub run_seed: u64,
    /// The input id the first run stated, whole or its first twelve digits.
    pub input_id: String,
    /// The branch count of the save the first run's trials started from. A point is counted from it, so from a save at
    /// another count the same number is another moment.
    pub save_count: u64,
    /// The stops, first to last. The last is the new point; one before it is the point the trial's own run started from.
    pub steps: Vec<BranchStep>,
    /// Only repeat the trial and list its output lines with their counts: nothing is saved and no seed is run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_only: bool,
    /// Do this once from the point instead of running seeds. It is never sent anywhere: only a caller that runs the engine itself can
    /// ask for it.
    #[serde(skip)]
    pub ask: Option<crate::ask::Ask>,
}

/// Whether `text` is an input id, whole or short.
pub fn is_input_id(text: &str) -> bool {
    matches!(text.len(), SHORT_ID_CHARS | FULL_ID_CHARS)
        && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `stated` (whole or short) can be the id `full`.
pub fn same_input(stated: &str, full: &str) -> bool {
    is_input_id(stated) && full.starts_with(stated)
}

impl BranchRequest {
    /// Checks everything that can be checked without the target. The message says what to change.
    pub fn check(&self, first_seed: u64, seeds: u64) -> Result<(), String> {
        if !is_input_id(&self.input_id) {
            return Err("the run to branch from has no usable input id".into());
        }
        if self.steps.is_empty() {
            return Err("a branch needs a point".into());
        }
        if self.steps.len() > MAX_BRANCH_LEVELS {
            return Err(format!(
                "a branch can be at most {MAX_BRANCH_LEVELS} levels deep"
            ));
        }
        for step in &self.steps {
            check_point(&step.at)?;
            if !matches!(
                step.verdict,
                ReportedVerdict::Pass | ReportedVerdict::Violation | ReportedVerdict::Inconclusive
            ) {
                return Err("a trial with no usable result cannot be branched from, because there is nothing to compare its repeat with".into());
            }
            if step.behaviour.is_none() {
                return Err(NO_BEHAVIOUR.into());
            }
        }
        if let Some(ask) = &self.ask {
            return ask.check();
        }
        if self.check_only {
            return Ok(());
        }
        if !(1..=MAX_BRANCH_SEEDS).contains(&seeds) {
            return Err(format!("a branch runs from 1 to {MAX_BRANCH_SEEDS} seeds"));
        }
        let parent = self.steps.last().map_or(0, |s| s.seed);
        if parent.wrapping_sub(first_seed) < seeds {
            return Err(format!(
                "the seeds of a branch must not include {parent}, the seed of the trial it starts from: that seed only repeats the trial"
            ));
        }
        Ok(())
    }
}

fn check_point(at: &PointAt) -> Result<(), String> {
    match at {
        PointAt::Branches(0) => Err("the point must be after the save (1 or more branches)".into()),
        PointAt::Branches(_) => Ok(()),
        PointAt::AfterLine { occurrence: 0, .. } => {
            Err("the occurrence of a line counts from 1".into())
        }
        PointAt::AfterLine { text, .. }
            if text.trim().is_empty()
                || text.chars().count() > MAX_POINT_LINE_CHARS
                || text.chars().any(char::is_control) =>
        {
            Err(format!(
                "the text of an output line must be 1 to {MAX_POINT_LINE_CHARS} characters on one line"
            ))
        }
        PointAt::AfterLine { .. } => Ok(()),
    }
}

/// One stop that was made: the seed that ran to it and the count, in branches after the save it started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachedStep {
    #[serde(with = "crate::trial_log::decimal")]
    pub seed: u64,
    pub branches: u64,
    /// The record of the trial's repeat, which must be the one the trial stored ([`BranchStep::behaviour`]).
    pub behaviour: String,
}

/// One line the repeated trial printed, and the count right after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointLine {
    pub branches: u64,
    pub text: String,
}

/// What a branch run did before its own seeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchReceipt {
    pub run_id: String,
    pub trial: u64,
    /// The trial of every step ran to its end again with the stored result, output, branch count, registers and memory; its save was made at the count; and the
    /// trial went on from that save, with the same seed, to the same output, branch count, registers and memory.
    pub checked: bool,
    /// Whether the machine's devices were in the same state at the end too. Said and not required.
    pub same_devices: bool,
    pub steps: Vec<ReachedStep>,
    /// The output line right before the point, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
}

/// What a run of a target with `branch_points` says of the save its seeds started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPoint {
    /// The whole input id.
    pub input_id: String,
    /// The branch count of the first save, from power-on.
    pub save_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchReceipt>,
    /// Only for `check_only`: the lines of the repeated trial.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<PointLine>,
    /// Only for [`BranchRequest::ask`]: what came back. Never sent or stored.
    #[serde(skip)]
    pub answer: Option<crate::ask::Answer>,
}

impl SavedPoint {
    /// Whether this is the receipt of `request`, with every check passed.
    pub fn answers(&self, request: &BranchRequest) -> bool {
        let Some(done) = &self.branch else {
            return false;
        };
        let steps_agree = done.steps.len() == request.steps.len()
            && done.steps.iter().zip(&request.steps).all(|(d, r)| {
                d.seed == r.seed
                    && d.branches > 0
                    && Some(&d.behaviour) == r.behaviour.as_ref()
                    && match &r.at {
                        PointAt::Branches(n) => *n == d.branches,
                        PointAt::AfterLine { .. } => true,
                    }
            });
        done.checked
            && steps_agree
            && done.run_id == request.run_id
            && done.trial == request.trial
            && self.save_count == request.save_count
            && self.input_id.len() == FULL_ID_CHARS
            && same_input(&request.input_id, &self.input_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(seed: u64, at: PointAt) -> BranchStep {
        BranchStep {
            seed,
            at,
            verdict: ReportedVerdict::Pass,
            reason: String::new(),
            behaviour: Some("ab".into()),
        }
    }

    fn request() -> BranchRequest {
        BranchRequest {
            run_id: "run_a".into(),
            trial: 7,
            run_seed: 1,
            input_id: "0123456789ab".into(),
            save_count: 395_000,
            steps: vec![step(8, PointAt::Branches(500))],
            check_only: false,
            ask: None,
        }
    }

    fn receipt() -> SavedPoint {
        SavedPoint {
            input_id: format!("0123456789ab{}", "0".repeat(52)),
            save_count: 395_000,
            branch: Some(BranchReceipt {
                run_id: "run_a".into(),
                trial: 7,
                checked: true,
                same_devices: false,
                steps: vec![ReachedStep {
                    seed: 8,
                    branches: 500,
                    behaviour: "ab".into(),
                }],
                line: None,
            }),
            lines: vec![],
            answer: None,
        }
    }

    #[test]
    fn a_request_is_checked_before_anything_runs() {
        assert_eq!(request().check(100, 10), Ok(()));
        let refuse = |change: &dyn Fn(&mut BranchRequest), part: &str| {
            let mut r = request();
            change(&mut r);
            let text = r.check(100, 10).unwrap_err();
            assert!(text.contains(part), "{text}");
        };
        refuse(&|r| r.input_id = "0123".into(), "input id");
        refuse(&|r| r.steps.clear(), "needs a point");
        refuse(&|r| r.steps = vec![r.steps[0].clone(); 3], "2 levels");
        refuse(&|r| r.steps[0].at = PointAt::Branches(0), "after the save");
        refuse(
            &|r| r.steps[0].verdict = ReportedVerdict::Infra,
            "no usable",
        );
        refuse(&|r| r.steps[0].behaviour = None, "Run it again");
        for (text, occurrence, part) in [
            ("x", 0, "from 1"),
            (" ", 1, "1 to 200"),
            ("a\nb", 1, "one line"),
        ] {
            let at = PointAt::AfterLine {
                text: text.into(),
                occurrence,
            };
            refuse(&|r| r.steps[0].at = at.clone(), part);
        }
    }

    #[test]
    fn the_seeds_of_a_branch_leave_out_the_seed_it_starts_from() {
        let r = request();
        assert!(r.check(1, 7).is_ok());
        assert!(r.check(1, 8).unwrap_err().contains("must not include 8"));
        assert!(r.check(8, 1).is_err());
        assert!(r.check(9, 1000).is_ok());
        assert!(r.check(9, 1001).is_err() && r.check(9, 0).is_err());
        assert!(r.check(u64::MAX - 1, 20).is_err(), "a range that wraps");
    }

    #[test]
    fn a_receipt_answers_only_the_request_it_was_made_for() {
        assert!(receipt().answers(&request()));
        let no = |change: &dyn Fn(&mut SavedPoint)| {
            let mut r = receipt();
            change(&mut r);
            assert!(!r.answers(&request()), "{r:?}");
        };
        no(&|r| r.branch = None);
        no(&|r| r.branch.as_mut().unwrap().checked = false);
        no(&|r| r.branch.as_mut().unwrap().trial = 8);
        no(&|r| r.branch.as_mut().unwrap().run_id = "run_b".into());
        no(&|r| r.branch.as_mut().unwrap().steps[0].branches = 501);
        no(&|r| r.branch.as_mut().unwrap().steps[0].seed = 9);
        no(&|r| r.branch.as_mut().unwrap().steps[0].behaviour = "ac".into());
        no(&|r| r.branch.as_mut().unwrap().steps.clear());
        no(&|r| r.input_id = "0123456789ab".into());
        no(&|r| r.input_id = "f".repeat(64));
        no(&|r| r.save_count += 1);
    }

    #[test]
    fn a_command_and_its_answer_are_never_sent_anywhere() {
        let mut asked = request();
        asked.ask = Some(crate::ask::Ask {
            what: crate::ask::What::Run(vec!["secret".into()]),
            service: None,
            time_ms: 1,
            limit: 1,
        });
        // The seeds do not matter: none is run.
        assert_eq!(asked.check(8, 1), Ok(()));
        let text = serde_json::to_string(&asked).unwrap();
        assert_eq!(text, serde_json::to_string(&request()).unwrap());
        let smuggled = text.replacen(
            '{',
            "{\"ask\":{\"what\":{\"Run\":[\"a\"]},\"time_ms\":1,\"limit\":1},",
            1,
        );
        let read: BranchRequest = serde_json::from_str(&smuggled).unwrap();
        assert_eq!(read.ask, None);
        asked.ask.as_mut().unwrap().limit = 0;
        assert!(asked.check(100, 10).unwrap_err().contains("size limit"));
        let mut answered = receipt();
        answered.answer = Some(crate::ask::Answer {
            end: crate::ask::End::NotDone {
                step: "exec".into(),
                errno: 2,
            },
            lines: vec![],
            file: vec![],
        });
        assert_eq!(
            serde_json::to_string(&answered).unwrap(),
            serde_json::to_string(&receipt()).unwrap()
        );
    }

    #[test]
    fn a_request_survives_json_with_large_seeds() {
        let mut r = request();
        r.steps[0].seed = u64::MAX;
        r.steps[0].at = PointAt::AfterLine {
            text: "ready".into(),
            occurrence: 2,
        };
        let text = serde_json::to_string(&r).unwrap();
        assert!(!text.contains("check_only"), "{text}");
        assert_eq!(serde_json::from_str::<BranchRequest>(&text).unwrap(), r);
    }
}
