//! The one second go of a seed whose VM did not stop where it was told to. A sweep, a replay and every check of a confirmation use
//! this one step after each first go, so that no seed ever gets a third.
use crate::error::InfraError;
use crate::fwcfg::Inputs;
use crate::prepare::Prepared;
use crate::session::Session;
use crate::trial::TrialRun;
use std::time::{Duration, Instant};

/// Where the seeds of a run start: the run's save, or the point of a branch.
pub(crate) struct SeedStart<'a> {
    pub session: &'a Session,
    pub prepared: &'a Prepared,
    /// The number the seeds look at, when it is not the one of a machine that goes on as it was saved.
    pub look: Option<u64>,
    /// The absolute branch limit, when it is not the target's own.
    pub limit: Option<u64>,
}

impl SeedStart<'_> {
    /// What the trial of `seed` is given here.
    pub(crate) fn inputs(&self, seed: u64) -> Result<Inputs, InfraError> {
        let inputs = self.session.inputs_of(seed)?;
        Ok(self.look.map_or(inputs, |look| inputs.with_look(look)))
    }

    /// Runs `seed` a second time, under a name of its own.
    pub(crate) fn again(&self, seed: u64) -> Result<TrialRun, InfraError> {
        self.session
            .restore_again(self.prepared, self.inputs(seed)?, self.limit)
    }
}

/// What the caller is asked while a seed has its goes. `false` means that the run is to stop, or to the first also that no time is left.
pub(crate) enum Asked {
    /// Whether the seed may be run once more.
    OnceMore,
    /// Whether the trial that has run for so long is still wanted.
    StillWanted(Duration),
}

/// That a seed had a second go.
pub(crate) struct SecondGo {
    /// When it began.
    pub began: Instant,
    /// Why there was one, as the user was told.
    pub said: String,
}

/// Gives back `first` when it may be used. When its VM did not stop where it was told to, the seed is run once more if `ask`
/// says so, from the same `start`, and only that trial is given back: of the first, only its logs are kept. A session whose stamp is
/// given has no name for a second go, so `ask` is not asked.
pub(crate) fn once_more_after_wrong_stop(
    session: &Session,
    start: &SeedStart,
    seed: u64,
    first: Result<TrialRun, InfraError>,
    ask: &mut dyn FnMut(Asked) -> bool,
) -> (Result<TrialRun, InfraError>, Option<SecondGo>) {
    let trial = match first {
        Ok(trial) => trial,
        Err(e) => return (Err(e), None),
    };
    let Some(why) = trial.wrong_stop.clone() else {
        return (Ok(trial), None);
    };
    if session.host.session_stamp.is_some() || !ask(Asked::OnceMore) {
        return (Ok(trial), None);
    }
    let began = Instant::now();
    session.clean_trial(&trial, true);
    let said = format!("seed {seed}: {why}. It is run once more, and only that counts");
    session.say(said.clone());
    let second = session.heard(&mut |t| ask(Asked::StillWanted(t)), || start.again(seed));
    (second, Some(SecondGo { began, said }))
}
