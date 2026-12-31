//! The shape of a line of output: the line without the parts that change from one trial to the next.

use hairspring_core::environment::is_unsafe_display_char;

/// Longest shape, in characters. Two lines that differ only after this many have the same shape.
pub const MAX_SHAPE_CHARS: usize = 300;

/// A run of letters and digits this long that has both, with [`MIN_ID_DIGITS`] digits, is an id and not a word.
const MIN_ID_CHARS: usize = 12;
const MIN_ID_DIGITS: usize = 3;
/// A run of hexadecimal digits this long that has both letters and digits is an id.
const MIN_HEX_CHARS: usize = 8;
/// Longest number kept because of the word before it.
const MAX_NAMED_DIGITS: usize = 3;
const MAX_LINE_NUMBER_DIGITS: usize = 6;
/// The parts of a UUID, in characters.
const UUID_PARTS: [usize; 5] = [8, 4, 4, 4, 12];

const NUMBER: char = '#';
const ID: &str = "<id>";

/// A number after a word that ends in one of these says what kind of failure it was, or where, so it stays.
const NAMING_WORDS: [&str; 6] = ["status", "code", "exit", "signal", "errno", "line"];
/// File endings after which `:12` is a line of source.
const SOURCE_ENDINGS: [&str; 18] = [
    "rs", "go", "java", "kt", "scala", "py", "js", "mjs", "ts", "tsx", "c", "cc", "cpp", "h",
    "hpp", "cs", "rb", "php",
];
const ERROR_WORDS: [&str; 11] = [
    "error",
    "exception",
    "panic",
    "fatal",
    "assert",
    "abort",
    "segmentation fault",
    "sanitizer",
    "deadlock",
    "corrupt",
    "critical",
];

/// `line` with everything that has no place on a screen taken out: colours, control characters and characters that hide or
/// turn text. Runs of spaces become one.
pub fn printable(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // A colour or cursor command: `ESC [`, parameters, and one final character.
            if chars.next_if_eq(&'[').is_some() {
                while chars.next_if(|c| !('@'..='~').contains(c)).is_some() {}
                chars.next();
            }
        } else if c.is_whitespace() || is_unsafe_display_char(c) {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// What a number that comes next would mean.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Plain,
    /// The number itself names the kind of failure.
    Named,
    /// `HTTP/1.1 503`: the first number of three digits is the status.
    Http,
    /// Right after a source file's name and a colon.
    SourceLine,
}

fn next_after_word(word: &str) -> Next {
    let lower = word.to_ascii_lowercase();
    if NAMING_WORDS.iter().any(|w| lower.ends_with(w)) {
        Next::Named
    } else if lower == "http" {
        Next::Http
    } else {
        Next::Plain
    }
}

/// How many characters at the start of `text` are a UUID, or 0.
fn uuid_len(text: &str) -> usize {
    let total = UUID_PARTS.iter().sum::<usize>() + UUID_PARTS.len() - 1;
    let Some(head) = text.get(..total) else {
        return 0;
    };
    let mut parts = head.split('-');
    let fits = UUID_PARTS.iter().all(|n| {
        parts
            .next()
            .is_some_and(|p| p.len() == *n && p.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    match fits && parts.next().is_none() {
        true => total,
        false => 0,
    }
}

fn is_id(run: &str) -> bool {
    let digits = run.bytes().filter(u8::is_ascii_digit).count();
    let hex = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit());
    if run.strip_prefix("0x").is_some_and(hex) {
        return true;
    }
    let mixed = digits > 0 && digits < run.len();
    mixed
        && ((hex(run) && run.len() >= MIN_HEX_CHARS)
            || (run.len() >= MIN_ID_CHARS && digits >= MIN_ID_DIGITS))
}

/// The shape being built.
#[derive(Default)]
struct Builder {
    out: String,
}

impl Builder {
    /// Adds the mark of a number. Numbers joined by `.`, `,` or `:` are one: a time, an address, a decimal.
    fn number(&mut self) {
        let joined = self
            .out
            .strip_suffix(['.', ',', ':'])
            .is_some_and(|before| before.ends_with(NUMBER));
        if joined {
            self.out.pop();
        } else if !self.out.ends_with(NUMBER) {
            self.out.push(NUMBER);
        }
    }

    /// Adds a run with letters and digits, its digits marked.
    fn mixed(&mut self, run: &str) {
        for c in run.chars() {
            match c.is_ascii_digit() {
                true => self.number(),
                false => self.out.push(c),
            }
        }
    }
}

/// The line without colours, numbers, times, addresses and ids. A number stays where it says what failed or where: an exit
/// code, a signal, an HTTP status, a line of source.
pub fn shape(line: &str) -> String {
    let text = printable(line);
    let mut b = Builder::default();
    let mut next = Next::Plain;
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        if !c.is_ascii_alphanumeric() {
            b.out.push(c);
            rest = &rest[c.len_utf8()..];
            // A source line is only a number right after the colon.
            if next == Next::SourceLine && c != ':' {
                next = Next::Plain;
            }
            continue;
        }
        let uuid = uuid_len(rest);
        if uuid > 0 {
            b.out.push_str(ID);
            rest = &rest[uuid..];
            continue;
        }
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        let follows_dot = b.out.ends_with('.');
        rest = after;
        if run.bytes().all(|b| b.is_ascii_digit()) {
            let keep = match next {
                Next::Named => run.len() <= MAX_NAMED_DIGITS,
                Next::Http => run.len() == MAX_NAMED_DIGITS,
                Next::SourceLine => run.len() <= MAX_LINE_NUMBER_DIGITS,
                Next::Plain => false,
            };
            match keep {
                true => b.out.push_str(run),
                false => b.number(),
            }
            // `HTTP/1.1`: the version is not the status, so the wait for one goes on. A column may follow a line.
            if next == Next::Named || (next == Next::Http && keep) {
                next = Next::Plain;
            }
        } else if is_id(run) {
            b.out.push_str(ID);
            next = Next::Plain;
        } else {
            b.mixed(run);
            next = match follows_dot && after.starts_with(':') && SOURCE_ENDINGS.contains(&run) {
                true => Next::SourceLine,
                false => next_after_word(run),
            };
        }
    }
    b.out.chars().take(MAX_SHAPE_CHARS).collect()
}

/// Whether a line reads like a report of something wrong. Only a reason to look at it first: programs print such lines about
/// things they have dealt with.
pub fn looks_like_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    ERROR_WORDS.iter().any(|w| lower.contains(w))
}

