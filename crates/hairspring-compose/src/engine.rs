//! Asks the Docker engine. None of its messages is passed on, because they can quote what is in an image or a file.
use crate::runner::{self, Limits, Output, Pipe, Stopped, StreamError};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// For a question that the engine answers from what it knows.
pub(crate) const ANSWER: Duration = Duration::from_secs(60);
/// How long an export may be silent.
const QUIET: Duration = Duration::from_secs(120);

fn command(args: &[&str]) -> Command {
    let mut command = Command::new("docker");
    command.args(args);
    command
}

fn why(what: &str, stopped: Stopped, time: Duration) -> String {
    match stopped {
        Stopped::NotStarted(e) => format!("cannot run `docker`: {e}"),
        Stopped::Lost(e) => format!("lost sight of `docker {what}`: {e}"),
        Stopped::TooSlow => format!(
            "`docker {what}` gave no answer within {} seconds and was stopped",
            time.as_secs()
        ),
        Stopped::TooMuch => {
            format!("`docker {what}` printed more than this command reads, and was stopped")
        }
        Stopped::Interrupted => "interrupted; `docker` was stopped".into(),
    }
}

/// What `docker` says when no engine answers it.
fn is_no_engine(stderr: &str) -> bool {
    let known = [
        "Cannot connect to the Docker daemon",
        "failed to connect to the docker API",
        "error during connect",
    ];
    known.iter().any(|text| stderr.contains(text))
}

/// Runs `docker` with `args`. `what` names the command in a message.
pub(crate) fn ask(
    what: &str,
    args: &[&str],
    time: Duration,
    stop: &AtomicBool,
) -> Result<Output, String> {
    let limits = Limits {
        time,
        ..Limits::default()
    };
    let output = runner::run(command(args), None, &limits, stop)
        .map_err(|stopped| why(what, stopped, time))?;
    if !output.status.success() && is_no_engine(&String::from_utf8_lossy(&output.stderr)) {
        return Err("the Docker engine does not answer. Start Docker, then try again".into());
    }
    Ok(output)
}

/// Gives what `docker` prints to `consume` as it comes.
pub(crate) fn stream<T>(
    what: &str,
    args: &[&str],
    stop: &AtomicBool,
    consume: impl FnOnce(&mut Pipe) -> Result<T, String>,
) -> Result<T, String> {
    runner::stream(command(args), QUIET, stop, consume).map_err(|e| match e {
        StreamError::Stopped(stopped) => why(what, stopped, QUIET),
        StreamError::Failed => format!("`docker {what}` failed"),
        StreamError::Refused(why) => why,
    })
}
