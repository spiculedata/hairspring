//! The `faults` table of a target in `hairspring.toml` (experimental). It is read and checked here, and refused for every
//! target that nothing carries faults out for: a config must never say something the run does not do.
use hairspring_core::faults::{Carries, FaultKind, Level, Settings, Start};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The table as it is written. The words are checked by [`RawFaults::settings`], whose messages never repeat a value from the
/// file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawFaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kinds: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quiet_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    services: BTreeMap<String, String>,
}

/// What a target with a `faults` table is told when nothing can carry it out.
pub(crate) const NOT_CARRIED_OUT: &str =
    "`faults` can't be used here: only a target of kind = \"compose\" can have faults. Take the table out";

/// The kinds of fault that the `dhyve` backend's guest carries out.
const DHYVE_KINDS: [FaultKind; 8] = FaultKind::ALL;
/// Those that a target has when its table names none. The others are for who asks for them.
const USUAL_KINDS: [FaultKind; 3] = [FaultKind::Restart, FaultKind::Pause, FaultKind::Cut];
/// A guest's clock counts branches: this many nanoseconds each.
const NS_PER_BRANCH: u64 = 4;
/// Why a run cannot be asked for without the faults of a target that has none.
pub const NO_FAULTS_TO_LEAVE_OUT: &str =
    "this target has no faults switched on, so there are none to leave out";
/// What of a trial's branches is left for the rest: the test's start, and what the services do in the meantime.
const SPARE_MS: u64 = 1000;

/// What a Compose project's guest of the `dhyve` backend can carry out in a trial of `branch_limit` branches.
pub(crate) fn dhyve_carries(branch_limit: u64) -> Carries {
    let trial_ms = branch_limit.saturating_mul(NS_PER_BRANCH) / 1_000_000;
    Carries {
        kinds: DHYVE_KINDS.into(),
        most_ms: u32::try_from(trial_ms.saturating_sub(SPARE_MS)).unwrap_or(u32::MAX),
    }
}

fn level(word: &str) -> Result<Level, String> {
    Level::parse(word).ok_or_else(|| {
        format!(
            "a fault level must be one of {}",
            Level::ALL.map(Level::as_str).join(", ")
        )
    })
}

fn kinds(words: &[String]) -> Result<BTreeSet<FaultKind>, String> {
    let known = || FaultKind::ALL.map(FaultKind::as_str).join(", ");
    let kinds: BTreeSet<FaultKind> = words
        .iter()
        .map(|w| FaultKind::parse(w))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("`faults.kinds` may hold {}", known()))?;
    if kinds.len() != words.len() {
        return Err("`faults.kinds` names a kind twice".to_string());
    }
    Ok(kinds)
}

impl RawFaults {
    /// The settings the plan is drawn with; what is left out has its default. The names of the services are checked when
    /// the services are known (`Schedule::plan`).
    pub fn settings(&self) -> Result<Settings, String> {
        self.settings_over(Settings::default())
    }

    fn settings_over(&self, base: Settings) -> Result<Settings, String> {
        let settings = Settings {
            level: self.level.as_deref().map_or(Ok(base.level), level)?,
            kinds: self.kinds.as_deref().map_or(Ok(base.kinds), kinds)?,
            window_ms: self.window_ms.unwrap_or(base.window_ms),
            quiet_ms: self.quiet_ms.unwrap_or(base.quiet_ms),
            start: match self.start.as_deref() {
                None => base.start,
                Some(word) => Start::parse(word).ok_or(
                    "`faults.start` must be \"test\" (as the test starts) or \"asked\" (when the test asks for faults)",
                )?,
            },
            services: self
                .services
                .iter()
                .map(|(name, word)| Ok((name.clone(), level(word)?)))
                .collect::<Result<_, String>>()?,
        };
        settings.check().map_err(|e| format!("`faults`: {e}"))?;
        Ok(settings)
    }

