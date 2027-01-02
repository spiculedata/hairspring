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
    /// The text in pieces, when it has a character spelled out as `\u{1B}`; empty when it is just text.
    pieces: Vec<Spelled>,
}

/// A piece of a text with spelled-out characters.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Spelled {
    Plain(String),
    /// Either the character, or a program that printed its spelling.
    Either(char, String),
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

/// Lower case of one character. The two small sigmas are one letter, and capital sigma stands for both.
fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(|l| if l == 'ς' { 'σ' } else { l })
}

/// Lower case, character by character, so that a position in the result leads back to one in the original.
fn fold(text: &str) -> String {
    text.chars().flat_map(fold_char).collect()
}

/// The character that `text` starts with the spelling of, as [`visible`] writes it, and how long the spelling is.
fn spelled(text: &str) -> Option<(char, usize)> {
    let digits = text.strip_prefix("\\u{")?;
    let digits = &digits[..digits.find('}')?];
    let is_hex = (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let c = is_hex
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
        .and_then(char::from_u32)
        .filter(|c| is_unsafe_display_char(*c))?;
    Some((c, digits.len() + 4))
}

/// `text` in pieces at its spelled-out characters; empty when it has none.
fn pieces(text: &str, ignore_case: bool) -> Vec<Spelled> {
    let ready = |t: &str| if ignore_case { fold(t) } else { t.to_owned() };
    let (mut out, mut plain, mut at) = (Vec::new(), 0, 0);
    while let Some(next) = text[at..].find("\\u{").map(|i| at + i) {
        let Some((c, len)) = spelled(&text[next..]) else {
            at = next + 1;
            continue;
        };
        out.push(Spelled::Plain(ready(&text[plain..next])));
        out.push(Spelled::Either(c, ready(&text[next..next + len])));
        at = next + len;
        plain = at;
    }
    if !out.is_empty() {
        out.push(Spelled::Plain(ready(&text[plain..])));
    }
    out
}

/// How many bytes at the start of `text` the pieces take up, if it starts with them. A character and its spelling start
/// differently, so there is never a choice to go back on.
fn starts_with(text: &str, pieces: &[Spelled]) -> Option<usize> {
    let mut rest = text;
    for piece in pieces {
        rest = match piece {
            Spelled::Plain(p) => rest.strip_prefix(p.as_str())?,
            Spelled::Either(c, spelling) => rest
                .strip_prefix(*c)
                .or_else(|| rest.strip_prefix(spelling.as_str()))?,
        };
    }
    Some(text.len() - rest.len())
}

/// The byte range in `line` of the characters whose folded form covers `start..end` of the folded line.
fn unfold(line: &str, start: usize, end: usize) -> (usize, usize) {
    let (mut at, mut from, mut to) = (0, line.len(), line.len());
    for (i, c) in line.char_indices() {
        let next = at + fold_char(c).map(char::len_utf8).sum::<usize>();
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
            pieces: pieces(text, ignore_case),
        }
    }

    /// The first place `line` has the text, and how many times it has it without overlaps.
    pub(super) fn find(&self, line: &str) -> Option<Match> {
        if !self.ignore_case {
            let (start, end) = self.next(line)?;
            return Some(Match {
                start,
                end,
                count: self.count(&line[start..]),
            });
        }
        let folded = fold(line);
        let (at, to) = self.next(&folded)?;
        let (start, end) = unfold(line, at, to);
        Some(Match {
            start,
            end,
            count: self.count(&folded[at..]),
        })
    }

    /// The first place in `text`, which is folded if case is ignored.
    fn next(&self, text: &str) -> Option<(usize, usize)> {
        if self.pieces.is_empty() {
            return text.find(&self.text).map(|at| (at, at + self.text.len()));
        }
        // At most the length of the line times that of the needle, both bounded.
        text.char_indices()
            .find_map(|(at, _)| starts_with(&text[at..], &self.pieces).map(|len| (at, at + len)))
    }

    fn count(&self, text: &str) -> u32 {
        let (mut count, mut rest) = (0_u32, text);
        while let Some((_, end)) = self.next(rest) {
            count = count.saturating_add(1);
            rest = &rest[end..];
        }
        count
    }
}

/// `text` with every control, reordering and invisible character spelled out, as in `\u{1B}`: printed, it does nothing to a
/// terminal and reads in the order it was written.
pub fn visible(text: &str) -> String {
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
    fn the_small_sigmas_are_one_letter_when_case_is_ignored() {
        let all = "\u{3a3}\u{39f}\u{3a6}\u{39f}\u{3a3}";
        let small = "\u{3c3}\u{3bf}\u{3c6}\u{3bf}\u{3c2}";
        assert_eq!(found(all, true, small), Some((small.into(), 1)));
        assert_eq!(found(small, true, all), Some((all.into(), 1)));
        assert_eq!(found("\u{3c3}", false, "\u{3c2}"), None);
    }

    #[test]
    fn a_character_spelled_out_finds_itself_and_its_spelling() {
        let needle = "end\\u{9}tab";
        for line in ["x end\ttab", "x end\\u{9}tab"] {
            assert_eq!(found(needle, false, line), Some((line[2..].into(), 1)));
        }
        assert_eq!(
            found("\\u{1B}[31M", true, "a\u{1b}[31mred"),
            Some(("\u{1b}[31m".into(), 1))
        );
        assert_eq!(found("\\u{9}", false, "\t\t\\u{9}"), Some(("\t".into(), 3)));
        assert_eq!(
            found("\\u{200b}", false, "a\u{200b}"),
            Some(("\u{200b}".into(), 1))
        );
        assert_eq!(found("end\ttab", false, "end\\u{9}tab"), None);
        // Not the spelling of anything an answer spells out: just text.
        for text in [
            "\\u{41}",
            "\\u{}",
            "\\u{zz}",
            "\\u{110000}",
            "\\u{9",
            "\\u{\u{e9}}",
        ] {
            assert_eq!(found(text, false, text), Some((text.into(), 1)));
            assert_eq!(found(text, false, "A\t"), None);
        }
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
}
