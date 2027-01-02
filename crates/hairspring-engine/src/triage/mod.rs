//! Telling failures apart, and telling a new line of output from one that passing trials print too.
//!
//! Experimental. Nothing here changes a verdict: it reads what a finished or running run has stored. Pure: no clock, no
//! I/O, and the same input gives the same answer.
mod group;
mod lines;
mod random;
mod shape;

pub use group::{
    exits, group, reason_without_note, ways, ExitPrinted, FailedTrial, Group, Groups, NewLine,
    Printed, Sign, Way, MAX_GROUPS, MAX_NEW_LINES,
};
pub use lines::{
    FailingLines, PassingLines, Place, MAX_FAILING_LINES, MAX_FAILING_SHAPES, MAX_PASSING_SHAPES,
};
pub use shape::{looks_like_error, printable, says_something, shape, MAX_SHAPE_CHARS};
