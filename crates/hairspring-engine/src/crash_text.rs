//! Finds what a program prints when it crashes, in the forms that its runtime or its compiler documents and prints itself (experimental).
//! No backend owns it. Only whole, exact forms at the start of a line count: a log line that talks about a panic is none, and neither is
//! one that another program has put its own words in front of. So a crash in another form is missed, and that is the safer mistake.
//!
//! | kind         | where        | form |
//! |--------------|--------------|------|
//! | Go panic     | error output | `panic: ...` or `fatal error: ...`, then `goroutine <n> [<state>]:` or `runtime stack:` |
//! | Rust panic   | error output | `thread '<name>' panicked at <file>:<line>:<column>:`, with the message on the next line; before Rust 1.73 `panicked at '<message>', <file>:<line>:<column>` |
//! | Java         | either       | `# A fatal error has been detected by the Java Runtime Environment:` |
//! | sanitisers   | error output | `==<pid>==ERROR: <Name>Sanitizer: ...`, the warnings of MemorySanitizer, ThreadSanitizer and Go's race detector, and `<file>:<line>:<column>: runtime error: ...` |
//! | assertion    | error output | `...:<line>: ...Assertion '...' failed.` of glibc and libstdc++, and `Assertion failed: ... (<file>: <function>: <line>)` of musl |
use crate::crash_checks::Check;

/// How many lines after `panic:` or `fatal error:` the first stack may come. A message of several lines and the signal come between.
const STACK_WITHIN: usize = 40;
/// How many lines the message of an older Rust panic may have.
const MESSAGE_LINES: usize = 20;
/// The most that is kept of a text, in characters.
const TEXT_CHARS: usize = 300;
const JAVA: &str = "# A fatal error has been detected by the Java Runtime Environment:";
const GO_RACE: &str = "WARNING: DATA RACE";
const GO_RACE_RULE: &str = "==================";
const SANITIZERS: [&str; 7] = [
    "AddressSanitizer",
    "HWAddressSanitizer",
    "LeakSanitizer",
    "MemorySanitizer",
    "ThreadSanitizer",
    "UndefinedBehaviorSanitizer",
    "MemTagSanitizer",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

/// One crash that a program told of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashText {
    /// The check that finds it.
    pub check: Check,
    /// The line that says it, without what differs from run to run for no reason, such as a process id. Untrusted text.
    pub text: String,
    /// The place of that line in the stream.
    pub line: usize,
}

/// Every crash that `lines` of one stream tell of, in order.
pub fn crashes_in(stream: Stream, lines: &[Vec<u8>]) -> Vec<CrashText> {
    let texts: Vec<String> = lines
        .iter()
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .collect();
    let at = |line: usize| {
        let (check, text) = match stream {
            Stream::Out => java(&texts[line])?,
            Stream::Err => crash_at(&texts, line)?,
        };
        Some(CrashText {
            check,
            text: text.chars().take(TEXT_CHARS).collect(),
            line,
        })
    };
    (0..texts.len()).filter_map(at).collect()
}

fn crash_at(lines: &[String], at: usize) -> Option<(Check, String)> {
    let line = lines[at].as_str();
    java(line)
        .or_else(|| go(lines, at).map(|t| (Check::GoPanic, t)))
        .or_else(|| rust(lines, at).map(|t| (Check::RustPanic, t)))
        .or_else(|| sanitizer(lines, at).map(|t| (Check::Sanitizer, t)))
        .or_else(|| assertion(line).map(|t| (Check::Assertion, t)))
}

fn java(line: &str) -> Option<(Check, String)> {
    (line == JAVA).then(|| {
        let text = JAVA.trim_start_matches("# ").trim_end_matches(':');
        (Check::JavaFatal, text.to_string())
    })
}

/// `7` of `7:rest`, and the rest after the colon.
fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit())?;
    (end > 0).then(|| text.split_at(end))
}

fn go(lines: &[String], at: usize) -> Option<String> {
    let line = &lines[at];
    if !line.starts_with("panic: ") && !line.starts_with("fatal error: ") {
        return None;
    }
    let after = lines.iter().skip(at + 1).take(STACK_WITHIN);
    after
        .take_while(|l| !l.starts_with("panic: "))
        .any(|l| is_go_stack(l))
        .then(|| line.clone())
}

