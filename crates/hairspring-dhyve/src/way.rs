//! The way to the moment that the seed of a branch started from, as a finding's bundle records it, and how it is read back.
use hairspring_core::bundle::Bundle;
use hairspring_engine::branch::{BranchReceipt, BranchRequest, BranchStep, PointAt};
use hairspring_engine::trial_log::TrialReport;

const BRANCH_OF: &str = "branch_of";
/// The stops with the counts that were reached, for a person and to hold a replay against: `102@5000,201@4001`.
const STEPS: &str = "branch_steps";
/// The stops as they were asked for, with what each trial had stored: JSON of a list of [`BranchStep`].
const WAY: &str = "branch_way";
/// Whether the machine's devices were in the same state at the end when the trial went on from the save at the last moment: [`SAME`] or
/// [`OTHER`].
const DEVICES: &str = "branch_devices";
const SAME: &str = "same";
const OTHER: &str = "differ";
/// The branch count of the save that the first trial started from.
pub(crate) const SAVE_COUNT: &str = "checkpoint_branch_count";
const OLDER: &str = "the finding is of a seed that ran from a chosen moment of an earlier trial, and its bundle is from an older version, which did not record how to get to that moment; nothing was run. Please run the branch again with this version and use the bundle of the new finding";

/// How to get to the start of a finding's seed again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WayBack {
    pub request: BranchRequest,
    /// The count that each stop was made at, in branches after the save it started from.
    pub counts: Vec<u64>,
    /// The bundle says that the devices were not in the same state in the check of the finding's own branch. One that does not say it
    /// counts as one in which they were.
    pub had_other_devices: bool,
}

impl WayBack {
    /// The seeds that ran to the point, first to last.
    pub(crate) fn seeds(&self) -> impl Iterator<Item = u64> + '_ {
        self.request.steps.iter().map(|s| s.seed)
    }

    /// The stops in short, as the bundle has them.
    pub(crate) fn text(&self) -> String {
        text_of(self.seeds().zip(self.counts.iter().copied()))
    }
}

fn text_of(steps: impl Iterator<Item = (u64, u64)>) -> String {
    let steps = steps.map(|(seed, count)| format!("{seed}@{count}"));
    steps.collect::<Vec<_>>().join(",")
}

/// What a finding of a branch says of where its seed started.
pub(crate) fn params(
    request: &BranchRequest,
    receipt: &BranchReceipt,
) -> Vec<(&'static str, String)> {
    let steps = receipt.steps.iter().map(|s| (s.seed, s.branches));
    let mut params = vec![
        (BRANCH_OF, format!("{}/{}", receipt.run_id, receipt.trial)),
        (STEPS, text_of(steps)),
        (
            DEVICES,
            if receipt.same_devices { SAME } else { OTHER }.to_string(),
        ),
    ];
    // Plain data: it always has a JSON text. Without one the bundle would be refused as an older one.
    params.extend(serde_json::to_string(&request.steps).ok().map(|w| (WAY, w)));
    params
}

/// The way that `bundle` records; `None` when its seed started where every seed does. An error says why the finding can't be run again.
pub(crate) fn of(bundle: &Bundle) -> Result<Option<WayBack>, String> {
    let get = |name: &str| bundle.params.get(name).map(String::as_str);
    if [BRANCH_OF, STEPS, WAY, DEVICES]
        .iter()
        .all(|n| get(n).is_none())
    {
        return Ok(None);
    }
    if get(BRANCH_OF).is_some() && get(WAY).is_none() {
        return Err(OLDER.to_string());
    }
    read(&get, bundle.seed).map(Some).map_err(|what| {
        format!("the bundle is damaged: {what}, so the moment that its seed started from is not known; nothing was run")
    })
}

