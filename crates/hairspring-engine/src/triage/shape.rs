//! The shape of a line of output: the line without the parts that change from one trial to the next.
use super::random::{duration_len, is_id, key_len, meaningless_len, random_part};
use hairspring_core::environment::is_unsafe_display_char;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Longest shape that is kept as text, in characters. A longer one ends in a number worked out from the rest of it.
pub const MAX_SHAPE_CHARS: usize = 300;

/// Longest number kept because of the word before it. Database errors and SQLSTATE codes have up to five digits.
const MAX_NAMED_DIGITS: usize = 5;
const MIN_DATABASE_DIGITS: usize = 3;
const HTTP_STATUS_DIGITS: usize = 3;
const SQLSTATE_CHARS: usize = 5;
const MAX_LINE_NUMBER_DIGITS: usize = 6;

/// What stands for a number, a time, an address or an id.
const MARK: char = '#';

/// A number after one of these words says what kind of failure it was, or where, so it stays.
const NAMING_WORDS: [&str; 15] = [
    "status",
    "code",
    "exit",
    "signal",
    "errno",
    "line",
    "response",
    "exitcode",
    "exitstatus",
    "statuscode",
    "httpstatus",
    "errorcode",
    "errcode",
    "returncode",
    "retcode",
];
/// `ORA-00060`: the number after the dash is the error.
const ORACLE_WORDS: [&str; 3] = ["ORA", "TNS", "PLS"];
/// `E11000`, `TS2304`: these letters and four or five digits are the name of an error.
const CODE_LETTERS: [&str; 3] = ["E", "TS", "CS"];
/// File endings after which `:12` is a line of source.
const SOURCE_ENDINGS: [&str; 40] = [
    "rs", "go", "java", "kt", "scala", "groovy", "clj", "py", "js", "jsx", "mjs", "cjs", "ts",
    "tsx", "vue", "svelte", "c", "cc", "cpp", "cxx", "h", "hpp", "hxx", "m", "mm", "swift", "cs",
    "fs", "vb", "rb", "php", "pl", "lua", "sh", "ex", "exs", "erl", "hs", "dart", "zig",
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
    /// `ERROR 1213 (40001)`: a number of three to five digits is the error if a colon or a bracket follows.
    DatabaseError,
    /// Five letters or digits that are a SQLSTATE.
    SqlState,
    /// `ORA-00060`.
    Oracle,
    /// `HTTP/1.1 503`: the first number of three digits is the status.
    Http,
    /// Right after a source file's name and a colon.
    SourceLine,
}

impl Next {
    /// What a word makes of the number after it. `rest` is the text after the word, `before` the word ahead of it.
    fn after_word(word: &str, rest: &str, before: &str, follows_dot: bool) -> Next {
        if follows_dot && rest.starts_with(':') && SOURCE_ENDINGS.contains(&word) {
            return Next::SourceLine;
        }
        if ORACLE_WORDS.contains(&word) && rest.starts_with('-') {
            return Next::Oracle;
        }
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            // Not `http://`: an address has numbers of three digits too.
            "http" if rest.starts_with('/') => Next::Http,
            "http" if rest.starts_with(' ') => Next::Named,
            "sqlstate" => Next::SqlState,
            "error" if before.eq_ignore_ascii_case("os") => Next::Named,
            "error" => Next::DatabaseError,
            w if NAMING_WORDS.contains(&w) => Next::Named,
            _ => Next::Plain,
        }
    }

    /// What is left of it after a character that is no letter or digit.
    fn after_char(self, c: char) -> Next {
        match self {
            Next::SourceLine if c != ':' => Next::Plain,
            Next::Oracle if c != '-' => Next::Plain,
            other => other,
        }
    }

    /// Whether this number stays, and what the one after it would mean.
    fn number(self, digits: &str, rest: &str) -> (bool, Next) {
        let len = digits.len();
        match self {
            Next::Plain => (false, Next::Plain),
            Next::Named => (len <= MAX_NAMED_DIGITS, Next::Plain),
            Next::DatabaseError => {
                let state = rest.starts_with(" (") || rest.starts_with('(');
                let keep = (MIN_DATABASE_DIGITS..=MAX_NAMED_DIGITS).contains(&len)
                    && (state || rest.starts_with(':'));
                match keep && state {
                    true => (true, Next::SqlState),
                    false => (keep, Next::Plain),
                }
            }
            Next::SqlState => (len == SQLSTATE_CHARS, Next::Plain),
            Next::Oracle => (len <= MAX_NAMED_DIGITS, Next::Plain),
            // `HTTP/1.1`: the version is not the status, so the wait for one goes on.
            Next::Http if len == HTTP_STATUS_DIGITS => (true, Next::Plain),
            Next::Http => (false, Next::Http),
            // A column may follow a line.
            Next::SourceLine => (len <= MAX_LINE_NUMBER_DIGITS, Next::SourceLine),
        }
    }
}

