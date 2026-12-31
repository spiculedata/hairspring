//! The `volumes` of a service, and the files of secrets and configs. Only the named path itself is looked at, not what is
//! in a folder.
use crate::near::near;
use crate::walk::Answer::{Look, Notice, Taken};
use crate::walk::{At, Table, Walk, UNKNOWN_FORM};
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

const MOUNT: &Table = &[
    ("type", Taken),
    ("source", Taken),
    ("target", Taken),
    ("read_only", Taken),
    (
        "consistency",
        Notice("has no effect: it is about Docker on a Mac"),
    ),
    ("volume", Look(|w, at, v| w.object(at, v, &[]))),
    ("bind", Look(|w, at, v| w.object(at, v, BIND))),
    ("tmpfs", Look(|w, at, v| w.object(at, v, TMPFS))),
];
const BIND: &Table = &[("create_host_path", Taken)];
const TMPFS: &Table = &[("size", Taken), ("mode", Taken)];

pub(crate) fn answer(walk: &mut Walk, at: &At, value: &Value) {
    let Some(mounts) = value.as_array() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    for mount in mounts {
        walk.object(at, mount, MOUNT);
        let target = mount["target"].as_str().unwrap_or_default();
        if !target.starts_with('/') {
            // The target is not shown: it can be a piece of a password with a `:` in it.
            let why = "has a target that does not start with `/`. Compose takes one letter before a `:` for a Windows drive, so a volume needs a longer name, and it splits a path at every `:`";
            walk.notice(at, why);
        }
        match mount["type"].as_str() {
            Some("volume" | "tmpfs") => {}
            Some("bind") => bind(walk, at, mount),
            _ => walk.refuse(
                at,
                "only volumes, tmpfs and files of the project can be mounted",
            ),
        }
    }
}

fn bind(walk: &mut Walk, at: &At, mount: &Value) {
    let source = mount["source"].as_str().unwrap_or_default();
    // After a link, Docker and this computer can mean different folders by `..`.
    if Path::new(source)
        .components()
        .any(|c| c == Component::ParentDir)
    {
        let why = format!("{source} has `..` in it, and it is not certain where that leads. Write the path without it");
        return walk.refuse(at, &why);
    }
    let inside = resolve(Path::new(source)).is_some_and(|p| p.starts_with(&walk.project_dir));
    if !inside {
        let why = format!("{source} is outside the project folder, or this command cannot tell where it leads. Only files of the project can be copied");
        return walk.refuse(at, &why);
    }
    match std::fs::metadata(source) {
        Ok(found) if found.is_file() || found.is_dir() => {
            let shown = near(&walk.project_dir, Path::new(source));
            let why = format!(
                "uses {shown}, which is copied: what a service writes there does not come back"
            );
            walk.notice(at, &why);
        }
        Ok(_) => walk.refuse(at, &format!("{source} is neither a file nor a folder")),
        Err(e) if e.kind() != ErrorKind::NotFound => {
            walk.refuse(at, &format!("{source} cannot be reached: {}", reason(&e)));
        }
        Err(_) if mount["bind"]["create_host_path"] == true => {
            let shown = near(&walk.project_dir, Path::new(source));
            let why = format!(
                "has {shown}, which does not exist: the service starts with an empty folder there"
            );
            walk.notice(at, &why);
        }
        Err(_) => walk.refuse(at, &format!("{source} does not exist")),
    }
}

fn reason(error: &std::io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::PermissionDenied => "a folder on the way may not be read",
        _ => "something on the way is not a folder",
    }
}

/// The file of a secret or config. It may be outside the project folder, because a file is named here one by one.
pub(crate) fn secret_file(walk: &mut Walk, at: &At, value: &Value) {
    let file = value.as_str().unwrap_or_default();
    if !std::fs::metadata(file).is_ok_and(|found| found.is_file()) {
        let why = format!("{file} does not exist, or is not an ordinary file");
        return walk.refuse(at, &why);
    }
    if !resolve(Path::new(file)).is_some_and(|p| p.starts_with(&walk.project_dir)) {
        let shown = near(&walk.project_dir, Path::new(file));
        let why = format!("uses {shown}, which is outside the project folder");
        walk.notice(at, &why);
    }
}

/// Where a path really leads, with links followed as far as it exists. None when that cannot be told: a path that is not
/// absolute, a link to something that is not there, or `..` after a folder that does not exist.
pub(crate) fn resolve(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let existing = path.ancestors().find(|p| p.symlink_metadata().is_ok())?;
    let rest = path.strip_prefix(existing).ok()?;
    if rest
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let real = existing.canonicalize().ok()?;
    Some(if rest.as_os_str().is_empty() {
        real
    } else {
        real.join(rest)
    })
}
