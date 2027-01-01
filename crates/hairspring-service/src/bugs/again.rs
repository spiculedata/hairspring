//! The command that runs a seed of a stored run again, for the command line and the web page alike.
use crate::types::JobPayload;
use hairspring_core::faults::Level;
use hairspring_engine::config::TargetSpec;
use hairspring_engine::fault_config::{FaultChoice, Faults};

const OTHER_FAULTS: &str =
    "No command is given for a seed: the target does not have this run's faults any more.";
const FROM_A_POINT: &str =
    "No command is given for a seed: this run went on from a point of another trial.";

/// What a run was asked for besides its seeds.
#[derive(Debug, Clone, Default)]
pub(super) struct RunAsked {
    /// The faults that the run's target had, from its table or from the command line.
    faults: Option<Faults>,
    without_faults: bool,
    from_a_point: bool,
}

impl RunAsked {
    /// A run whose request cannot be read is taken for a plain one.
    pub(super) fn read(config_json: &str) -> RunAsked {
        let payload = serde_json::from_str::<JobPayload>(config_json).ok();
        payload.map_or_else(RunAsked::default, |p| RunAsked {
            faults: p.faults,
            without_faults: p.without_faults,
            from_a_point: p.branch.is_some(),
        })
    }
}

/// How one seed of a run is run again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// With these options about faults, each with a space before it.
    With(String),
    /// The run was asked to leave the target's faults out; with these other options.
    WithoutFaults(String),
    /// No options give the run's faults, because the target's own are others by now.
    OtherFaults,
    /// The run went on from a point of another trial, which `hairspring test` does not do.
    FromAPoint,
}

impl Default for Again {
    fn default() -> Again {
        Again::With(String::new())
    }
}

impl Again {
    /// `now` is the target as it is configured today, if it still is.
    pub(super) fn of(now: Option<&TargetSpec>, asked: &RunAsked) -> Again {
        if asked.from_a_point {
            return Again::FromAPoint;
        }
        let options = match (now, &asked.faults) {
            (None, None) => Some(String::new()),
            (None, Some(_)) => None,
            (Some(spec), same) if same.as_ref() == spec.kind.faults() => Some(String::new()),
            (Some(spec), faults) => fault_options(spec, faults.as_ref()),
        };
        match options {
            None => Again::OtherFaults,
            Some(options) if asked.without_faults => Again::WithoutFaults(options),
            Some(options) => Again::With(options),
        }
    }

    /// `--seeds` takes a range whose end is left out, so the largest seed has no command.
    pub(super) fn command(&self, target: &str, seed: u64) -> Option<String> {
        let words = match self {
            Again::With(options) => {
                let end = seed.checked_add(1)?;
                format!("--sweep --seeds {seed}..{end}{options}")
            }
            Again::WithoutFaults(options) => format!("--seed {seed}{options} --without-faults"),
            Again::OtherFaults | Again::FromAPoint => return None,
        };
        Some(format!("hairspring test {target} {words}"))
    }

    /// Why no seed of the run has a command.
    pub(super) const fn no_command(&self) -> Option<&'static str> {
        match self {
            Again::With(_) | Again::WithoutFaults(_) => None,
            Again::OtherFaults => Some(OTHER_FAULTS),
            Again::FromAPoint => Some(FROM_A_POINT),
        }
    }
}

/// The options that give a target these faults, if there are any.
fn fault_options(spec: &TargetSpec, faults: Option<&Faults>) -> Option<String> {
    let (level, kinds) = match faults {
        None => (Level::Off, None),
        Some(f) => (f.settings().level, Some(f.settings().kinds.clone())),
    };
    let words = kinds.as_ref().map_or_else(String::new, |kinds| {
        let kinds: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        format!(" --fault-kinds {}", kinds.join(","))
    });
    let options = format!(" --faults {}{words}", level.as_str());
    let choice = FaultChoice {
        level: Some(level),
        kinds,
    };
    let given = spec.with_faults(&choice).ok()?;
    (given.kind.faults() == faults).then_some(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_core::faults::FaultKind;
    use hairspring_engine::config::Config;

    fn shop(table: &str) -> TargetSpec {
        let text = format!(
            "[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"shop.hspack\"\n{table}"
        );
        Config::parse(&text).unwrap().targets["shop"].clone()
    }

    fn low(more: &str) -> TargetSpec {
        shop(&format!("[target.shop.faults]\nlevel = \"low\"\n{more}"))
    }

    fn ran_with(spec: &TargetSpec) -> RunAsked {
        RunAsked {
            faults: spec.kind.faults().cloned(),
            ..RunAsked::default()
        }
    }

    #[test]
    fn a_seed_is_run_again_with_the_faults_its_run_had() {
        let words =
            |now: &TargetSpec, asked: &RunAsked| Again::of(Some(now), asked).command("shop", 7);
        let same = Some("hairspring test shop --sweep --seeds 7..8".to_string());
        assert_eq!(words(&low(""), &ran_with(&low(""))), same);
        assert_eq!(words(&shop(""), &ran_with(&shop(""))), same);

        let high = ran_with(&low("").with_faults(&choice()).unwrap());
        let options = " --faults high --fault-kinds restart,cut";
        let written = Some(format!(
            "hairspring test shop --sweep --seeds 7..8{options}"
        ));
        assert_eq!(words(&low(""), &high), written);
        let off = Some("hairspring test shop --sweep --seeds 7..8 --faults off".to_string());
        assert_eq!(words(&low(""), &ran_with(&shop(""))), off);

        // No option sets the window, so the seed's faults of that run cannot be had again.
        let narrow = low("window_ms = 900\n");
        assert_eq!(words(&narrow, &high), None);
        assert_eq!(
            Again::of(Some(&narrow), &high).no_command(),
            Some(OTHER_FAULTS)
        );
        // Without the target it is not known which options would be needed.
        assert_eq!(Again::of(None, &high).command("shop", 7), None);
        let plain = Again::of(None, &RunAsked::default());
        assert!(plain.command("shop", 7).is_some());
        assert_eq!(Again::default().command("shop", u64::MAX), None);

        let without = RunAsked {
            without_faults: true,
            ..high
        };
        let written = Some(format!(
            "hairspring test shop --seed 7{options} --without-faults"
        ));
        assert_eq!(words(&low(""), &without), written);
        let from_a_point = RunAsked {
            from_a_point: true,
            ..RunAsked::default()
        };
        assert_eq!(words(&shop(""), &from_a_point), None);
        assert_eq!(Again::FromAPoint.no_command(), Some(FROM_A_POINT));
        assert_eq!(Again::default().no_command(), None);
    }

    fn choice() -> FaultChoice {
        FaultChoice {
            level: Some(Level::High),
            kinds: Some([FaultKind::Cut, FaultKind::Restart].into()),
        }
    }
}
