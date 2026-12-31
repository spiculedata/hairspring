//! Plain-text matching in one line of a program's output, and the short, displayable pieces an answer carries.
//!
//! The output is hostile: a line can be as long as the whole record, and hold anything. Finding is linear in the line.
//! What leaves here is bounded in characters, and every control or reordering character in it is spelled out as
//! `\u{1B}`, so it does nothing in a terminal or on a page.
use hairspring_core::environment::is_unsafe_display_char;
use std::fmt::Write;

/// Most characters of the line kept on each side of the match.
pub(super) const SIDE_CHARS: usize = 160;
/// Most characters kept of a line of context.
pub(super) const CONTEXT_CHARS: usize = 240;

/// What to look for, ready to compare.
#[derive(Debug, Clone)]
pub(super) struct Needle {
    text: String,
    ignore_case: bool,
}

/// Where a line matched, as byte offsets into it, and how many times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Match {
    pub start: usize,
    pub end: usize,
    pub count: u32,
}

/// One end of a line, or a whole short one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub text: String,
    pub cut: bool,
}

/// Lower case, character by character, so that a position in the result leads back to one in the original.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The byte range in `line` of the characters whose folded form covers `start..end` of the folded line.
fn unfold(line: &str, start: usize, end: usize) -> (usize, usize) {
    let (mut at, mut from, mut to) = (0, line.len(), line.len());
    for (i, c) in line.char_indices() {
        let next = at + c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if at <= start && start < next {
            from = i;
        }
        if at < end && end <= next {
            to = i + c.len_utf8();
            break;
        }
        at = next;
    }
    (from, to)
}

impl Needle {
    pub(super) fn new(text: &str, ignore_case: bool) -> Needle {
        Needle {
            text: if ignore_case {
                fold(text)
            } else {
                text.to_owned()
            },
            ignore_case,
        }
    }

    /// The first place `line` has the text, and how many times it has it without overlaps.
    pub(super) fn find(&self, line: &str) -> Option<Match> {
        if !self.ignore_case {
            let start = line.find(&self.text)?;
            return Some(Match {
                start,
                end: start + self.text.len(),
                count: self.count(&line[start..]),
            });
        }
        let folded = fold(line);
        let at = folded.find(&self.text)?;
        let (start, end) = unfold(line, at, at + self.text.len());
        Some(Match {
            start,
            end,
            count: self.count(&folded[at..]),
        })
    }

    fn count(&self, text: &str) -> u32 {
        u32::try_from(text.matches(&self.text).count()).unwrap_or(u32::MAX)
    }
}

/// `text` with every control, reordering and invisible character spelled out.
pub(super) fn visible(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if is_unsafe_display_char(c) {
            // Writing to a String cannot fail.
            let _ = write!(out, "\\u{{{:X}}}", u32::from(c));
        } else {
            out.push(c);
        }
        out
    })
}

/// The first `max` characters of `text`, displayable.
pub(super) fn head(text: &str, max: usize) -> Piece {
    let end = text.char_indices().nth(max).map_or(text.len(), |(i, _)| i);
    Piece {
        text: visible(&text[..end]),
        cut: end < text.len(),
    }
}

/// The last `max` characters of `text`, displayable.
pub(super) fn tail(text: &str, max: usize) -> Piece {
    let start = match max {
        0 => text.len(),
        n => text.char_indices().rev().nth(n - 1).map_or(0, |(i, _)| i),
    };
    Piece {
        text: visible(&text[start..]),
        cut: start > 0,
    }
}

/// The lines of a stream as the trial page numbers them: split at line feeds only, without the empty piece after a
/// final one.
pub(super) fn lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(needle: &str, ignore_case: bool, line: &str) -> Option<(String, u32)> {
        Needle::new(needle, ignore_case)
            .find(line)
            .map(|m| (line[m.start..m.end].to_owned(), m.count))
    }

    #[test]
    fn the_first_match_is_given_with_how_many_there_are() {
        assert_eq!(found("aa", false, "xaaaaa"), Some(("aa".into(), 2)));
        assert_eq!(found("A", false, "aaa"), None);
        assert_eq!(found("A", true, "xaAa"), Some(("a".into(), 3)));
    }

    #[test]
    fn folding_leads_back_to_whole_characters_of_the_line() {
        // This capital takes more bytes in lower case, and two characters.
        assert_eq!(found("x", true, "\u{130}\u{130}X!"), Some(("X".into(), 1)));
        assert_eq!(found("i", true, "a\u{130}b"), Some(("\u{130}".into(), 1)));
        assert_eq!(
            found("\u{17c}\u{f3}", true, "\u{1f600}\u{17b}\u{d3}\u{141}"),
            Some(("\u{17b}\u{d3}".into(), 1))
        );
    }

    #[test]
    fn pieces_are_cut_at_characters_and_say_so() {
        let text = "\u{1f600}bc";
        let piece = |t: &str, cut| Piece {
            text: t.into(),
            cut,
        };
        assert_eq!(head(text, 1), piece("\u{1f600}", true));
        assert_eq!(head(text, 3), piece(text, false));
        assert_eq!(tail(text, 2), piece("bc", true));
        assert_eq!(tail(text, 3), piece(text, false));
        assert_eq!(tail(text, 0), piece("", true));
        assert_eq!(tail("", 5), piece("", false));
    }

    #[test]
    fn control_and_reordering_characters_are_spelled_out() {
        assert_eq!(
            visible("a\u{1b}[31m\t\r\u{202e}\u{2028}<b>"),
            "a\\u{1B}[31m\\u{9}\\u{D}\\u{202E}\\u{2028}<b>"
        );
    }

    #[test]
    fn a_final_line_feed_does_not_start_a_line() {
        assert_eq!(lines("a\n\nb\n"), ["a", "", "b"]);
        assert_eq!(lines("a"), ["a"]);
        assert!(lines("").is_empty());
        assert_eq!(lines("\n"), [""]);
    }
}
