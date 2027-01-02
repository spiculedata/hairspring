//! Ctrl-C (SIGINT) and SIGTERM for `hairspring worker`. The first one is a request, which the worker hears once the trial in
//! progress has finished; a second one ends the process in the usual way.
//!
//! The flag is the worker's own. The Hermit backend's interrupt (`hairspring_hermit::interrupt`) would kill the trial.
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::Duration;

const SIGNALS: [i32; 2] = [2, 15];
/// `SIG_DFL`: the default action, which for both signals ends the process.
const SIG_DFL: usize = 0;
/// What `signal` returns when it fails.
const SIG_ERR: usize = usize::MAX;
const LOOK_EVERY: Duration = Duration::from_millis(50);

static ASKED: AtomicBool = AtomicBool::new(false);
static SAID: Once = Once::new();

extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

extern "C" fn on_signal(_signum: i32) {
    ASKED.store(true, Ordering::SeqCst);
    for s in SIGNALS {
        // SAFETY: `signal` is async-signal-safe and has no memory-safety preconditions.
        unsafe {
            signal(s, SIG_DFL);
        }
    }
}

fn say_once() {
    SAID.call_once(|| {
        eprintln!("hairspring: stopping: a trial in progress finishes first and its run then goes back to the queue. To stop immediately, press Ctrl-C again or send a second signal");
    });
}

/// Calls `run` with a flag that the first signal sets, and says so when that happens.
pub(super) fn until_asked<T>(run: impl FnOnce(&AtomicBool) -> T) -> io::Result<T> {
    for s in SIGNALS {
        // SAFETY: the handler only stores to an atomic and calls `signal`, which are async-signal-safe.
        if unsafe { signal(s, on_signal as extern "C" fn(i32) as usize) } == SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }
    // Not waited for: it ends with the process, and a run may take hours.
    std::thread::spawn(|| {
        while !ASKED.load(Ordering::SeqCst) {
            std::thread::sleep(LOOK_EVERY);
        }
        say_once();
    });
    let result = run(&ASKED);
    if ASKED.load(Ordering::SeqCst) {
        // An idle worker can be done before the thread has looked.
        say_once();
    }
    Ok(result)
}
