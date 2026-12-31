//! Parts of a line that are made anew in each trial: ids, temporary names and lengths of time.

/// A run of letters and digits this long that has both, with [`MIN_ID_DIGITS`] digits, is an id and not a word.
const MIN_ID_CHARS: usize = 12;
const MIN_ID_DIGITS: usize = 3;
/// A run of hexadecimal digits this long that has both letters and digits is an id: git shortens to seven.
const MIN_HEX_CHARS: usize = 7;
/// `Foo@7852e92`: Java's name for an object. After the sign it needs no digit.
const MIN_OBJECT_CHARS: usize = 6;
/// An id with dashes or underlines in it: this long, with small and capital letters and digits in this many places.
const MIN_KEY_CHARS: usize = 16;
const MIN_KEY_DIGIT_RUNS: usize = 3;
/// A longer one is not looked at whole: every dash in it begins another look.
const MAX_KEY_CHARS: usize = 128;
/// Letters in a row that make a word within such an id, and how much may follow them: `Step12`.
const MIN_WORD_CHARS: usize = 3;
const MAX_WORD_TAIL: usize = 3;
/// What `mktemp` and its like put after `tmp`.
const MIN_TEMP_CHARS: usize = 6;
/// The parts of a UUID, in characters.
const UUID_PARTS: [usize; 5] = [8, 4, 4, 4, 12];
/// Longest first, so that `ms` is not read as `m`.
const UNITS: [&str; 8] = ["ns", "us", "µs", "μs", "ms", "s", "m", "h"];

/// How many bytes at the start of `text` fit.
fn len_while(text: &str, fits: impl Fn(char) -> bool) -> usize {
    text.find(|c: char| !fits(c)).unwrap_or(text.len())
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn uuid_len(text: &str) -> Option<usize> {
    let total = UUID_PARTS.iter().sum::<usize>() + UUID_PARTS.len() - 1;
    let mut parts = text.get(..total)?.split('-');
    let fits = UUID_PARTS
        .iter()
        .all(|n| parts.next().is_some_and(|p| p.len() == *n && is_hex(p)));
    (fits && parts.next().is_none()).then_some(total)
}

/// `tmp.X8sKd2LqPz` or `tmpab3xk9q_`, as the name of a file.
fn temp_len(text: &str) -> Option<usize> {
    let after = text.strip_prefix("tmp")?;
    let joint = len_while(after, |c| c == '.').min(1);
    let random = len_while(&after[joint..], |c| c.is_ascii_alphanumeric() || c == '_');
    (random >= MIN_TEMP_CHARS).then_some("tmp".len() + joint + random)
}

/// The length of an id with dashes or underlines at the start of `text`.
pub(super) fn key_len(text: &str) -> Option<usize> {
    let part = |b: &u8| b.is_ascii_alphanumeric() || b"_-+=".contains(b);
    let len = text
        .bytes()
        .take(MAX_KEY_CHARS + 1)
        .take_while(part)
        .count();
    if !(MIN_KEY_CHARS..=MAX_KEY_CHARS).contains(&len) {
        return None;
    }
    let key = &text[..len];
    let has = |f: fn(&u8) -> bool| key.bytes().any(|b| f(&b));
    let digit_runs = key
        .split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .count();
    let fits = digit_runs >= MIN_KEY_DIGIT_RUNS
        && has(u8::is_ascii_lowercase)
        && has(u8::is_ascii_uppercase);
    fits.then_some(len)
}

/// The parts of an id with dashes, up to `len`, that stand before the first one with a meaning: `2026-12-30` in
/// `2026-12-30-Paid`. 0 when that one comes first. `text` is what is left of the id.
pub(super) fn meaningless_len(text: &str, len: usize) -> usize {
    let mut at = 0usize;
    for part in text[..len].split(|c: char| !c.is_ascii_alphanumeric()) {
        if is_word(part) {
            return at.saturating_sub(1);
        }
        at += part.len() + 1;
    }
    len
}

/// Whether a part of an id is a name that somebody chose, perhaps with a number after it: `OrderPaid`, `orderId`, `Step2`.
/// Most of it is runs of at least three letters, each with no capital after its first. Random letters rarely look like that.
fn is_word(part: &str) -> bool {
    let letters = len_while(part, |c| c.is_ascii_alphabetic());
    if part.len() - letters > MAX_WORD_TAIL.min(letters) {
        return false;
    }
    let word = &part[..letters];
    if word.bytes().all(|b| b.is_ascii_uppercase()) {
        return letters >= MIN_WORD_CHARS;
    }
    let mut long = 0;
    let mut run = 0;
    for (i, b) in word.bytes().enumerate() {
        run = if b.is_ascii_uppercase() { 1 } else { run + 1 };
        let ends = word
            .as_bytes()
            .get(i + 1)
            .is_none_or(u8::is_ascii_uppercase);
        if ends && run >= MIN_WORD_CHARS {
            long += run;
        }
    }
    long * 2 > letters
}

/// A random name at the start of `text`: what of it stays, and how many bytes it takes. `before` is the character ahead of it.
pub(super) fn random_part(before: Option<char>, text: &str) -> Option<(&'static str, usize)> {
    if let Some(len) = uuid_len(text) {
        return Some(("", len));
    }
    if before == Some('/') {
        if let Some(len) = temp_len(text) {
            return Some(("tmp", len));
        }
    }
    if before == Some('@') {
        let run = &text[..len_while(text, |c| c.is_ascii_alphanumeric())];
        if run.len() >= MIN_OBJECT_CHARS && is_hex(run) {
            return Some(("", run.len()));
        }
    }
    None
}

/// A run of letters and digits that is an id.
pub(super) fn is_id(run: &str) -> bool {
    if run.strip_prefix("0x").is_some_and(is_hex) {
        return true;
    }
    let digits = run.bytes().filter(u8::is_ascii_digit).count();
    let mixed = digits > 0 && digits < run.len();
    mixed
        && ((is_hex(run) && run.len() >= MIN_HEX_CHARS)
            || (run.len() >= MIN_ID_CHARS && digits >= MIN_ID_DIGITS))
}

/// The length of a time such as `3ms`, `999.1µs` or `1m3.2s` at the start of `text`.
pub(super) fn duration_len(text: &str) -> Option<usize> {
    let mut at = 0;
    loop {
        let digits = len_while(&text[at..], |c| c.is_ascii_digit());
        if digits == 0 {
            break;
        }
        let mut end = at + digits;
        if let Some(part) = text[end..].strip_prefix('.') {
            let decimals = len_while(part, |c| c.is_ascii_digit());
            end += if decimals > 0 { 1 + decimals } else { 0 };
        }
        let unit = UNITS.iter().find(|u| text[end..].starts_with(**u))?;
        at = end + unit.len();
    }
    let ends = !text[at..].starts_with(|c: char| c.is_alphanumeric());
    (at > 0 && ends).then_some(at)
}