/// `goroutine 7 [running]:`, in newer versions also `goroutine 7 gp=0xc0000061c0 m=0 mp=0x55d0c0 [running]:`.
fn is_go_stack(line: &str) -> bool {
    let is_goroutine = || {
        let (_, rest) = digits(line.strip_prefix("goroutine ")?)?;
        let (ids, state) = rest.split_once('[')?;
        let is_id = |w: &str| ["gp=", "m=", "mp="].iter().any(|p| w.starts_with(p));
        let is_right = ids.starts_with(' ') && ids.split_whitespace().all(is_id);
        (is_right && state.len() > 2 && state.ends_with("]:")).then_some(())
    };
    line == "runtime stack:" || is_goroutine().is_some()
}

/// Whether `text` is `<file>:<line>:<column>`.
fn is_place(text: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let mut parts = text.rsplitn(3, ':');
    let (column, line, file) = (parts.next(), parts.next(), parts.next());
    column.is_some_and(number) && line.is_some_and(number) && file.is_some_and(|f| !f.is_empty())
}

fn rust(lines: &[String], at: usize) -> Option<String> {
    let rest = lines[at].strip_prefix("thread '")?;
    let (name, rest) = rest.split_once("' ")?;
    // The thread's number, which newer versions print.
    let rest = match rest.strip_prefix('(') {
        Some(numbered) => digits(numbered)?.1.strip_prefix(") ")?,
        None => rest,
    };
    let what = rest.strip_prefix("panicked at ")?;
    let said = |place: &str, message: &str| match message.trim() {
        "" => format!("thread '{name}' panicked at {place}"),
        message => format!("thread '{name}' panicked at {place}: {message}"),
    };
    if let Some(place) = what.strip_suffix(':').filter(|p| is_place(p)) {
        return Some(said(place, lines.get(at + 1).map_or("", String::as_str)));
    }
    let message = what.strip_prefix('\'')?;
    let ends_here = |l: &str| {
        let (before, place) = l.rsplit_once("', ")?;
        is_place(place).then(|| (before.to_string(), place.to_string()))
    };
    if let Some((message, place)) = ends_here(message) {
        return Some(said(&place, &message));
    }
    let mut more = lines.iter().skip(at + 1).take(MESSAGE_LINES);
    let (_, place) = more.find_map(|l| ends_here(l))?;
    Some(said(&place, message))
}

fn sanitizer(lines: &[String], at: usize) -> Option<String> {
    let line = lines[at].as_str();
    if line == GO_RACE {
        let has_rule = at > 0 && lines[at - 1] == GO_RACE_RULE;
        return has_rule.then(|| GO_RACE.to_string());
    }
    let names = |text: &str, of: &[&str]| {
        of.iter()
            .any(|n| text.strip_prefix(n).is_some_and(|r| r.starts_with(": ")))
    };
    if let Some((_, rest)) = line.strip_prefix("==").and_then(digits) {
        let rest = rest.strip_prefix("==")?;
        let error = rest.strip_prefix("ERROR: ");
        let warning = rest.strip_prefix("WARNING: ");
        let is_one = error.is_some_and(|t| names(t, &SANITIZERS))
            || warning.is_some_and(|t| names(t, &["MemorySanitizer"]));
        return error.or(warning).filter(|_| is_one).map(String::from);
    }
    if let Some(text) = line.strip_prefix("WARNING: ") {
        let (text, pid) = text.rsplit_once(" (pid=")?;
        let is_pid = digits(pid).is_some_and(|(_, rest)| rest == ")");
        return (is_pid && names(text, &["ThreadSanitizer"])).then(|| text.to_string());
    }
    let (place, _) = line.split_once(": runtime error: ")?;
    (is_place(place) && !place.contains(' ')).then(|| line.to_string())
}