/// Whether a word is itself the name of an error.
fn is_code(word: &str, next: Next) -> bool {
    let in_capitals = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
    if next == Next::SqlState && word.len() == SQLSTATE_CHARS && word.chars().all(in_capitals) {
        return true;
    }
    let letters = word.trim_end_matches(|c: char| c.is_ascii_digit());
    CODE_LETTERS.contains(&letters) && matches!(word.len() - letters.len(), 4 | 5)
}

/// The shape being built.
#[derive(Default)]
struct Builder {
    out: String,
}

impl Builder {
    /// Adds the mark of a number. Numbers joined by `.`, `:` or a comma are one: a time, an address, a decimal, a list of any
    /// length. So is a number with its sign.
    fn mark(&mut self) {
        let signed = self.out.strip_suffix(['-', '+']).is_some_and(|before| {
            let c = before.chars().next_back();
            c.is_none_or(|c| c == ' ' || "([{<=:,".contains(c))
        });
        if signed {
            self.out.pop();
        }
        for join in [".", ":", ",", ", "] {
            if self
                .out
                .strip_suffix(join)
                .is_some_and(|b| b.ends_with(MARK))
            {
                self.out.truncate(self.out.len() - join.len());
                return;
            }
        }
        if !self.out.ends_with(MARK) {
            self.out.push(MARK);
        }
    }

    /// Adds a run with letters and digits, its digits marked.
    fn mixed(&mut self, run: &str) {
        for c in run.chars() {
            match c.is_ascii_digit() {
                true => self.mark(),
                false => self.out.push(c),
            }
        }
    }

    /// The text, or for a long one its start and a number that stands for the rest, so that two long lines which differ late
    /// stay two.
    fn bounded(self) -> String {
        let Some((cut, _)) = self.out.char_indices().nth(MAX_SHAPE_CHARS) else {
            return self.out;
        };
        let mut rest = DefaultHasher::new();
        self.out[cut..].hash(&mut rest);
        format!("{}~{:016x}", &self.out[..cut], rest.finish())
    }
}

/// The line without colours, numbers, times, addresses and ids. A number stays where it says what failed or where: an exit
/// code, a signal, an HTTP status, the code of a database error, a line of source.
pub fn shape(line: &str) -> String {
    let text = printable(line);
    let mut b = Builder::default();
    let mut next = Next::Plain;
    let mut word = "";
    let mut rest = text.as_str();
    let mut before: Option<char> = None;
    // Bytes left of an id with dashes. The names in it stay.
    let mut key = 0;
    while let Some(c) = rest.chars().next() {
        // Ids and times begin where a word would.
        let starts = !before.is_some_and(|c| c.is_ascii_alphanumeric());
        let mut random = random_part(before, rest).filter(|_| starts);
        if starts && random.is_none() {
            if key == 0 {
                key = key_len(rest).unwrap_or(0);
            }
            let len = meaningless_len(rest, key);
            random = (len > 0).then_some(("", len));
        }
        let time = duration_len(rest).filter(|_| starts);
        let taken = if let Some((kept, len)) = random {
            b.out.push_str(kept);
            b.mark();
            next = Next::Plain;
            len
        } else if let Some(len) = time {
            b.mark();
            b.out.push('s');
            next = Next::Plain;
            len
        } else if !c.is_ascii_alphanumeric() {
            b.out.push(c);
            next = next.after_char(c);
            c.len_utf8()
        } else {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric());
            let (run, after) = rest.split_at(end.unwrap_or(rest.len()));
            if run.bytes().all(|b| b.is_ascii_digit()) {
                let (keep, then) = next.number(run, after);
                match keep {
                    true => b.out.push_str(run),
                    false => b.mark(),
                }
                next = then;
            } else if is_code(run, next) {
                b.out.push_str(run);
                next = Next::Plain;
            } else if is_id(run) {
                b.mark();
                next = Next::Plain;
            } else {
                next = Next::after_word(run, after, word, b.out.ends_with('.'));
                b.mixed(run);
                word = run;
            }
            run.len()
        };
        key = key.saturating_sub(taken);
        before = rest[..taken].chars().next_back();
        rest = &rest[taken..];
    }
    b.bounded()
}

