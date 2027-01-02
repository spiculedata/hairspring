//! The table: what each key is answered with. A key that is not here is refused. `docs/experimental-compose.md` shows the
//! same table to users; change both together.
use crate::mounts;
use crate::services::id;
use crate::settings::memory;
use crate::tmpfs::short;
use crate::walk::Answer::{self, Look, Notice, OtherTool, Refused, Taken};
use crate::walk::{At, Table, Walk, UNKNOWN_FORM};
use serde_json::Value;
use std::net::IpAddr;

const NO_OUTSIDE: &str =
    "has no effect: nothing outside can connect. Services reach each other without it";
const ONE_CORE: &str = "has no effect: all services share one processor core";
const NO_LIMIT: &str = "has no effect yet: the service is not held to it";
const NO_STOP: &str = "has no effect: services are not stopped one by one";
const MORE_RIGHTS: &str = "has no effect: the service has more rights than it has in production";
const NO_RIGHTS: &str = "a service cannot get rights over the machine it runs in";
const NO_DEVICES: &str = "there is no such device to give to a service";
const OWN_PROCESSES: &str = "each service has its own processes and shared memory";
const EXTERNAL: &str = "it is made outside this project";
const ONLY_LOCAL: &str = "only Docker's ordinary local kind can be taken";
const OUR_ADDRESSES: &str = "addresses cannot be chosen";

/// The keys at the top of a project.
pub(crate) const PROJECT: &Table = &[
    ("name", Taken),
    ("services", Taken), // answered one service at a time, from SERVICE
    ("networks", Look(|w, at, v| each(w, at, v, NETWORK))),
    ("volumes", Look(|w, at, v| each(w, at, v, VOLUME))),
    ("secrets", Look(|w, at, v| each(w, at, v, FILE_OR_VARIABLE))),
    ("configs", Look(|w, at, v| each(w, at, v, FILE_OR_VARIABLE))),
];

/// The keys of a service.
pub(crate) const SERVICE: &Table = &[
    ("image", Taken),
    (
        "build",
        Notice("is not done here: run `docker compose build` first, and its result is used"),
    ),
    ("command", Taken),
    ("entrypoint", Taken),
    ("working_dir", Taken),
    ("environment", Look(environment)),
    ("env_file", Taken), // Docker has already read it into `environment`
    ("depends_on", Look(|w, at, v| each(w, at, v, DEPENDS_ON))),
    ("healthcheck", Look(|w, at, v| w.object(at, v, HEALTHCHECK))),
    ("hostname", Taken),
    ("user", Taken),
    ("tmpfs", Look(tmpfs)),
    ("read_only", Taken),
    ("init", Taken),
    ("volumes", Look(mounts::answer)),
    (
        "volumes_from",
        Refused("name the volumes in both services instead"),
    ),
    ("networks", Look(|w, at, v| each(w, at, v, NETWORK_USE))),
    ("network_mode", Look(network_mode)),
    ("container_name", Taken),
    ("ports", Notice(NO_OUTSIDE)),
    ("expose", Notice(NO_OUTSIDE)),
    (
        "restart",
        Notice("has no effect: a service that stops is reported, not started again"),
    ),
    ("mem_limit", Look(bytes)),
    ("pids_limit", Notice(NO_LIMIT)),
    ("ulimits", Notice(NO_LIMIT)),
    ("cpus", Notice(ONE_CORE)),
    ("cpu_shares", Notice(ONE_CORE)),
    ("cpuset", Notice(ONE_CORE)),
    (
        "tty",
        Notice("has no effect: services run without a terminal, so a program that looks for one may behave differently"),
    ),
    (
        "stdin_open",
        Notice("has no effect: nothing can be typed to a service"),
    ),
    ("deploy", Look(|w, at, v| w.object(at, v, DEPLOY))),
    ("scale", Look(only_one)),
    ("profiles", Taken),
    ("secrets", Look(|w, at, v| list(w, at, v, FILE_USE))),
    ("configs", Look(|w, at, v| list(w, at, v, FILE_USE))),
    ("stop_signal", Notice(NO_STOP)),
    ("stop_grace_period", Notice(NO_STOP)),
    (
        "logging",
        Notice("has no effect: the output of every service is kept"),
    ),
    ("labels", Notice("has no effect: nothing reads them")),
    ("platform", Look(platform)),
    (
        "pull_policy",
        Notice("has no effect: images are not pulled, they must be on this computer"),
    ),
    ("privileged", Refused(NO_RIGHTS)),
    ("cap_add", Refused(NO_RIGHTS)),
    ("devices", Refused(NO_DEVICES)),
    ("gpus", Refused(NO_DEVICES)),
    ("sysctls", Refused(NO_RIGHTS)),
    ("cap_drop", Notice(MORE_RIGHTS)),
    ("security_opt", Notice(MORE_RIGHTS)),
    ("pid", Refused(OWN_PROCESSES)),
    ("ipc", Refused(OWN_PROCESSES)),
    (
        "dns",
        Notice("has no effect: there is no name server, services know each other's names"),
    ),
    ("extra_hosts", Look(extra_hosts)),
    ("develop", OtherTool),
];