    /// The faults of a target that `carries` says what can be done for; `None` when the table turns every fault off. Kinds that
    /// are left out are the usual ones that can be carried out. One that is asked for and can't be is refused.
    pub(crate) fn resolve(&self, carries: &Carries) -> Result<Option<Faults>, String> {
        Faults::of(self.settings_over(usual(carries))?, carries)
    }
}

/// The default settings with the usual kinds, as far as `carries` has them.
fn usual(carries: &Carries) -> Settings {
    let kinds = USUAL_KINDS.into_iter();
    Settings {
        kinds: kinds.filter(|k| carries.kinds.contains(k)).collect(),
        ..Settings::default()
    }
}

/// The faults of a target, checked against what its backend carries out, with every setting written out. As JSON it has the
/// keys of the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawFaults", into = "RawFaults")]
pub struct Faults(Settings);

impl TryFrom<RawFaults> for Faults {
    type Error = String;

    fn try_from(raw: RawFaults) -> Result<Faults, String> {
        raw.settings().map(Faults)
    }
}

impl From<Faults> for RawFaults {
    fn from(faults: Faults) -> RawFaults {
        let s = faults.0;
        RawFaults {
            level: Some(s.level.as_str().into()),
            kinds: Some(s.kinds.iter().map(|k| k.as_str().into()).collect()),
            window_ms: Some(s.window_ms),
            quiet_ms: Some(s.quiet_ms),
            start: Some(s.start.as_str().into()),
            services: s
                .services
                .into_iter()
                .map(|(name, level)| (name, level.as_str().into()))
                .collect(),
        }
    }
}

impl Faults {
    fn of(settings: Settings, carries: &Carries) -> Result<Option<Faults>, String> {
        settings
            .check_for(carries)
            .map_err(|e| format!("`faults`: {e}"))?;
        let is_on = settings.level != Level::Off
            || settings.services.values().any(|level| *level != Level::Off);
        Ok(is_on.then_some(Faults(settings)))
    }

    pub const fn settings(&self) -> &Settings {
        &self.0
    }

    /// Whether these are the kinds of a target whose table names none.
    pub fn has_usual_kinds(&self) -> bool {
        self.0.kinds.iter().eq(&USUAL_KINDS)
    }

    /// All of it on one line, always the same for the same settings.
    pub fn text(&self) -> String {
        let s = &self.0;
        let kinds: Vec<&str> = s.kinds.iter().map(|k| k.as_str()).collect();
        let services = s.services.iter();
        let services: String = services
            .map(|(name, level)| format!(" {name}={}", level.as_str()))
            .collect();
        format!(
            "level={} kinds={} window_ms={} quiet_ms={} start={}{services}",
            s.level.as_str(),
            kinds.join(","),
            s.window_ms,
            s.quiet_ms,
            s.start.as_str()
        )
    }
}

/// What a command line says about faults, in place of what the config says. What it leaves out stays as it is in the config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FaultChoice {
    pub level: Option<Level>,
    pub kinds: Option<BTreeSet<FaultKind>>,
}

impl FaultChoice {
    pub const fn is_empty(&self) -> bool {
        self.level.is_none() && self.kinds.is_none()
    }

    /// The faults of a target that has `now` in its config. The level `off` also turns off the services with levels of their own.
    pub(crate) fn over(
        &self,
        now: Option<&Faults>,
        carries: &Carries,
    ) -> Result<Option<Faults>, String> {
        if self.level == Some(Level::Off) {
            return Ok(None);
        }
        let mut settings = now.map_or_else(|| usual(carries), |f| f.0.clone());
        settings.level = self.level.unwrap_or(settings.level);
        if let Some(kinds) = &self.kinds {
            settings.kinds.clone_from(kinds);
        }
        let faults = Faults::of(settings, carries)?;
        match faults {
            None if self.kinds.is_some() => Err(
                "kinds of fault were given, but no level: faults are off for this target".into(),
            ),
            faults => Ok(faults),
        }
    }
}