/// Whether a line reads like a report of something wrong. Only a reason to look at it first: programs print such lines about
/// things they have dealt with.
pub fn looks_like_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    ERROR_WORDS.iter().any(|w| lower.contains(w))
}

/// Whether a shape has a word in it. A line of numbers or a ruler does not tell two trials apart.
pub fn says_something(shape: &str) -> bool {
    shape.chars().any(char::is_alphabetic)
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
    fn a_name_in_an_id_stays() {
        assert_eq!(
            shape("ERROR OrderPaid-2026-12-30 lost"),
            "ERROR OrderPaid-# lost"
        );
        differ(
            "ERROR OrderPaid-2026-12-30 lost",
            "ERROR StockLost-2026-12-30 lost",
        );
        same(
            "ERROR OrderPaid-2026-12-30 lost",
            "ERROR OrderPaid-2027-01-02 lost",
        );
        differ("OrderService-7f3-2-1 down", "StockService-7f3-2-1 down");
        same("OrderService-7f3-2-1 down", "OrderService-9a10-14-3 down");
        differ(
            "Worker-1-Order-17-Paid-3 failed",
            "Worker-1-Order-17-Lost-3 failed",
        );
        differ(
            "orderId=17_qty=3_step=2 paid",
            "stockId=17_qty=3_step=2 paid",
        );
        same(
            "orderId=17_qty=3_step=2 paid",
            "orderId=4_qty=11_step=5 paid",
        );
        differ("Phase1-Step2-Checkout3", "Phase1-Step2-Refund3");
        differ("in Test1_Case2_Pay3x", "in Test1_Case2_Ship3x");
        differ("panic in TestPay_1_2_3", "panic in TestShip_1_2_3");
    }

    #[test]
    fn an_id_with_dashes_and_no_name_goes_out_whole() {
        same(
            "token aB3-x9_Kq72Zt-81mQ gone",
            "token 7Hc2_pQ41-Zk9wR3x-Lt0 gone",
        );
        same(
            "token -aB3x9_Kq72Zt81mQ gone",
            "token 7Hc2pQ41Zk9wR3xLt0aB gone",
        );
    }

    #[test]
    fn ids_go_out() {
        same(
            "request 6f1c1f9e-0b4e-4c3a-9d43-abcdefabcdef failed",
            "request 00000000-1111-2222-3333-444444444444 failed",
        );
        same("object at 0x7ffe12", "object at 0xdeadbeef");
        same("commit 9f16697ab", "commit c71c6cb2");
        same("commit 12345678", "commit c71c6cb2");
        same("commit 9f16697", "commit c71c6cb");
        same("Foo@7852e92", "Foo@1b6d3586");
        same("Foo@abcdefa", "Foo@123456");
        same("in /tmp/tmp.X8sKd2LqPz", "in /tmp/tmp.aQ19vbNNxk");
        same("in /tmp/tmpab3xk9q_/log", "in /tmp/tmpq_xx01zz/log");
        same("key V1StGXR8_Z5jdHi6B-myT", "key 9aKd-2Lq7Pz_0Xc4VbnQ1");
        same(
            "session kQ9zX2pLw4Tr closed",
            "session 7YbT31mmNvc0aa closed",
        );
    }

    #[test]
    fn words_stay() {
        differ("order 17 paid", "order 17 refunded");
        differ("in /tmp/app.sock", "in /tmp/web.sock");
        differ("OrderService-instance-123", "StockService-instance-123");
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
        same("status 1234567", "status 7654321");
    }

    #[test]
    fn a_word_that_only_ends_like_a_naming_word_keeps_no_number() {
        same("deadline 17 passed", "deadline 18 passed");
        same("pipeline 42", "pipeline 43");
        same("offline 12", "offline 13");
        same("barcode 123", "barcode 124");
        for (a, b) in [
            ("exitcode 3", "exitcode 4"),
            ("exitCode: 3", "exitCode: 4"),
            ("status_code=500", "status_code=404"),
            ("unexpected response 500", "unexpected response 404"),
        ] {
            differ(a, b);
        }
    }

    #[test]
    fn the_code_of_a_database_or_system_error_stays() {
        for (a, b) in [
            ("ORA-00060: x", "ORA-00001: x"),
            ("ERROR 1213 (40001): x", "ERROR 1062 (23000): x"),
            ("Error 1213: x", "Error 1062: x"),
            ("SQLSTATE: 40001", "SQLSTATE: 23505"),
            ("SQLSTATE[HY000] x", "SQLSTATE[HY001] x"),
            ("(SQLSTATE 40P01)", "(SQLSTATE 55P03)"),
            ("ERROR 1000 (40001)", "ERROR 1000 (23000)"),
            ("error code 1205", "error code 2627"),
            ("E11000 duplicate key", "E11600 duplicate key"),
            ("No space left (os error 28)", "No space left (os error 5)"),
        ] {
            differ(a, b);
        }
        // Without a colon or a bracket after it, it is as likely a count.
        same("error 17 orders lost", "error 4211 orders lost");
        same("took ORA 17", "took ORA 18");
    }

    #[test]
    fn an_address_after_http_is_no_status() {
        same("http://10.0.0.101/a", "http://10.0.0.7/a");
        same("https://10.0.0.101:80", "https://10.0.0.7:80");
        differ("HTTP 503", "HTTP 404");
        differ("HTTP/2 503", "HTTP/2 404");
    }

    #[test]
    fn a_time_is_the_same_in_every_unit() {
        same("took 999.1µs", "took 1.2ms");
        same("took 59.1s", "took 1m3.2s");
        same("took 3ms", "took 2h");
        differ("took 3 ms", "took 3 orders");
        assert_eq!(shape("3rd try"), "#rd try");
    }

    #[test]
    fn a_sign_and_the_length_of_a_list_go_out() {
        same("stock is -1", "stock is 1");
        same("stock=-1", "stock=1");
        same("ids [1, 2, 3]", "ids [1, 2]");
        same("ids [1,-2,3]", "ids [7]");
        differ("a-1", "a 1");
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
        differ("at view.swift:12:5", "at view.swift:40:5");
        differ("at Cart.jsx:12", "at Cart.jsx:40");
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
        assert_eq!(s.chars().count(), MAX_SHAPE_CHARS + 17);
        assert_eq!(shape("\u{1b}["), "");
        assert_eq!(shape("\u{1b}"), "");
    }

    #[test]
    fn long_lines_that_differ_late_stay_apart() {
        let long = |end: &str| format!("{{\"fields\":\"{}\",\"msg\":\"{end}\"}}", "x ".repeat(400));
        differ(&long("paid twice"), &long("lost"));
        same(&long("order 17 lost"), &long("order 4 lost"));
    }

    #[test]
    fn a_line_made_to_be_slow_is_not() {
        let began = std::time::Instant::now();
        for part in ["-", "1s", "a-1B", "/tmp", "0-", "@", "1.", "#, "] {
            shape(&part.repeat(200_000));
        }
        assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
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
