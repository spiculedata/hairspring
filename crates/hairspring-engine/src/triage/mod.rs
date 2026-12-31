//! Telling failures apart, and telling a new line of output from one that passing trials print too.
//!
//! Experimental. Nothing here changes a verdict: it reads what a finished or running run has stored. Pure: no clock, no
//! I/O, and the same input gives the same answer.
mod group;
mod shape;

pub use group::{
    group, reason_without_note, FailedTrial, Group, NewLine, PassingLines, Sign, MAX_NEW_LINES,
    MAX_PASSING_SHAPES,
};
pub use shape::{looks_like_error, printable, says_something, shape, MAX_SHAPE_CHARS};
