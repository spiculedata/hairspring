//! How long a confirmation or a replay may take, and whether its caller still wants it.
use hairspring_engine::backend::Progress;
use std::time::{Duration, Instant};

/// Why nothing more is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Cancelled,
    WallBudget,
}

impl Stop {
    pub(super) fn text(self) -> &'static str {
        match self {
            Stop::Cancelled => "cancelled",
            Stop::WallBudget => "wall budget exhausted",
        }
    }
}

pub(super) struct Pace<'a> {
    started: Instant,
    /// `None`: as long as it takes.
    wall: Option<Duration>,
    progress: &'a mut dyn FnMut(Progress) -> bool,
    runs: u64,
    cancelled: bool,
}

impl<'a> Pace<'a> {
    pub(super) fn new(
        wall: Option<Duration>,
        progress: &'a mut dyn FnMut(Progress) -> bool,
    ) -> Pace<'a> {
        Pace {
            started: Instant::now(),
            wall,
            progress,
            runs: 0,
            cancelled: false,
        }
    }

    pub(super) fn stop(&self) -> Option<Stop> {
        if self.cancelled {
            Some(Stop::Cancelled)
        } else if self.wall.is_some_and(|w| self.started.elapsed() >= w) {
            Some(Stop::WallBudget)
        } else {
            None
        }
    }

    /// Passes a step on to the caller, and says whether to go on.
    pub(super) fn step(&mut self, step: Progress) -> bool {
        self.cancelled |= !(self.progress)(step);
        self.stop().is_none()
    }

    /// Says what comes next; `Err` when nothing is to come.
    pub(super) fn next(&mut self, message: &str) -> Result<(), Stop> {
        let step = self.message(message);
        self.step(step);
        self.stop().map_or(Ok(()), Err)
    }

    /// Says that the run of a seed still goes on, and whether it is wanted. Time that is used up is no reason to end it: what has started
    /// runs to its end.
    pub(super) fn still(&mut self, message: &str) -> bool {
        let step = self.message(message);
        self.step(step);
        !self.cancelled
    }

    /// Says that one more run of a seed has finished. A stop is heard at the next [`Pace::stop`].
    pub(super) fn ran(&mut self, message: &str) {
        self.runs += 1;
        let step = self.message(message);
        self.step(step);
    }

    fn message(&self, message: &str) -> Progress {
        Progress {
            steps: self.runs,
            trials: self.runs,
            message: message.to_string(),
            input_id: None,
        }
    }
}
