//! What trials printed, held as line shapes and within bounds, however much it was.
use super::shape::{looks_like_error, printable, says_something, shape, MAX_SHAPE_CHARS};
use crate::output_record::ServiceId;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Most different line shapes of passing trials that are held.
pub const MAX_PASSING_SHAPES: usize = 200_000;
/// Most different line shapes of failing trials that are held, with an example of each.
pub const MAX_FAILING_SHAPES: usize = 30_000;
/// Most lines of failing trials that are held, each shape counted once for each trial. A line here is a number of four bytes.
pub const MAX_FAILING_LINES: usize = 2_000_000;

fn digest(shape: &str) -> u64 {
    let mut h = DefaultHasher::new();
    shape.hash(&mut h);
    h.finish()
}

/// What the passing trials printed.
#[derive(Debug, Default)]
pub struct PassingLines {
    shapes: HashSet<u64>,
    trials: u64,
    full: bool,
    lost: bool,
}

impl PassingLines {
    /// Adds what one passing trial printed.
    pub fn add_trial<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) {
        self.trials += 1;
        for line in lines {
            let shape = digest(&shape(line));
            if self.shapes.len() >= MAX_PASSING_SHAPES && !self.shapes.contains(&shape) {
                self.full = true;
                return;
            }
            self.shapes.insert(shape);
        }
    }

    /// Says that a passing trial printed more than anybody has, and that nobody knows how much.
    pub fn lost_some(&mut self) {
        self.lost = true;
    }

    /// Whether some shapes were left out because there were too many.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Whether a line can be said to be in no passing output that was read. If not, no line is new and none tells two failures
    /// apart.
    pub fn can_compare(&self) -> bool {
        self.trials > 0 && !self.full && !self.lost
    }
}

/// Where a line is in what a trial kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The number of the trial.
    pub seq: u64,
    /// The service that printed it, when it is not the one under test.
    pub service: Option<ServiceId>,
    pub stream: &'static str,
    /// Counted from 1 in the text that was kept.
    pub line: u64,
}

/// One shape of line, as the first failing trial printed it.
#[derive(Debug, Clone)]
pub(super) struct Held {
    pub shape: String,
    pub example: String,
    pub looks_like_error: bool,
    pub place: Place,
    says_something: bool,
}

/// What the failing trials printed.
#[derive(Debug, Default)]
pub struct FailingLines {
    index: HashMap<u64, u32>,
    pub(super) held: Vec<Held>,
    lines: usize,
    full: bool,
}

impl FailingLines {
    /// Adds what one failing trial printed and gives the numbers of its shapes, each once, in the order printed.
    pub fn add_trial<'a>(&mut self, lines: impl IntoIterator<Item = (Place, &'a str)>) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (place, line) in lines {
            if self.lines >= MAX_FAILING_LINES {
                self.full = true;
                break;
            }
            let Some(id) = self.id(place, line) else {
                self.full = true;
                continue;
            };
            if seen.insert(id) {
                self.lines += 1;
                out.push(id);
            }
        }
        out
    }

    fn id(&mut self, place: Place, line: &str) -> Option<u32> {
        let shape = shape(line);
        let key = digest(&shape);
        if let Some(id) = self.index.get(&key) {
            return Some(*id);
        }
        if self.held.len() >= MAX_FAILING_SHAPES {
            return None;
        }
        let id = self.held.len() as u32;
        self.index.insert(key, id);
        self.held.push(Held {
            says_something: says_something(&shape),
            looks_like_error: looks_like_error(line),
            example: printable(line).chars().take(MAX_SHAPE_CHARS).collect(),
            shape,
            place,
        });
        Some(id)
    }

    /// Whether some lines were left out because there were too many.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// For each shape, whether no passing trial printed it.
    pub(super) fn unseen(&self, passing: &PassingLines) -> Vec<bool> {
        let compare = passing.can_compare();
        self.held
            .iter()
            .map(|h| compare && h.says_something && !passing.shapes.contains(&digest(&h.shape)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(line: u64) -> Place {
        Place {
            seq: 0,
            service: None,
            stream: "stdout",
            line,
        }
    }

    #[test]
    fn too_many_different_lines_are_left_out_and_said() {
        let word = |n: usize| -> String {
            let letter = |d: usize| char::from(b'a' + (n / 26usize.pow(d as u32) % 26) as u8);
            (0..5).map(letter).collect()
        };
        let words: Vec<String> = (0..MAX_FAILING_SHAPES + 10).map(word).collect();
        let mut f = FailingLines::default();
        let ids = f.add_trial(words.iter().map(|w| (place(1), w.as_str())));
        assert!(f.is_full());
        assert_eq!(
            (ids.len(), f.held.len()),
            (MAX_FAILING_SHAPES, MAX_FAILING_SHAPES)
        );
        // A shape that is held is still found.
        assert_eq!(f.add_trial([(place(1), "aaaaa")]), [0]);
    }

    #[test]
    fn a_trial_counts_a_shape_once_and_the_first_place_is_kept() {
        let mut f = FailingLines::default();
        assert_eq!(
            f.add_trial([(place(1), "a 1"), (place(2), "b"), (place(3), "a 2")]),
            [0, 1]
        );
        assert_eq!(f.held[0].place.line, 1);
        assert_eq!(f.held[0].example, "a 1");
    }

    #[test]
    fn nothing_can_be_compared_with_passing_output_that_is_missing() {
        let mut p = PassingLines::default();
        assert!(!p.can_compare());
        p.add_trial(["a"]);
        assert!(p.can_compare());
        p.lost_some();
        assert!(!p.can_compare());
    }
}
