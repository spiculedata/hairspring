//! The size and mode of a folder in memory, in the two ways a Compose file can write them.
use serde_json::Value;

/// One of the texts in `tmpfs`: `/run` or `/run:size=64m,mode=1777`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Written<'a> {
    pub(crate) path: &'a str,
    /// None when it is not limited.
    pub(crate) bytes: Option<u64>,
    pub(crate) mode: Option<u32>,
    pub(crate) read_only: bool,
    /// It has an option other than `ro`, a size in bytes and a mode.
    pub(crate) has_more: bool,
}

fn mode_of(digits: &str) -> Option<u32> {
    u32::from_str_radix(digits, 8).ok().filter(is_mode)
}

fn is_mode(mode: &u32) -> bool {
    *mode <= 0o7777
}

/// `64m`, as the kernel reads it. A share of the memory (`50%`) is none: it would be of another machine.
fn size_of(text: &str) -> Option<u64> {
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let shift = match text[digits.len()..].to_ascii_lowercase().as_str() {
        "" => 0,
        "k" => 10,
        "m" => 20,
        "g" => 30,
        "t" => 40,
        _ => return None,
    };
    digits.parse::<u64>().ok()?.checked_mul(1 << shift)
}

fn limit(bytes: u64) -> Option<u64> {
    (bytes > 0).then_some(bytes)
}

pub(crate) fn short(entry: &str) -> Written<'_> {
    let (path, options) = entry.split_once(':').unwrap_or((entry, ""));
    let mut written = Written {
        path,
        ..Written::default()
    };
    for option in options.split(',').filter(|o| !o.is_empty() && *o != "rw") {
        let (name, value) = option.split_once('=').unwrap_or((option, ""));
        match (name, size_of(value), mode_of(value)) {
            ("ro", ..) => written.read_only = true,
            ("size", Some(bytes), _) => written.bytes = limit(bytes),
            ("mode", _, Some(mode)) => written.mode = Some(mode),
            _ => written.has_more = true,
        }
    }
    written
}

/// The `tmpfs` of a mount in the long form. None when it is not in a form this command knows.
pub(crate) fn long(options: &Value) -> Option<(Option<u64>, Option<u32>)> {
    let bytes = match &options["size"] {
        Value::Null => None,
        Value::String(digits) => limit(digits.parse().ok()?),
        size => limit(size.as_u64()?),
    };
    let mode = match &options["mode"] {
        Value::Null => None,
        mode => Some(u32::try_from(mode.as_u64()?).ok().filter(is_mode)?),
    };
    Some((bytes, mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_short_form_is_read_as_the_kernel_reads_it() {
        let read = |entry| {
            let w = short(entry);
            (w.path, w.bytes, w.mode, w.has_more)
        };
        assert_eq!(read("/run"), ("/run", None, None, false));
        let both = ("/run", Some(64 << 20), Some(0o1777), false);
        assert_eq!(read("/run:size=64m,mode=1777"), both);
        assert_eq!(read("/a:rw,size=7"), ("/a", Some(7), None, false));
        assert_eq!(read("/a:size=2G").1, Some(2 << 30));
        assert_eq!(read("/a:size=0"), ("/a", None, None, false));
        for more in ["size=50%", "uid=5", "noexec", "mode=9", "size=99999999999t"] {
            let entry = format!("/a:{more}");
            let written = short(&entry);
            assert!(written.has_more, "{more}");
            assert_eq!((written.bytes, written.mode), (None, None), "{more}");
        }
    }

    #[test]
    fn the_long_form_is_read_as_docker_prints_it() {
        let both = json!({"size": "10485760", "mode": 1016});
        assert_eq!(long(&both), Some((Some(10 << 20), Some(0o1770))));
        assert_eq!(long(&json!({})), Some((None, None)));
        assert_eq!(long(&json!({"size": 5})), Some((Some(5), None)));
        assert_eq!(long(&json!({"size": "x"})), None);
        assert_eq!(long(&json!({"mode": 4096})), None);
    }
}
