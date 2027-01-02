//! A trial that was killed by the stop its caller was asked for. A service manager may signal every process of a service at
//! once, and the killed trial then says nothing about the program.
use crate::confirm::{STOP_GRACE, STOP_POLL};
use crate::exec::{SpawnError, Trial};
use hairspring_engine::backend::Progress;
use std::time::Instant;

/// Whether the run ended by SIGHUP, SIGINT or SIGTERM: the signals a stop sends, which a program rarely dies of on its own.
pub(crate) fn died_of_stop_signal(t: &Trial) -> bool {
    t.exit_code.is_none() && matches!(t.signal, Some(1 | 2 | 15))
}

/// Whether one of these trials ended by such a signal and the caller asks to stop. The stop can be heard a moment after the
/// trial has ended, so it is waited for; trials that ended otherwise cost no wait and no call.
pub(super) fn cut_by_stop(
    results: &[Result<Trial, SpawnError>],
    judged: u64,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> bool {
    if !results.iter().flatten().any(died_of_stop_signal) {
        return false;
    }
    let until = Instant::now() + STOP_GRACE;
    loop {
        let go_on = progress(Progress {
            steps: judged,
            trials: judged,
            message: "checking whether to stop".to_string(),
            input_id: None,
        });
        if !go_on {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(STOP_POLL);
    }
}
