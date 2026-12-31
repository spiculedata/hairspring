//! How a trial ended, as a finding's bundle records it and as a replay is compared with it.
use crate::final_state::FinalState;
use crate::judge::Judged;
use crate::trial::TrialRun;
use crate::trial_record::output_sha256;
use hairspring_core::bundle::Bundle;
use hairspring_core::point::encoding::sha256_hex;
use hairspring_engine::verdict::Verdict;

pub(crate) const PREPARE_SEED: &str = "prepare_seed";
pub(crate) const TRIAL_TIMEOUT: &str = "trial_timeout_secs";
const KIND: &str = "failure_kind";
const TEXT: &str = "failure_sha256";
const EXIT_CODE: &str = "exit_code";
const SIGNAL: &str = "signal";
const REGS: &str = "final_regs";
const MEM: &str = "final_mem";
const DEVICES: &str = "final_devices";
const BRANCHES: &str = "final_branches";
const OUTPUT: &str = "output_sha256";

/// What is compared of two ends of one seed. The devices are not among it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EndState {
    pub regs: String,
    pub mem: String,
    pub branches: String,
    pub output: String,
}

impl EndState {
    /// The names of what differs, for a person.
    pub(crate) fn differs(&self, other: &EndState) -> Vec<&'static str> {
        [
            ("registers", self.regs != other.regs),
            ("memory", self.mem != other.mem),
            ("branches", self.branches != other.branches),
            ("output", self.output != other.output),
        ]
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect()
    }
}

/// The end of one judged trial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ending {
    /// `violation` or `deadlock`; `None` when the seed did not fail.
    kind: Option<&'static str>,
    text_sha256: String,
    exit_code: Option<i32>,
    signal: Option<i32>,
    /// `None` when the VM's log did not end with its final state, or there was no console.
    pub state: Option<EndState>,
    pub devices: Option<String>,
}

impl Ending {
    /// `None` for a trial that was not judged a pass or a failure: it has no end to compare.
    pub(crate) fn of(judged: &Judged, trial: &TrialRun, framed: bool) -> Option<Ending> {
        let (kind, text) = match &judged.verdict {
            Verdict::Pass => (None, ""),
            Verdict::Violation(text) => (Some("violation"), text.as_str()),
            Verdict::Deadlock(text) => (Some("deadlock"), text.as_str()),
            Verdict::Hang(_) | Verdict::Inconclusive(_) | Verdict::Infra(_) => return None,
        };
        let output = trial.serial.as_ref().map(|s| output_sha256(s, framed));
        Some(Ending {
            kind,
            text_sha256: sha256_hex(text.as_bytes()),
            exit_code: judged.exit_code,
            signal: judged.signal,
            state: trial
                .final_state
                .as_ref()
                .zip(output)
                .map(|(state, output)| end_state(state, output)),
            devices: trial.final_state.as_ref().map(|s| s.devices.clone()),
        })
    }

    pub(crate) fn failed(&self) -> bool {
        self.kind.is_some()
    }

    /// The fields a finding's bundle holds. None is a part of the input id.
    pub(crate) fn params(&self) -> Vec<(&'static str, String)> {
        let mut params = vec![
            (KIND, self.kind.unwrap_or("pass").to_string()),
            (TEXT, self.text_sha256.clone()),
        ];
        params.extend(self.exit_code.map(|n| (EXIT_CODE, n.to_string())));
        params.extend(self.signal.map(|n| (SIGNAL, n.to_string())));
        if let Some(state) = &self.state {
            params.extend([
                (REGS, state.regs.clone()),
                (MEM, state.mem.clone()),
                (BRANCHES, state.branches.clone()),
                (OUTPUT, state.output.clone()),
            ]);
        }
        params.extend(self.devices.clone().map(|d| (DEVICES, d)));
        params
    }
}

fn end_state(state: &FinalState, output: String) -> EndState {
    EndState {
        regs: state.regs.clone(),
        mem: state.mem.clone(),
        branches: state.branches.to_string(),
        output,
    }
}

/// What a bundle says of the end of the run it records.
#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    kind: Option<String>,
    text_sha256: Option<String>,
    exit_code: Option<String>,
    signal: Option<String>,
    pub state: Option<EndState>,
    pub devices: Option<String>,
}

impl Recorded {
    pub(crate) fn of(bundle: &Bundle) -> Recorded {
        let get = |name: &str| bundle.params.get(name).cloned();
        let state = match (get(REGS), get(MEM), get(BRANCHES), get(OUTPUT)) {
            (Some(regs), Some(mem), Some(branches), Some(output)) => Some(EndState {
                regs,
                mem,
                branches,
                output,
            }),
            _ => None,
        };
        Recorded {
            kind: get(KIND),
            text_sha256: get(TEXT),
            exit_code: get(EXIT_CODE),
            signal: get(SIGNAL),
            state,
            devices: get(DEVICES),
        }
    }

    /// Whether the bundle holds how the failure ended. One made before bundles of this backend could be replayed does not.
    pub(crate) fn says_how_it_ended(&self) -> bool {
        self.kind.is_some() && self.text_sha256.is_some()
    }

    /// Why `ending` is not the recorded failure, or `None` when it is. What the bundle does not hold is not compared.
    pub(crate) fn mismatch(&self, ending: &Ending) -> Option<&'static str> {
        let Some(kind) = ending.kind else {
            return Some("the seed did not fail");
        };
        if !self.says_how_it_ended() {
            return None;
        }
        if self.kind.as_deref() != Some(kind) {
            return Some(
                "the seed failed in another way: the kind of failure is not the recorded one",
            );
        }
        if self.text_sha256.as_ref() != Some(&ending.text_sha256) {
            return Some(
                "the seed failed in another way: the text of the failure is not the recorded one",
            );
        }
        let number = |n: Option<i32>| n.map(|n| n.to_string());
        if self.exit_code != number(ending.exit_code) || self.signal != number(ending.signal) {
            return Some(
                "the seed failed in another way: the program's exit status is not the recorded one",
            );
        }
        None
    }
}