/// Whether a shape has a word in it. A line of numbers or a ruler does not tell two trials apart.
pub fn says_something(shape: &str) -> bool {
    shape.replace(ID, "").chars().any(char::is_alphabetic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn same(a: &str, b: &str) {
        assert_eq!(shape(a), shape(b));
    }

    #[track_caller]
    fn differ(a: &str, b: &str) {
        assert_ne!(shape(a), shape(b));
    }

    #[test]
    fn numbers_times_and_addresses_go_out() {
        assert_eq!(shape("order 17 took 3 ms"), "order # took # ms");
        same("order 17 took 3.5ms", "order 4211 took 12ms");
        same(
            "2026-12-30T22:01:03.123Z INFO started on 10.0.0.1:5432",
            "2025-01-02T03:04:05.9Z INFO started on 10.77.0.12:80",
        );
        same("pool-1-thread-3: done", "pool-2-thread-11: done");
    }

    #[test]
    fn ids_go_out() {
        same(
            "request 6f1c1f9e-0b4e-4c3a-9d43-abcdefabcdef failed",
            "request 00000000-1111-2222-3333-444444444444 failed",
        );
        same("object at 0x7ffe12", "object at 0xdeadbeef");
        same("commit 9f16697ab", "commit c71c6cb2");
        same(
            "session kQ9zX2pLw4Tr closed",
            "session 7YbT31mmNvc0aa closed",
        );
    }

    #[test]
    fn words_stay() {
        differ("order 17 paid", "order 17 refunded");
        assert_eq!(shape("deadbeef is a word here"), "deadbeef is a word here");
        assert_eq!(shape("commande reçue: naïve 5"), "commande reçue: naïve #");
    }

    #[test]
    fn a_number_that_names_the_kind_of_failure_stays() {
        differ("exit code 3", "exit code 4");
        differ("terminated by signal 6", "terminated by signal 11");
        differ("status=500", "status=200");
        differ("\"GET / HTTP/1.1\" 200 512", "\"GET / HTTP/1.1\" 503 512");
        // Only the status: the size of the answer after it is a number like any other.
        same("\"GET / HTTP/1.1\" 200 512", "\"GET / HTTP/1.1\" 200 99");
        same("code for order 17", "code for order 18");
        same("status 12345678", "status 87654321");
    }

    #[test]
    fn a_place_in_the_source_stays() {
        differ(
            "panicked at src/stock.rs:12:5:",
            "panicked at src/stock.rs:40:5:",
        );
        differ(
            "at shop.Stock.take(Stock.java:88)",
            "at shop.Stock.take(Stock.java:91)",
        );
        differ(
            "File \"/app/x.py\", line 12, in f",
            "File \"/app/x.py\", line 99, in f",
        );
        same("http://web:8080/a", "http://web:9090/a");
    }

    #[test]
    fn colours_control_characters_and_spacing_go_out() {
        same("\u{1b}[31mERROR\u{1b}[0m   boom", "ERROR boom");
        same("ERROR\tboom\r", "ERROR boom");
        assert!(!shape("a\u{202e}b\u{0}c")
            .chars()
            .any(|c| c.is_control() || c == '\u{202e}'));
        assert_eq!(printable("\u{1b}[31mred\u{1b}[0m 17"), "red 17");
    }

    #[test]
    fn a_shape_is_bounded_and_cut_on_a_character() {
        let s = shape(&"é".repeat(5000));
        assert_eq!(s.chars().count(), MAX_SHAPE_CHARS);
        assert_eq!(shape("\u{1b}["), "");
        assert_eq!(shape("\u{1b}"), "");
    }

    #[test]
    fn a_shape_of_a_shape_is_itself() {
        for line in [
            "order 17 took 3.5ms",
            "exit code 3",
            "panicked at src/stock.rs:12:5:",
            "id 6f1c1f9e-0b4e-4c3a-9d43-abcdefabcdef",
        ] {
            assert_eq!(shape(&shape(line)), shape(line), "{line}");
        }
    }

    #[test]
    fn lines_that_look_like_errors() {
        for line in [
            "thread 'main' panicked at src/x.rs:1:1:",
            "java.lang.IllegalStateException: paid twice",
            "ERROR c.s.Stock - negative",
            "fatal error: all goroutines are asleep",
            "==1==ERROR: AddressSanitizer: heap-use-after-free",
            "Assertion `x > 0' failed.",
        ] {
            assert!(looks_like_error(line), "{line}");
        }
        for line in ["started", "order 17 paid", "", "GET /items 200"] {
            assert!(!looks_like_error(line), "{line}");
        }
        // The heading over every Python traceback says that something failed, not what.
        assert!(!looks_like_error("Traceback (most recent call last):"));
    }

    #[test]
    fn a_line_of_numbers_says_nothing() {
        assert!(!says_something(&shape("17 42 0x1f")));
        assert!(!says_something(&shape("-----")));
        assert!(says_something(&shape("a 1")));
    }
}
