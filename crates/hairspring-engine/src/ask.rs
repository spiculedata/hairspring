//! One command run, or one file read out, in a copy of a finished trial's machine at a chosen moment (experimental): what is asked
//! for, and what came back. It is an experiment and never a result: nothing here is serialised, so it cannot reach a job, a worker,
//! the HTTP API or the store.
use hairspring_core::environment::is_unsafe_display_char;
use hairspring_core::faults::MAX_SERVICES;
use std::fmt::Write;

/// The width of the field the machine is given.
pub const FIELD_BYTES: usize = 8192;
pub const MAX_ARGS: usize = 64;
pub const MAX_TIME_MS: u32 = 10_000;
pub const MAX_OUTPUT_BYTES: u32 = 256 * 1024;
pub const MAX_FILE_BYTES: u32 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// The program and its arguments.
    Run(Vec<String>),
    /// The absolute path of a file in the guest.
    Copy(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub what: What,
    /// In which service, by its name: for a target that starts several, and only for one.
    pub service: Option<String>,
    /// How long it may take, in the guest's time.
    pub time_ms: u32,
    /// How many bytes a command may write, or how long the file may be.
    pub limit: u32,
}

impl Ask {
    /// What is wrong with the request, as far as that can be seen without its target.
    pub fn check(&self) -> Result<(), String> {
        let longest = self.service.as_ref().map(|_| MAX_SERVICES - 1);
        self.field(longest).map(|_| ())
    }

    /// The number of the named service among `services`, the names a target starts in their order. Those of one program are none.
    pub fn place(&self, services: &[String]) -> Result<Option<usize>, String> {
        let Some(name) = &self.service else {
            return match services {
                [] => Ok(None),
                _ => Err(format!(
                    "the target has several services: name the one to use, {}",
                    listed(services)
                )),
            };
        };
        if services.is_empty() {
            return Err("the target is one program and has no services: do not name one".into());
        }
        // The name that was asked for is not repeated: it can be any text.
        let place = services.iter().position(|s| s == name);
        place.map(Some).ok_or_else(|| {
            format!(
                "the target has no service of that name. It has {}",
                listed(services)
            )
        })
    }

    /// The field, with the number of the service, or what is wrong with the request. The guest reads the same form
    /// (`guest/dhyve/src/hs_ask.h`) and refuses any other.
    pub fn field(&self, service: Option<usize>) -> Result<String, String> {
        if !(1..=MAX_TIME_MS).contains(&self.time_ms) {
            return Err(format!("the time limit must be from 1 to {MAX_TIME_MS} ms"));
        }
        let mut text = String::from("hs-ask 1\n");
        if let Some(number) = service {
            let _ = writeln!(text, "service {number}");
        }
        let max = match &self.what {
            What::Run(args) => {
                if args.first().is_none_or(String::is_empty) {
                    return Err("say which command to run".into());
                }
                if args.len() > MAX_ARGS {
                    return Err(format!("a command can have at most {MAX_ARGS} words"));
                }
                text.push_str("run\n");
                for arg in args {
                    let _ = writeln!(text, "arg {}", word(arg)?);
                }
                MAX_OUTPUT_BYTES
            }
            What::Copy(path) => {
                if !path.starts_with('/') {
                    return Err(
                        "the path of the file in the guest must be absolute (start with `/`)"
                            .into(),
                    );
                }
                let _ = writeln!(text, "copy {}", word(path)?);
                MAX_FILE_BYTES
            }
        };
        if !(1..=max).contains(&self.limit) {
            return Err(format!("the size limit must be from 1 to {max} bytes"));
        }
        let _ = write!(text, "time {}\noutput {}\nend\n", self.time_ms, self.limit);
        if text.len() > FIELD_BYTES {
            return Err("the command is too long to give to the guest".into());
        }
        Ok(format!("{text:<FIELD_BYTES$}"))
    }
}

fn listed(services: &[String]) -> String {
    let names: Vec<String> = services.iter().map(|s| format!("`{s}`")).collect();
    names
        .join(", ")
        .chars()
        .map(|c| if is_unsafe_display_char(c) { '?' } else { c })
        .collect()
}

/// `%XX` for every byte that is not plain. There is one way to write a word.
fn word(text: &str) -> Result<String, String> {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            0 => return Err("a word cannot hold a NUL byte".into()),
            b if b.is_ascii_alphanumeric() || b"._/:=,@+-".contains(&b) => out.push(char::from(b)),
            b => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    Ok(out)
}

