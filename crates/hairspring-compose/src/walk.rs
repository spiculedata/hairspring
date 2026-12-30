//! Goes through a project and answers each key from its table.
use crate::keys;
use crate::report::{clean, Lines, Report};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(crate) const UNKNOWN_FORM: &str = "it is not written in a form this command knows";

/// What happens to a key.
pub(crate) enum Answer {
    Taken,
    /// It has no effect. The text says why.
    Notice(&'static str),
    /// The project cannot be taken with it. The text says why.
    Refused(&'static str),
    /// For another tool: covered by one notice for the whole file.
    OtherTool,
    /// It depends on the value.
    Look(fn(&mut Walk, &At, &Value)),
}

pub(crate) type Table = [(&'static str, Answer)];

/// Where in the project a value is.
pub(crate) struct At<'a> {
    pub(crate) service: Option<&'a str>,
    pub(crate) path: String,
}

impl At<'_> {
    pub(crate) fn inside(&self, name: &str) -> At<'_> {
        let path = if self.path.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", self.path)
        };
        At {
            service: self.service,
            path,
        }
    }
}

pub(crate) struct Walk {
    pub(crate) project_dir: PathBuf,
    /// Those of the variables named by secrets and configs that have a value.
    pub(crate) variables: BTreeSet<String>,
    networks: BTreeSet<String>,
    other_tools: bool,
    notices: Lines,
    refusals: Lines,
}

impl Walk {
    pub(crate) fn notice(&mut self, at: &At, why: &str) {
        let text = format!("`{}` {why}", at.path);
        self.notices.add(at.service, text);
    }

    pub(crate) fn refuse(&mut self, at: &At, why: &str) {
        let text = format!("`{}` is not supported: {why}", at.path);
        self.refusals.add(at.service, text);
    }

    pub(crate) fn uses_network(&mut self, name: &str) {
        self.networks.insert(name.to_string());
    }

    /// Answers every key of `value`, which is at `at`, from `table`.
    pub(crate) fn object(&mut self, at: &At, value: &Value, table: &Table) {
        let Some(map) = value.as_object() else {
            return self.refuse(at, UNKNOWN_FORM);
        };
        for (name, value) in map.iter().filter(|(_, v)| !is_empty(v)) {
            self.key(&at.inside(name), name, value, table);
        }
    }

    fn key(&mut self, at: &At, name: &str, value: &Value, table: &Table) {
        if name.starts_with("x-") {
            self.other_tools = true;
            return;
        }
        match table.iter().find(|(key, _)| *key == name).map(|(_, a)| a) {
            Some(Answer::Taken) => {}
            Some(Answer::Notice(why)) => self.notice(at, why),
            Some(Answer::Refused(why)) => self.refuse(at, why),
            Some(Answer::OtherTool) => self.other_tools = true,
            Some(Answer::Look(look)) => look(self, at, value),
            None => self.refuse(at, "this command has no rule for it"),
        }
    }

    fn several_networks(&mut self) {
        if self.networks.len() < 2 {
            return;
        }
        let names: Vec<&str> = self.networks.iter().map(String::as_str).collect();
        let why = format!(
            "the services use {} networks ({}). Hairspring cannot keep several networks apart, and joining them would hide a separation you asked for",
            names.len(),
            names.join(", ")
        );
        let at = At {
            service: None,
            path: "networks".into(),
        };
        self.refuse(&at, &why);
    }
}

/// Docker writes keys that are not set as null or empty.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn services(project: &Value) -> Result<&Map<String, Value>, String> {
    let services = project
        .get("services")
        .and_then(Value::as_object)
        .ok_or("this is not a Compose project: it has no `services`")?;
    if services.is_empty() {
        return Err(
            "no service is active. If they all have `profiles`, name one with --profile".into(),
        );
    }
    match services.iter().find(|(_, s)| !s.is_object()) {
        Some((name, _)) => Err(format!("service {} is not a set of keys", clean(name))),
        None => Ok(services),
    }
}

/// Answers every key of a project, as `docker compose config --format json` prints it. `project_dir` is the project
/// folder, and `variables` are those named by secrets and configs that have a value.
pub fn check(
    project: &Value,
    project_dir: &Path,
    variables: &BTreeSet<String>,
) -> Result<Report, String> {
    let services = services(project)?;
    let mut walk = Walk {
        project_dir: project_dir
            .canonicalize()
            .unwrap_or_else(|_| project_dir.to_path_buf()),
        variables: variables.clone(),
        networks: BTreeSet::new(),
        other_tools: false,
        notices: Lines::default(),
        refusals: Lines::default(),
    };
    let top = At {
        service: None,
        path: String::new(),
    };
    walk.object(&top, project, keys::PROJECT);
    for (name, service) in services {
        let at = At {
            service: Some(name),
            path: String::new(),
        };
        walk.object(&at, service, keys::SERVICE);
    }
    walk.several_networks();
    if walk.other_tools {
        let text = "`develop` and `x-...` keys are for other tools and are not used";
        walk.notices.add(None, text.into());
    }
    Ok(Report {
        services: services.keys().map(|name| clean(name)).collect(),
        notices: walk.notices.into_lines(),
        refusals: walk.refusals.into_lines(),
    })
}
