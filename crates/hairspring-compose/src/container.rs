//! The container that an image's files are read from. It is created, never started, and removed again. Only a container that
//! carries this command's own random mark is ever removed.
use crate::engine::{self, ANSWER};
use crate::image::Image;
use serde_json::Value;
use std::cell::Cell;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The label of every container this command creates. Its value is the mark of one run.
pub const LABEL: &str = "hairspring.compose.pack";
/// Docker may have to unpack the image first.
const CREATE: Duration = Duration::from_secs(600);
/// The container is never started, so there need not be such a program. Docker asks for one when the image has none.
const NO_PROGRAM: &str = "/hairspring-never-starts-this";
/// How often a container is looked for that Docker may still be creating, once a second.
const LOOKS: u32 = 10;

struct Container<'a> {
    name: String,
    mark: &'a str,
    /// Set once there is nothing left to remove.
    gone: Cell<bool>,
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

/// What `docker container inspect` says of a container, or None when there is none.
fn look(name: &str) -> Result<Option<Value>, String> {
    let args = ["container", "inspect", "--", name];
    let output = engine::ask("container inspect", &args, ANSWER, &never())?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        if said.contains("No such container") {
            return Ok(None);
        }
        return Err("Docker cannot look at the container".into());
    }
    let printed: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "`docker container inspect` printed something this command does not know")?;
    Ok(Some(printed[0].clone()))
}

impl Container<'_> {
    /// Removes the container if it is there and is ours. With it go the unnamed volumes Docker made for it, and no other.
    fn remove(&self, looks: u32) -> Result<(), String> {
        for attempt in 0..looks {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(1));
            }
            let Some(found) = look(&self.name)? else {
                continue;
            };
            if found["Config"]["Labels"][LABEL] != self.mark {
                break; // somebody else's
            }
            let id = found["Id"].as_str().ok_or("Docker gives it no id")?;
            let args = ["rm", "--volumes", "--", id];
            if !engine::ask("rm", &args, ANSWER, &never())?.status.success() {
                return Err("Docker did not remove it".into());
            }
            break;
        }
        self.gone.set(true);
        Ok(())
    }

    fn remove_or_say(&self, looks: u32) -> Result<(), String> {
        self.remove(looks).map_err(|why| {
            self.gone.set(true); // it was tried, and the user is told
            format!(
                "a container that this command created may be left: {why}. Remove it with: docker rm --volumes {}",
                self.name
            )
        })
    }
}

impl Drop for Container<'_> {
    fn drop(&mut self) {
        if !self.gone.get() {
            let _ = self.remove(1);
        }
    }
}

/// Whether the container was made from the image that was looked at: its name can mean another image by now.
fn is_from(found: &Value, image: &Image) -> bool {
    [&found["Image"], &found["ImageManifestDescriptor"]["digest"]]
        .iter()
        .any(|id| **id == image.id.as_str())
}

/// Creates a container from `image`, lets `work` read its files, and removes it, whichever way `work` ends. `mark` is a random
/// text of this run and `number` differs for each container of it.
pub(crate) fn with<T>(
    image: &Image,
    mark: &str,
    number: usize,
    work: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let container = Container {
        name: format!("hairspring-pack-{mark}-{number}"),
        mark,
        gone: Cell::new(false),
    };
    let (name, label) = (
        format!("--name={}", container.name),
        format!("--label={LABEL}={mark}"),
    );
    let args = [
        "create",
        "--pull=never",
        "--platform=linux/amd64",
        "--network=none",
        // Else Docker makes the folder that the image starts in, with the time of now.
        "--workdir=/",
        &name,
        &label,
        "--",
        &image.reference,
        NO_PROGRAM,
    ];
    // Not stopped by Ctrl-C: Docker could finish it after `docker` has gone, and nobody would remove the container.
    let created = engine::ask("create", &args, CREATE, &never());
    let (result, looks) = match created {
        Ok(output) if output.status.success() => (work_in(&container, image, work), 1),
        Ok(_) => (Err("Docker could not create a container from it".into()), 1),
        Err(why) => (Err(why), LOOKS),
    };
    match (result, container.remove_or_say(looks)) {
        (result, Ok(())) => result,
        (Ok(_), Err(left)) => Err(left),
        (Err(why), Err(left)) => Err(format!("{why}\n       {left}")),
    }
}

fn work_in<T>(
    container: &Container,
    image: &Image,
    work: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let found = look(&container.name)?.ok_or("the container has gone")?;
    if !is_from(&found, image) {
        return Err("it was changed while this command ran. Run the command again".into());
    }
    work(found["Id"].as_str().ok_or("Docker gives it no id")?)
}
