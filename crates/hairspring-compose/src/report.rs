use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One answer. `services` is empty when it is about the whole project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub services: Vec<String>,
    pub text: String,
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.services.as_slice() {
            [] => write!(f, "{}", self.text),
            [one] => write!(f, "service {one}: {}", self.text),
            many => write!(f, "services {}: {}", many.join(", "), self.text),
        }
    }
}

/// What the table says about a project. It can be taken when `refusals` is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub services: Vec<String>,
    pub notices: Vec<Line>,
    pub refusals: Vec<Line>,
}

/// Lines by their text, so that the same answer for several services is said once.
#[derive(Default)]
pub(crate) struct Lines(BTreeMap<String, BTreeSet<String>>);

impl Lines {
    pub(crate) fn add(&mut self, service: Option<&str>, text: String) {
        let services = self.0.entry(clean(&text)).or_default();
        services.extend(service.map(clean));
    }

    pub(crate) fn into_lines(self) -> Vec<Line> {
        self.0
            .into_iter()
            .map(|(text, services)| Line {
                services: services.into_iter().collect(),
                text,
            })
            .collect()
    }
}

/// Text from the file with every character that could drive a terminal or hide text written out.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| {
            if hairspring_core::environment::is_unsafe_display_char(c) {
                c.escape_unicode().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}