/// One line a command wrote, as the guest wrote it: not yet fit to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerLine {
    pub stderr: bool,
    pub text: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The command ended or was ended, or the file was read whole.
    Done {
        code: u8,
        /// 0 when no signal ended it.
        signal: u8,
        /// The bytes that count toward the limit, or the length of the file.
        bytes: u32,
        /// There was more output than the limit.
        cut: bool,
        /// It was ended because its time was up.
        late: bool,
    },
    /// The guest could not start the command or did not read the file: at which step, and the system's error number.
    NotDone { step: String, errno: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub end: End,
    pub lines: Vec<AnswerLine>,
    pub file: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Ask {
        Ask {
            what: What::Run(args.iter().map(|a| a.to_string()).collect()),
            service: None,
            time_ms: 5000,
            limit: 65536,
        }
    }

    fn copy(path: &str) -> Ask {
        Ask {
            what: What::Copy(path.into()),
            service: None,
            time_ms: 1,
            limit: MAX_FILE_BYTES,
        }
    }

    /// The same texts as in `guest/dhyve/tests/test_ask.c`, which reads them.
    #[test]
    fn the_field_is_what_the_guest_reads() {
        let field = run(&["psql", "-c", "select 1\n", ""]).field(None).unwrap();
        assert_eq!(field.len(), FIELD_BYTES);
        assert_eq!(
            field.trim_end_matches(' '),
            "hs-ask 1\nrun\narg psql\narg -c\narg select%201%0A\narg \ntime 5000\noutput 65536\nend\n"
        );
        assert_eq!(
            copy("/var/log/a%b")
                .field(None)
                .unwrap()
                .trim_end_matches(' '),
            "hs-ask 1\ncopy /var/log/a%25b\ntime 1\noutput 1048576\nend\n"
        );
        assert!(run(&["\u{e9}"])
            .field(None)
            .unwrap()
            .contains("arg %C3%A9\n"));
    }

    fn in_service(name: &str) -> Ask {
        Ask {
            service: Some(name.into()),
            ..run(&["a"])
        }
    }

    #[test]
    fn a_service_is_named_for_a_target_that_has_several_and_for_no_other() {
        let names = ["db".to_string(), "web\u{202e}".to_string()];
        assert_eq!(run(&["a"]).place(&[]), Ok(None));
        assert_eq!(in_service("db").place(&names), Ok(Some(0)));
        let why = run(&["a"]).place(&names).unwrap_err();
        assert!(why.ends_with("name the one to use, `db`, `web?`"), "{why}");
        let why = in_service("no\nsuch").place(&names).unwrap_err();
        assert!(why.ends_with("It has `db`, `web?`"), "{why}");
        assert!(!why.contains("such\n") && !why.contains("no\n"), "{why}");
        let why = in_service("db").place(&[]).unwrap_err();
        assert!(why.contains("one program"), "{why}");
        let field = in_service("db").field(Some(31)).unwrap();
        assert!(field.starts_with("hs-ask 1\nservice 31\nrun\narg a\n"));
    }

    /// What is checked before the number is known leaves room for it.
    #[test]
    fn a_command_that_fits_only_without_its_service_is_refused_early() {
        let word = |n: usize| "a".repeat(n);
        let most = (1..FIELD_BYTES)
            .rev()
            .find(|n| run(&[&word(*n)]).check().is_ok())
            .unwrap();
        let ask = Ask {
            service: Some("db".into()),
            ..run(&[&word(most)])
        };
        assert!(ask.check().unwrap_err().contains("too long"));
    }

    #[test]
    fn what_the_guest_would_refuse_is_refused_here() {
        let refused = |ask: Ask, part: &str| {
            let why = ask.check().unwrap_err();
            assert!(why.contains(part), "{why}");
        };
        refused(run(&[]), "which command");
        refused(run(&[""]), "which command");
        refused(run(&["a\0"]), "NUL");
        refused(run(&["a"; MAX_ARGS + 1]), "64 words");
        assert!(run(&["a"; MAX_ARGS]).check().is_ok());
        refused(run(&[&"a".repeat(FIELD_BYTES)]), "too long");
        refused(copy("etc/passwd"), "absolute");
        for (time_ms, limit, part) in [
            (0, 1, "ms"),
            (MAX_TIME_MS + 1, 1, "ms"),
            (1, 0, "size"),
            (1, MAX_OUTPUT_BYTES + 1, "size"),
        ] {
            let ask = Ask {
                time_ms,
                limit,
                ..run(&["a"])
            };
            refused(ask, part);
        }
        refused(
            Ask {
                limit: MAX_FILE_BYTES + 1,
                ..copy("/a")
            },
            "size",
        );
    }
}
