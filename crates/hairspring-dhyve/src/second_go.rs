//! The one second go of a seed whose VM did not stop where it was told to. A sweep, a replay and every check of a confirmation use
//! this one step after each first go, so that no seed ever gets a third.
use crate::error::InfraError;
use crate::fwcfg::Inputs;
use crate::prepare::Prepared;
use crate::session::Session;
use crate::trial::TrialRun;
use std::time::Instant;

/// That a seed had a second go.
pub(crate) struct SecondGo {
    /// When it began.
    pub began: Instant,
    /// Why there was one, as the user was told.
    pub said: String,
}

/// Gives back `first` when it may be used. When its VM did not stop where it was told to, the seed is run once more if `may_go`
/// says so, and only that trial is given back: of the first, only its logs are kept. A session whose stamp is given has no name for
/// a second go, so `may_go` is not asked.
pub(crate) fn once_more_after_wrong_stop(
    session: &Session,
    prepared: &Prepared,
    inputs: Inputs,
    first: Result<TrialRun, InfraError>,
    may_go: impl FnOnce() -> bool,
) -> (Result<TrialRun, InfraError>, Option<SecondGo>) {
    let trial = match first {
        Ok(trial) => trial,
        Err(e) => return (Err(e), None),
    };
    let Some(why) = trial.wrong_stop.clone() else {
        return (Ok(trial), None);
    };
    if session.host.session_stamp.is_some() || !may_go() {
        return (Ok(trial), None);
    }
    let began = Instant::now();
    session.clean_trial(&trial, true);
    let said = format!(
        "seed {}: {why}. It is run once more, and only that counts",
        inputs.seed
    );
    session.say(said.clone());
    let second = session.restore_again(prepared, inputs);
    (second, Some(SecondGo { began, said }))
}