const NETWORK: &Table = &[
    ("name", Taken),
    ("driver", Look(|w, at, v| only(w, at, v, "bridge"))),
    ("driver_opts", Refused(ONLY_LOCAL)),
    ("external", Look(external)),
    ("internal", Taken), // no network leads outside
    ("ipam", Refused(OUR_ADDRESSES)),
    ("labels", Notice("has no effect: nothing reads them")),
];

const VOLUME: &Table = &[
    ("name", Taken),
    ("driver", Look(|w, at, v| only(w, at, v, "local"))),
    ("driver_opts", Refused(ONLY_LOCAL)),
    ("external", Look(external)),
    ("labels", Notice("has no effect: nothing reads them")),
];

const FILE_OR_VARIABLE: &Table = &[
    ("name", Taken),
    ("file", Look(mounts::secret_file)),
    ("environment", Look(from_variable)),
    ("external", Look(external)),
];

const FILE_USE: &Table = &[
    ("source", Taken),
    ("target", Taken),
    ("uid", Look(number)),
    ("gid", Look(number)),
    ("mode", Taken),
];

const DEPENDS_ON: &Table = &[
    ("condition", Look(condition)),
    ("required", Look(required)),
    (
        "restart",
        Notice("has no effect: services are not started again"),
    ),
];

const HEALTHCHECK: &Table = &[
    ("test", Taken),
    ("disable", Taken),
    ("timeout", Taken),
    ("retries", Taken),
    ("start_period", Taken),
    ("interval", Taken), // it adds to the time a service gets, with `retries`
    ("start_interval", Notice(OWN_INTERVAL)),
];
const OWN_INTERVAL: &str =
    "has no effect: health is checked about once a second, during start only";

const DEPLOY: &Table = &[
    ("replicas", Look(only_one)),
    ("resources", Look(|w, at, v| w.object(at, v, RESOURCES))),
];

const RESOURCES: &Table = &[
    ("limits", Look(|w, at, v| w.object(at, v, LIMITS))),
    (
        "reservations",
        Look(|w, at, v| w.object(at, v, RESERVATIONS)),
    ),
];

const LIMITS: &Table = &[
    ("memory", Look(bytes)),
    ("cpus", Notice(ONE_CORE)),
    ("pids", Notice(NO_LIMIT)),
];

/// What a service wants to have for itself. `devices` is not here: a service that asks for one cannot do without it.
const RESERVATIONS: &Table = &[
    ("memory", Notice(NOT_SET_ASIDE)),
    ("cpus", Notice(NOT_SET_ASIDE)),
];
const NOT_SET_ASIDE: &str = "has no effect: nothing is set aside for one service";

const NETWORK_USE: &Table = &[("aliases", Taken)];

/// The names of the service keys that have a rule.
pub fn service_keys() -> impl Iterator<Item = &'static str> {
    SERVICE.iter().map(|(name, _): &(_, Answer)| *name)
}

