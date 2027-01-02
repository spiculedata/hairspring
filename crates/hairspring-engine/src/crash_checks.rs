//! The `checks` table of a target in `hairspring.toml` (experimental): what of a service's crash counts as a finding although the user wrote
//! no test for it. All of it is on, and each can be switched off.
use serde::{Deserialize, Serialize};

/// What is said when a target names checks that nothing makes.
pub(crate) const NOT_MADE: &str =
    "`checks` can't be used here: only a target of kind = \"compose\" has them. Take the table out";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    /// The program was ended by a signal that only a crash gives.
    Crash,
    /// A process was killed at the memory limit of its service.
    Memory,
    GoPanic,
    RustPanic,
    JavaFatal,
    Sanitizer,
    Assertion,
}

impl Check {
    pub const ALL: [Check; 7] = [
        Check::Crash,
        Check::Memory,
        Check::GoPanic,
        Check::RustPanic,
        Check::JavaFatal,
        Check::Sanitizer,
        Check::Assertion,
    ];

    /// Its key in the table.
    pub const fn as_str(self) -> &'static str {
        match self {
            Check::Crash => "crash",
            Check::Memory => "memory",
            Check::GoPanic => "go_panic",
            Check::RustPanic => "rust_panic",
            Check::JavaFatal => "java_fatal",
            Check::Sanitizer => "sanitizer",
            Check::Assertion => "assertion",
        }
    }

    /// What a service printed when this check finds something in its output.
    pub const fn found(self) -> &'static str {
        match self {
            Check::GoPanic => "a Go panic",
            Check::RustPanic => "a Rust panic",
            Check::JavaFatal => "a fatal error of the Java machine",
            Check::Sanitizer => "a sanitiser's report",
            Check::Assertion => "a failed assertion",
            Check::Crash | Check::Memory => "a crash",
        }
    }
}

/// Which checks are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CrashChecks {
    crash: bool,
    memory: bool,
    go_panic: bool,
    rust_panic: bool,
    java_fatal: bool,
    sanitizer: bool,
    assertion: bool,
}

impl Default for CrashChecks {
    fn default() -> Self {
        CrashChecks {
            crash: true,
            memory: true,
            go_panic: true,
            rust_panic: true,
            java_fatal: true,
            sanitizer: true,
            assertion: true,
        }
    }
}

impl CrashChecks {
    pub const fn has(&self, check: Check) -> bool {
        match check {
            Check::Crash => self.crash,
            Check::Memory => self.memory,
            Check::GoPanic => self.go_panic,
            Check::RustPanic => self.rust_panic,
            Check::JavaFatal => self.java_fatal,
            Check::Sanitizer => self.sanitizer,
            Check::Assertion => self.assertion,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == CrashChecks::default()
    }

    /// The keys of those that are switched off, `go_panic,memory`; `None` when all are on.
    pub fn off(&self) -> Option<String> {
        let off: Vec<&str> = Check::ALL
            .into_iter()
            .filter(|c| !self.has(*c))
            .map(Check::as_str)
            .collect();
        (!off.is_empty()).then(|| off.join(","))
    }
}

#[cfg(test)]
mod tests {
    use crate::config::Config;

    fn read(kind: &str, checks: &str) -> Result<Config, String> {
        let text = format!("[target.a]\n{kind}\n[target.a.checks]\n{checks}\n");
        Config::parse(&text).map_err(|e| e.to_string())
    }

    const COMPOSE: &str = "kind = \"compose\"\nbackend = \"dhyve\"\npack = \"p\"";

    #[test]
    fn all_checks_are_on_and_each_can_be_switched_off() {
        let of = |checks: &str| read(COMPOSE, checks).unwrap().targets["a"].kind.checks();
        assert_eq!(of("").off(), None);
        assert!(of("").is_default());
        for check in super::Check::ALL {
            let off = of(&format!("{} = false", check.as_str()));
            assert_eq!(off.off().as_deref(), Some(check.as_str()));
            assert!(!off.has(check));
        }
        assert_eq!(
            of("go_panic = false\nmemory = false\ncrash = true")
                .off()
                .unwrap(),
            "memory,go_panic"
        );
    }

    #[test]
    fn a_check_that_there_is_not_or_a_target_without_them_is_refused() {
        assert!(read(COMPOSE, "panics = false").is_err());
        assert!(read(COMPOSE, "crash = \"no\"").is_err());
        let said = read("kind = \"sim\"\nsim = \"x\"", "crash = false").unwrap_err();
        assert!(said.contains("`checks` can't be used here"), "{said}");
    }

    /// A target that says nothing of its checks is written as it always was.
    #[test]
    fn a_target_with_all_checks_on_does_not_name_them() {
        let json = |checks: &str| {
            let config = read(COMPOSE, checks).unwrap();
            serde_json::to_value(&config.targets["a"]).unwrap()
        };
        assert!(json("").get("checks").is_none());
        assert_eq!(json("crash = false")["checks"]["crash"], false);
    }
}
