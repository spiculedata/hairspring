//! The output of a program that runs inside this process (a WebAssembly module, a model): captured in bounded room, turned into the
//! record of [`crate::kept_output`], and held within what one run may keep.
use crate::head_tail::HeadTail;
use crate::kept_output::{put_stream, INCOMPLETE_KEY, MAX_OUTPUT_JSON_BYTES, OUTPUT_STREAM_BYTES};
use crate::sweep::MAX_KEPT_BYTES_IN_MEMORY;
use crate::trial_log::TrialReport;

/// A program's only stream, captured while it ran with at most [`OUTPUT_STREAM_BYTES`], for a backend whose program has no other.
#[derive(Debug, Clone)]
pub struct Captured {
    text: HeadTail,
    /// As [`Printed::incomplete`].
    pub incomplete: bool,
}

impl Default for Captured {
    fn default() -> Self {
        Captured {
            text: HeadTail::new(OUTPUT_STREAM_BYTES),
            incomplete: false,
        }
    }
}

impl Captured {
    pub fn line(&mut self, text: &[u8]) {
        self.text.push(text);
        self.text.push(b"\n");
    }

    /// The record of a trial that printed this to standard output and nothing to standard error.
    pub fn output_json(&self) -> String {
        let mut limit = OUTPUT_STREAM_BYTES;
        loop {
            let mut record = serde_json::json!({});
            put_stream(
                &mut record,
                "stdout",
                self.text.within(limit),
                self.incomplete,
            );
            record["stderr"] = "".into();
            if self.incomplete {
                record[INCOMPLETE_KEY] = true.into();
            }
            let text = record.to_string();
            if text.len() <= MAX_OUTPUT_JSON_BYTES || limit == 0 {
                return text;
            }
            limit /= 2;
        }
    }
}

/// What a run may still keep of its trials. It holds its records until it ends, so past [`MAX_KEPT_BYTES_IN_MEMORY`] a record has no
/// detail and no output, and says that they were dropped.
#[derive(Debug, Default)]
pub struct Allowance {
    used: u64,
}

impl Allowance {
    pub fn keep(&mut self, row: TrialReport) -> TrialReport {
        let len = |t: &Option<String>| t.as_ref().map_or(0, String::len) as u64;
        let with = self.used + len(&row.detail) + len(&row.output);
        if with > MAX_KEPT_BYTES_IN_MEMORY {
            return TrialReport {
                detail: None,
                output: None,
                kept_dropped: true,
                ..row
            };
        }
        self.used = with;
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output_record::{read, STREAMS};

    #[test]
    fn what_was_captured_makes_a_record_that_fits_and_can_be_read() {
        let mut out = Captured::default();
        out.line(b"FIRST");
        for _ in 0..3000 {
            out.line(&[1u8; 99]);
        }
        out.line(b"LAST");
        let text = out.output_json();
        assert!(text.len() <= MAX_OUTPUT_JSON_BYTES, "{}", text.len());
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let stdout = v["stdout"].as_str().unwrap();
        assert!(stdout.starts_with("FIRST\n") && stdout.ends_with("\nLAST\n"));
        let marker = format!("\n[... {} bytes omitted ...]\n", v["stdout_omitted_bytes"]);
        let kept = stdout.len() - marker.len();
        assert_eq!(v["stdout_omitted_bytes"], 6 + 3000 * 100 + 5 - kept as u64);
        assert!(read(text.as_bytes(), &STREAMS).is_some());
    }

    #[test]
    fn nothing_printed_is_an_empty_output_and_not_a_missing_one() {
        let text = Captured::default().output_json();
        assert_eq!(text, r#"{"stderr":"","stdout":""}"#);
    }
}