/// A map from names the user chose to objects that all have the same keys.
fn each(walk: &mut Walk, at: &At, value: &Value, table: &Table) {
    let Some(map) = value.as_object() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    for (name, item) in map.iter().filter(|(_, v)| !v.is_null()) {
        walk.object(&at.inside(name), item, table);
    }
}

fn list(walk: &mut Walk, at: &At, value: &Value, table: &Table) {
    let Some(items) = value.as_array() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    for item in items {
        walk.object(at, item, table);
    }
}

fn only(walk: &mut Walk, at: &At, value: &Value, wanted: &str) {
    if value != wanted {
        walk.refuse(at, ONLY_LOCAL);
    }
}

fn external(walk: &mut Walk, at: &At, value: &Value) {
    if value != false {
        walk.refuse(at, EXTERNAL);
    }
}

fn only_one(walk: &mut Walk, at: &At, value: &Value) {
    if value != 1 {
        walk.refuse(at, "a service runs as exactly one copy");
    }
}

fn platform(walk: &mut Walk, at: &At, value: &Value) {
    if value == "linux/amd64" {
        walk.notice(at, "has no effect: every image must be for linux/amd64");
    } else {
        walk.refuse(at, "only linux/amd64 images can run");
    }
}

fn network_mode(walk: &mut Walk, at: &At, value: &Value) {
    if value != "none" {
        walk.refuse(at, "a service has a network of its own, or `none`");
    }
}

fn condition(walk: &mut Walk, at: &At, value: &Value) {
    let known = [
        "service_started",
        "service_healthy",
        "service_completed_successfully",
    ];
    if !known.iter().any(|k| value == k) {
        walk.refuse(at, "this command does not know this condition");
    }
}

fn required(walk: &mut Walk, at: &At, value: &Value) {
    if value != true {
        walk.refuse(at, "every service that another one waits for must start");
    }
}

/// The name is not shown: it is written by hand, and may be the secret itself by mistake.
fn from_variable(walk: &mut Walk, at: &At, value: &Value) {
    if !value
        .as_str()
        .is_some_and(|name| walk.variables.contains(name))
    {
        walk.refuse(at, "the variable it names has no value on this computer");
    }
}

/// Neither values nor names are shown. A value may be a password, and so may a name: a line of a key file in `env_file`
/// that has no `=` is read as a name.
fn environment(walk: &mut Walk, at: &At, value: &Value) {
    let Some(map) = value.as_object() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    let unset = map.values().filter(|v| v.is_null()).count();
    if unset > 0 {
        let variables = if unset == 1 { "variable" } else { "variables" };
        let why = format!("names {unset} {variables} without a value on this computer. Docker leaves them out, and so would this. In what `docker compose config` prints they are `null`");
        walk.notice(at, &why);
    }
}

/// `NAME=ADDRESS`, as Docker prints them. A name for this computer itself leads nowhere, because nothing outside can be reached.
fn extra_hosts(walk: &mut Walk, at: &At, value: &Value) {
    let Some(items) = value.as_array() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    for item in items {
        match item.as_str().and_then(|text| text.split_once('=')) {
            Some((name, "host-gateway")) => {
                let why = format!("has {name} for this computer, which leads nowhere: a service cannot reach outside");
                walk.notice(at, &why);
            }
            Some((_, address)) if address.parse::<IpAddr>().is_ok() => {}
            _ => walk.refuse(at, "a name needs a plain address"),
        }
    }
}

fn tmpfs(walk: &mut Walk, at: &At, value: &Value) {
    let Some(items) = value.as_array() else {
        return walk.refuse(at, UNKNOWN_FORM);
    };
    let has_more = |v: &Value| v.as_str().is_some_and(|entry| short(entry).has_more);
    if items.iter().any(has_more) {
        walk.notice(at, "has options that have no effect: only `ro`, `mode`, and `size` in bytes or with k, m, g or t, are kept");
    }
}

fn bytes(walk: &mut Walk, at: &At, value: &Value) {
    if memory(value).is_none() {
        walk.refuse(at, "only a number of bytes can be taken here");
    }
}

fn number(walk: &mut Walk, at: &At, value: &Value) {
    if id(value).is_none() {
        walk.refuse(at, "only a number can be taken here");
    }
}