fn assertion(line: &str) -> Option<String> {
    if let Some(rest) = line.strip_prefix("Assertion failed: ") {
        let (_, place) = rest.strip_suffix(')')?.rsplit_once(" (")?;
        let parts: Vec<&str> = place.rsplitn(3, ": ").collect();
        let [number, _, file] = parts[..] else {
            return None;
        };
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        return (is_number && !file.is_empty()).then(|| line.to_string());
    }
    line.strip_suffix("' failed.")?;
    let (before, _) = line
        .split_once("Assertion `")
        .or_else(|| line.split_once("Assertion '"))?;
    // `program: file.c:12: function: `; the program and the function may be missing.
    let parts: Vec<&str> = before.strip_suffix(": ")?.split(": ").collect();
    let has_place = parts.iter().any(|p| {
        let place = p.rsplit_once(':');
        place.is_some_and(|(file, line)| {
            !file.is_empty() && !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())
        })
    });
    has_place.then(|| line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(stream: Stream, text: &str) -> Vec<(Check, String)> {
        let lines: Vec<Vec<u8>> = text.split('\n').map(|l| l.as_bytes().to_vec()).collect();
        let found = crashes_in(stream, &lines).into_iter();
        found.map(|c| (c.check, c.text)).collect()
    }

    fn one(text: &str, check: Check, says: &str) {
        assert_eq!(
            found(Stream::Err, text),
            [(check, says.to_string())],
            "{text}"
        );
        if check != Check::JavaFatal {
            assert!(found(Stream::Out, text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_go_program_that_panics_is_found_with_its_stack_and_not_without() {
        let boom = "panic: boom\n\ngoroutine 1 [running]:\nmain.main()\n\t/a/main.go:4 +0x18\nexit status 2";
        one(boom, Check::GoPanic, "panic: boom");
        one(
            "panic: runtime error: invalid memory address or nil pointer dereference\n[signal SIGSEGV: segmentation violation code=0x1 addr=0x0 pc=0x4]\n\ngoroutine 34 gp=0xc0000061c0 m=0 mp=0x55d0c0 [running]:",
            Check::GoPanic,
            "panic: runtime error: invalid memory address or nil pointer dereference",
        );
        one(
            "fatal error: all goroutines are asleep - deadlock!\n\ngoroutine 1 [chan receive]:",
            Check::GoPanic,
            "fatal error: all goroutines are asleep - deadlock!",
        );
        one(
            "fatal error: concurrent map writes\n\nruntime stack:\nruntime.throw",
            Check::GoPanic,
            "fatal error: concurrent map writes",
        );
        // A panic in a panic is one crash, and its last line is the one before the stack.
        one(
            "panic: first\n\tpanic: second\n\ngoroutine 1 [running]:",
            Check::GoPanic,
            "panic: first",
        );
    }

    #[test]
    fn a_rust_panic_is_found_in_the_forms_of_each_version() {
        let says = "thread 'main' panicked at src/main.rs:2:5: boom";
        for text in [
            "thread 'main' panicked at src/main.rs:2:5:\nboom\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
            "thread 'main' (4711) panicked at src/main.rs:2:5:\nboom",
            "thread 'main' panicked at 'boom', src/main.rs:2:5",
            "thread 'main' panicked at 'boom\nand more', src/main.rs:2:5",
        ] {
            one(text, Check::RustPanic, says);
        }
        one(
            "thread '<unnamed>' panicked at /rustc/90b35a/library/core/src/option.rs:9:1:",
            Check::RustPanic,
            "thread '<unnamed>' panicked at /rustc/90b35a/library/core/src/option.rs:9:1",
        );
    }

    #[test]
    fn a_java_machine_that_dies_is_found_in_either_stream() {
        let text = "#\n# A fatal error has been detected by the Java Runtime Environment:\n#\n#  SIGSEGV (0xb) at pc=0x00007f, pid=1, tid=9";
        let says = "A fatal error has been detected by the Java Runtime Environment";
        one(text, Check::JavaFatal, says);
        assert_eq!(found(Stream::Out, text).len(), 1);
    }

    #[test]
    fn a_sanitizers_report_is_found_without_its_process_id() {
        for (text, says) in [
            (
                "==7==ERROR: AddressSanitizer: heap-use-after-free on address 0x602 at pc 0x4",
                "AddressSanitizer: heap-use-after-free on address 0x602 at pc 0x4",
            ),
            (
                "==12==ERROR: LeakSanitizer: detected memory leaks",
                "LeakSanitizer: detected memory leaks",
            ),
            (
                "==1==WARNING: MemorySanitizer: use-of-uninitialized-value",
                "MemorySanitizer: use-of-uninitialized-value",
            ),
            (
                "==================\nWARNING: ThreadSanitizer: data race (pid=31)",
                "ThreadSanitizer: data race",
            ),
            (
                "==================\nWARNING: DATA RACE\nRead at 0x00c",
                GO_RACE,
            ),
            (
                "src/a.c:3:9: runtime error: signed integer overflow: 2147483647 + 1",
                "src/a.c:3:9: runtime error: signed integer overflow: 2147483647 + 1",
            ),
        ] {
            one(text, Check::Sanitizer, says);
        }
    }

    #[test]
    fn a_failed_assertion_of_a_c_or_cpp_library_is_found() {
        for text in [
            "server: src/a.c:12: main: Assertion `n > 0' failed.",
            "a.c:12: Assertion `n > 0' failed.",
            "server: src/a.cc:12: int f(std::string, int): Assertion `a == \"x: y\"' failed.",
            "/usr/include/c++/13/bits/stl_vector.h:1125: constexpr T& std::vector<T>::operator[](size_type): Assertion '__n < this->size()' failed.",
            "Assertion failed: n > 0 (src/a.c: main: 12)",
        ] {
            one(text, Check::Assertion, text);
        }
    }

    /// Lines that programs print in all health. Each of them was made from a form above with one thing missing or another thing in front.
    #[test]
    fn what_only_talks_about_a_crash_is_none() {
        for text in [
            "panic: boom",
            "panic: boom\nall is well again\ngoroutine pool started",
            "fatal error: could not open the file, going on without it",
            "2026/01/01 00:00:00 panic: boom\n\ngoroutine 1 [running]:",
            "http: panic serving 10.77.0.2:4000: boom\ngoroutine 34 [running]:",
            " panic: boom\n\ngoroutine 1 [running]:",
            "goroutine 1 [running]:",
            "panic: boom\ngoroutine x [running]:\ngoroutine 1 running:\ngoroutine 1 with [brackets]:",
            "thread 'main' panicked",
            "thread 'main' panicked at the disco",
            "thread 'main' panicked at noon:\nboom",
            "INFO thread 'main' panicked at src/main.rs:2:5:",
            "the thread 'main' panicked at src/main.rs:2:5:",
            "A fatal error has been detected by the Java Runtime Environment:",
            "# A fatal error has been detected by the Java Runtime Environment",
            "==7==AddressSanitizer: libc interceptors initialized",
            "==7==ERROR: AddressSanitizer failed to allocate 0x1000 bytes",
            "==7==ERROR: SomeSanitizer: x",
            "==7==WARNING: AddressSanitizer: x",
            "==7==ERROR: ",
            "==x==ERROR: AddressSanitizer: x",
            "ERROR: AddressSanitizer: x",
            "WARNING: ThreadSanitizer: data race",
            "WARNING: DATA RACE",
            "WARNING: something else (pid=3)",
            "a: runtime error: x",
            "at 10:11:12: runtime error: x",
            "web at 10:11:12: runtime error: x",
            "Assertion failed: n > 0",
            "Assertion failed: n > 0 (again)",
            "Assertion `x' failed.",
            "test one: Assertion 'x' failed.",
            "a.c:12: main: Assertion `n > 0' failed. Going on.",
            "",
        ] {
            assert!(found(Stream::Err, text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_stack_far_away_or_of_another_panic_is_not_its_own() {
        let far = format!("panic: boom\n{}goroutine 1 [running]:", "x\n".repeat(60));
        assert!(found(Stream::Err, &far).is_empty());
        let next = "panic: said in a log\npanic: boom\n\ngoroutine 1 [running]:";
        assert_eq!(
            found(Stream::Err, next),
            [(Check::GoPanic, "panic: boom".into())]
        );
    }

    #[test]
    fn a_very_long_line_is_cut_and_any_bytes_are_read() {
        let mut line = b"a.c:1: main: Assertion `".to_vec();
        line.extend(vec![0xff; 5000]);
        line.extend(b"' failed.");
        let found = crashes_in(Stream::Err, &[line]);
        assert_eq!(found[0].text.chars().count(), TEXT_CHARS);
    }
}
