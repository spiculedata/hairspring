//! What a finding ran with, compared with what the target and this host are now, before any VM starts. Another program is not the
//! recorded failure and is refused; another host is refused unless the caller goes on in spite of it.
use crate::input_id::{changed_parts, InputId, HOST_PARTS, MODULE_VERSION, UNKNOWN};
use hairspring_core::bundle::Bundle;
use hairspring_engine::EngineError;

/// The host's facts that are beside the input id, and how each is called.
const HOST_FACTS: [(&str, &str); 2] = [
    ("cpu_model", "the CPU"),
    ("os_release", "the FreeBSD release"),
];

const MAX_FACT_CHARS: usize = 80;

/// A host's fact as it is shown: a bundle can say anything here.
fn shown(fact: &str) -> String {
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    let mut text: String = fact.chars().map(clean).take(MAX_FACT_CHARS).collect();
    if fact.chars().nth(MAX_FACT_CHARS).is_some() {
        text.push_str("...");
    }
    text
}

/// How this host compares with the one the finding was recorded on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Host {
    Same,
    /// The names of facts that were not known then or are not known now.
    NotKnown(String),
    Changed(String),
}

impl Host {
    /// The value of the detail that says whether the environment changed.
    pub(super) fn changed_text(&self) -> &'static str {
        match self {
            Host::Same => "false",
            Host::NotKnown(_) => "unknown",
            Host::Changed(_) => "true",
        }
    }

    /// What to say of a miss here, when a miss shows nothing.
    pub(super) fn note(&self) -> Option<String> {
        match self {
            Host::Same => None,
            Host::NotKnown(names) => Some(format!(
                "it is not known whether this host is as recorded ({names}), so a seed that does not fail shows nothing"
            )),
            Host::Changed(what) => Some(format!("environment differs: {what}")),
        }
    }
}

fn recorded_parts(bundle: &Bundle, now: &InputId) -> Vec<(String, String)> {
    // `what_changed` compares by name, so a part that only one side has counts as changed.
    let names = [
        "branch_limit_from",
        "checkpoint_at",
        "pack_sha256",
        "compose_image_sha256",
        "faults",
        MODULE_VERSION,
        "checks_off",
    ];
    now.parts
        .iter()
        .map(|(name, _)| *name)
        .chain(names)
        .filter_map(|name| Some((name.to_string(), bundle.params.get(name)?.clone())))
        .collect()
}

/// Compares, and refuses what must not run.
pub(super) fn host_of(bundle: &Bundle, now: &InputId, allow: bool) -> Result<Host, EngineError> {
    let Some(id) = bundle.params.get("input_id") else {
        return Err(EngineError::InvalidRequest(
            "the bundle does not say what it ran, so nothing can be compared with it; run the seed again with `--sweep --seeds N..N+1`".to_string(),
        ));
    };
    let before = recorded_parts(bundle, now);
    let (host, program): (Vec<_>, Vec<_>) = changed_parts(&before, now)
        .into_iter()
        .partition(|(name, _)| HOST_PARTS.contains(name));
    let words = |parts: &[(&str, &'static str)]| parts.iter().map(|(_, w)| *w).collect::<Vec<_>>();
    if !program.is_empty() {
        return Err(EngineError::InvalidRequest(format!(
            "this is not what the bundle was made with: {}; nothing was run. To check a fixed build against this finding, restore what it ran with and name the fixed target with `--control`",
            words(&program).join("; ")
        )));
    }
    let mut changed: Vec<String> = words(&host).into_iter().map(String::from).collect();
    let mut not_known: Vec<&str> = now
        .parts
        .iter()
        .filter(|(name, value)| {
            let unknown = |v: &str| v.contains(UNKNOWN);
            unknown(value) || bundle.params.get(*name).is_some_and(|v| unknown(v))
        })
        .map(|(name, _)| *name)
        .collect();
    for (name, called) in HOST_FACTS {
        let here = now.info.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
        match (bundle.params.get(name), here) {
            (Some(then), Some(here)) if then != UNKNOWN && here != UNKNOWN => {
                if then != here {
                    changed.push(format!(
                        "{called} is `{}` and was `{}`",
                        shown(here),
                        shown(then)
                    ));
                }
            }
            _ => not_known.push(name),
        }
    }
    if changed.is_empty() && *id != now.id {
        changed.push("this build names an input in another way".to_string());
    }
    if !changed.is_empty() {
        let what = changed.join("; ");
        return if allow {
            Ok(Host::Changed(what))
        } else {
            Err(EngineError::EnvironmentMismatch(format!(
                "{what}; nothing was run. `--allow-environment-change` runs it here all the same, and a seed that does not fail then shows nothing"
            )))
        };
    }
    Ok(if not_known.is_empty() {
        Host::Same
    } else {
        Host::NotKnown(not_known.join(", "))
    })
}