fn read<'a>(get: &impl Fn(&str) -> Option<&'a str>, seed: u64) -> Result<WayBack, String> {
    let need = |name: &str| get(name).ok_or(format!("`{name}` is not there"));
    let bad = |name: &str| format!("`{name}` cannot be read");
    let (run_id, trial) = need(BRANCH_OF)?
        .rsplit_once('/')
        .ok_or_else(|| bad(BRANCH_OF))?;
    let steps: Vec<BranchStep> = serde_json::from_str(need(WAY)?).map_err(|_| bad(WAY))?;
    let counts = need(STEPS)?.split(',').map(|step| {
        let (_, count) = step.split_once('@')?;
        count.parse().ok()
    });
    let counts: Vec<u64> = counts.collect::<Option<_>>().ok_or_else(|| bad(STEPS))?;
    let number = |name: &str| need(name)?.parse().map_err(|_| bad(name));
    let way = WayBack {
        request: BranchRequest {
            run_id: run_id.to_string(),
            trial: trial.parse().map_err(|_| bad(BRANCH_OF))?,
            run_seed: number(crate::ending::PREPARE_SEED)?,
            input_id: need("input_id")?.to_string(),
            save_count: number(SAVE_COUNT)?,
            steps,
            check_only: false,
            ask: None,
        },
        counts,
        had_other_devices: match get(DEVICES) {
            None | Some(SAME) => false,
            Some(OTHER) => true,
            Some(_) => return Err(bad(DEVICES)),
        },
    };
    way.request.check(seed, 1)?;
    // A stored reason is one short line, and it is shown to the user.
    let as_stored =
        |s: &BranchStep| TrialReport::without_events(0, s.seed, s.verdict, &s.reason, 0);
    if way
        .request
        .steps
        .iter()
        .any(|s| as_stored(s).reason != s.reason)
    {
        return Err(bad(WAY));
    }
    let is_same = |(step, count): (&BranchStep, &u64)| match step.at {
        PointAt::Branches(asked) => asked == *count,
        PointAt::AfterLine { .. } => *count > 0,
    };
    let agree = way.request.steps.len() == way.counts.len()
        && way.request.steps.iter().zip(&way.counts).all(is_same)
        && Some(way.text().as_str()) == get(STEPS);
    match agree {
        true => Ok(way),
        false => Err(format!("`{STEPS}` and `{WAY}` do not say the same")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::branch::ReachedStep;
    use hairspring_engine::trial_log::ReportedVerdict;

    fn step(seed: u64, at: PointAt, reason: &str) -> BranchStep {
        BranchStep {
            seed,
            at,
            verdict: ReportedVerdict::Pass,
            reason: reason.into(),
            behaviour: Some("b".repeat(64)),
        }
    }

    /// The bundle of seed 9, which went on from two steps, the first of which has `reason`.
    fn bundle(reason: &str) -> (Bundle, BranchRequest) {
        let line = PointAt::AfterLine {
            text: "a = \"b\", 100%".into(),
            occurrence: 2,
        };
        let request = BranchRequest {
            run_id: "run_a".into(),
            trial: 3,
            run_seed: 5,
            input_id: "a".repeat(64),
            save_count: 77,
            steps: vec![
                step(u64::MAX, line, reason),
                step(8, PointAt::Branches(40), ""),
            ],
            check_only: false,
            ask: None,
        };
        let stop = |seed, branches| ReachedStep {
            seed,
            branches,
            behaviour: "b".repeat(64),
        };
        let receipt = BranchReceipt {
            run_id: "run_a".into(),
            trial: 3,
            checked: true,
            same_devices: true,
            steps: vec![stop(u64::MAX, 12), stop(8, 40)],
            line: None,
        };
        let mut bundle = Bundle::new(9, "t", vec![])
            .with_param("prepare_seed", "5")
            .with_param("input_id", "a".repeat(64))
            .with_param(SAVE_COUNT, "77");
        for (name, value) in params(&request, &receipt) {
            bundle = bundle.with_param(name, value);
        }
        (bundle, request)
    }

    #[test]
    fn the_way_comes_back_from_the_text_of_a_bundle_as_it_was_asked_for() {
        let (written, request) = bundle("exit code 1");
        let read = Bundle::decode(&written.encode()).unwrap();
        let way = of(&read).unwrap().unwrap();
        assert_eq!(way.request, request);
        assert_eq!(way.counts, [12, 40]);
        assert!(!way.had_other_devices);
        assert_eq!(way.seeds().collect::<Vec<_>>(), [u64::MAX, 8]);
        assert_eq!(of(&Bundle::new(9, "t", vec![])), Ok(None));
    }

    #[test]
    fn what_a_bundle_says_of_the_devices_may_be_missing_but_not_be_something_else() {
        let (mut bundle, _) = bundle("");
        for (says, other) in [(Some(OTHER), true), (Some(SAME), false), (None, false)] {
            bundle.params.remove(DEVICES);
            if let Some(says) = says {
                bundle.params.insert(DEVICES.into(), says.into());
            }
            assert_eq!(of(&bundle).unwrap().unwrap().had_other_devices, other);
        }
        bundle.params.insert(DEVICES.into(), "yes".into());
        assert!(of(&bundle).unwrap_err().contains("damaged"));
    }

    #[test]
    fn a_reason_that_no_trial_stores_is_refused_and_not_shown() {
        for reason in ["two\nlines", "\u{1b}[2J", &"x".repeat(100_000)] {
            let text = of(&bundle(reason).0).unwrap_err();
            assert!(text.contains("damaged"), "{text}");
            assert!(text.len() < 300 && !text.contains('\u{1b}'));
        }
    }
}
