//! What Docker leaves out of the project it prints, or does, without a word: services of a profile that was not chosen, and
//! files with variables (`env_file`) that are missing or outside the project folder. The project as it was written has them.
use crate::docker::{arguments, docker, json, project_dir, Request};
use crate::mounts::resolve;
use crate::near::near;
use crate::report::clean;
use crate::runner::Limits;
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(crate) fn notices(
    request: &Request,
    project: &Value,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Vec<String>, String> {
    let mut notices = Vec::new();
    if std::env::var_os("COMPOSE_PROFILES").is_some_and(|v| !v.is_empty()) {
        notices.push(
            "COMPOSE_PROFILES is set on this computer, and Docker takes profiles from it too"
                .into(),
        );
    }
    let Some(written) = services_as_written(request, limits, stop)? else {
        notices.push("this command cannot tell whether a profile that was not chosen leaves services out, or whether an `env_file` is missing or outside the project folder".into());
        return Ok(notices);
    };
    let (active, left_out): (Vec<_>, Vec<_>) = written
        .iter()
        .partition(|(name, _)| project["services"].get(name.as_str()).is_some());
    if !left_out.is_empty() {
        let names: Vec<String> = left_out.iter().map(|(name, _)| clean(name)).collect();
        notices.push(format!(
            "not looked at, because their profile was not chosen: {}. Name it with --profile",
            names.join(", ")
        ));
    }
    let dir = project_dir(request);
    let dir = dir.canonicalize().unwrap_or(dir);
    for (name, service) in active {
        let files = service["env_file"].as_array().into_iter().flatten();
        for what in files.filter_map(|file| env_file(file, &dir)) {
            notices.push(format!("service {}: `env_file` {what}", clean(name)));
        }
    }
    Ok(notices)
}

/// All services of the files, without their variables filled in. None when Docker cannot read them that way.
fn services_as_written(
    request: &Request,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Option<Map<String, Value>>, String> {
    let every = ["*".to_string()];
    let args = arguments(request, &every, &["--no-interpolate", "--format=json"]);
    let output = docker(args, None, limits, stop)?;
    if !output.status.success() {
        return Ok(None);
    }
    let project = json(&output.stdout).unwrap_or_default();
    Ok(project["services"].as_object().cloned())
}

/// What there is to say about one `env_file`, if anything.
fn env_file(file: &Value, project_dir: &Path) -> Option<String> {
    let Some(path) = file["path"].as_str().and_then(without_variables) else {
        return Some("has a path with a variable in it, so this command cannot tell whether the file is missing or outside the project folder".into());
    };
    let real = Path::new(&path);
    let shown = near(project_dir, real);
    if real.symlink_metadata().is_err() {
        // Docker has already refused a missing file that is required.
        return Some(format!(
            "names {shown}, which does not exist, and is left out"
        ));
    }
    let inside = resolve(real).is_some_and(|p| p.starts_with(project_dir));
    (!inside).then(|| format!("reads {shown}, which is outside the project folder"))
}

/// A path as it is meant: in the file `$$` is a plain `$`. None when it uses a variable.
fn without_variables(written: &str) -> Option<String> {
    let has_variable = written.replace("$$", "").contains('$');
    (!has_variable).then(|| written.replace("$$", "$"))
}
