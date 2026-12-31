//! `plan.txt`: what the guest starts, and how. ASCII lines of a key and its values, because the guest has no JSON reader.
//! The lines of a service come in the order in which they are written here.
use std::collections::BTreeSet;
use std::fmt::Write;
use std::net::IpAddr;

#[path = "plan_read.rs"]
mod read;

pub const NAME: &str = "plan.txt";
const FIRST_LINE: &str = "hs-plan 1";
const LAST_LINE: &str = "end";

pub const MAX_SERVICES: usize = 32;
pub const MAX_NETWORKS: usize = 16;
/// Arguments (of the program and of its health check) and variables of all services together.
pub const MAX_WORDS: usize = 4096;
pub const MAX_WORD_BYTES: usize = 64 * 1024;
pub const MAX_PLAN_BYTES: usize = 1024 * 1024;
/// Volumes, binds, files and tmpfs folders of all services together.
pub const MAX_MOUNTS: usize = 512;
/// Groups of one service.
pub const MAX_GROUPS: usize = 64;
/// Names for addresses of all services together (`extra_hosts`).
pub const MAX_HOSTS: usize = 256;
/// The longest name of a service, or name that it has on a network.
pub const MAX_NAME_BYTES: usize = 128;
pub const MAX_PATH_BYTES: usize = 4095;
/// The largest user or group number, and the largest time in milliseconds.
pub const MAX_NUMBER: u32 = i32::MAX as u32;
pub const MAX_RETRIES: u32 = 1_000_000;
/// The largest number of bytes that the guest reads for a limit: 18 digits.
pub const MAX_LIMIT_BYTES: u64 = 999_999_999_999_999_999;
const MAX_MODE: u32 = 0o7777;
/// The longest host name Linux takes.
pub const MAX_HOSTNAME_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Service,
    Test,
}

/// What a service waits for in another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    Started,
    Healthy,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub timeout_ms: u32,
    pub retries: u32,
    pub start_period_ms: u32,
    pub args: Vec<String>,
}

/// A volume (`index` is its number, the same for every service that has it) or a bind (`index` is that of `binds/<k>.cpio`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub index: usize,
    pub path: String,
    pub read_only: bool,
}

/// A secret or config; `index` is that of `files/<k>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub index: usize,
    pub path: String,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
}

/// A folder in memory. Without a size or mode it has the kernel's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tmpfs {
    pub path: String,
    pub bytes: Option<u64>,
    pub mode: Option<u32>,
    pub read_only: bool,
}

/// A name of a service's own for an address (`extra_hosts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub name: String,
    pub address: IpAddr,
}

/// The names that a service has on one network, its own first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Net {
    pub network: usize,
    pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub role: Role,
    pub image: usize,
    pub args: Vec<String>,
    /// `NAME=value`.
    pub env: Vec<String>,
    pub cwd: String,
    pub uid: u32,
    pub gid: u32,
    pub groups: Vec<u32>,
    pub hostname: String,
    pub nets: Vec<Net>,
    pub hosts: Vec<Host>,
    pub volumes: Vec<Mount>,
    pub binds: Vec<Mount>,
    pub files: Vec<File>,
    pub tmpfs: Vec<Tmpfs>,
    pub read_only: bool,
    pub init: bool,
    /// The most memory that its processes may use together, in bytes.
    pub memory: Option<u64>,
    pub health: Option<Health>,
    /// Numbers of services in the plan, and what is waited for.
    pub after: Vec<(usize, Until)>,
}

/// Networks and services are known by their place, counted from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub networks: Vec<String>,
    pub services: Vec<Service>,
}

fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"._/:=,@+-".contains(&byte)
}

/// A word of the plan: every byte that is not plain is `%XX`.
pub fn encode(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for byte in word.bytes() {
        if is_plain(byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn access(read_only: bool) -> &'static str {
    if read_only {
        "ro"
    } else {
        "rw"
    }
}

fn mounts(out: &mut Vec<String>, key: &str, mounts: &[Mount]) {
    out.extend(mounts.iter().map(|m| {
        let path = encode(&m.path);
        format!("{key} {} {path} {}", m.index, access(m.read_only))
    }));
}

fn words(out: &mut Vec<String>, key: &str, words: &[String]) {
    out.extend(words.iter().map(|w| format!("{key} {}", encode(w))));
}

fn joined<T: ToString>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(T::to_string).collect();
    items.join(",")
}

impl Service {
    fn lines(&self, index: usize) -> Vec<String> {
        let role = match self.role {
            Role::Service => "service",
            Role::Test => "test",
        };
        let mut out = vec![
            format!("service {index} {} {role}", encode(&self.name)),
            format!("image {}", self.image),
        ];
        words(&mut out, "arg", &self.args);
        words(&mut out, "env", &self.env);
        out.push(format!("cwd {}", encode(&self.cwd)));
        out.push(format!("user {} {}", self.uid, self.gid));
        if !self.groups.is_empty() {
            out.push(format!("groups {}", joined(&self.groups)));
        }
        out.push(format!("hostname {}", encode(&self.hostname)));
        for net in &self.nets {
            out.push(format!("net {} {}", net.network, joined(&net.names)));
        }
        for host in &self.hosts {
            out.push(format!("host {} {}", encode(&host.name), host.address));
        }
        mounts(&mut out, "volume", &self.volumes);
        mounts(&mut out, "bind", &self.binds);
        for file in &self.files {
            let path = encode(&file.path);
            let (index, mode) = (file.index, file.mode);
            let (uid, gid) = (file.uid, file.gid);
            out.push(format!("file {index} {path} {mode:04o} {uid} {gid}"));
        }
        for tmpfs in &self.tmpfs {
            let path = encode(&tmpfs.path);
            let bytes = tmpfs.bytes.map_or("-".into(), |b| b.to_string());
            let mode = tmpfs.mode.map_or("-".into(), |m| format!("{m:04o}"));
            let access = access(tmpfs.read_only);
            out.push(format!("tmpfs {path} {bytes} {mode} {access}"));
        }
        if self.read_only {
            out.push("readonly".into());
        }
        if self.init {
            out.push("init".into());
        }
        if let Some(bytes) = self.memory {
            out.push(format!("memory {bytes}"));
        }
        if let Some(health) = &self.health {
            out.push(format!(
                "health {} {} {}",
                health.timeout_ms, health.retries, health.start_period_ms
            ));
            words(&mut out, "harg", &health.args);
        }
        for (service, until) in &self.after {
            let until = match until {
                Until::Started => "started",
                Until::Healthy => "healthy",
                Until::Completed => "completed",
            };
            out.push(format!("after {service} {until}"));
        }
        out
    }

    /// The words whose number and length are limited.
    fn words(&self) -> impl Iterator<Item = &String> {
        let health = self.health.iter().flat_map(|h| &h.args);
        self.args.iter().chain(&self.env).chain(health)
    }

    fn paths(&self) -> impl Iterator<Item = &String> {
        let mounted = self.volumes.iter().chain(&self.binds).map(|m| &m.path);
        let files = self.files.iter().map(|f| &f.path);
        mounted
            .chain(files)
            .chain(self.tmpfs.iter().map(|t| &t.path))
    }

    fn check(&self) -> Result<(), String> {
        self.check_words()?;
        self.check_env()?;
        self.check_after()?;
        self.check_names()?;
        self.check_numbers()
    }

    fn check_words(&self) -> Result<(), String> {
        for word in self.words() {
            if word.len() > MAX_WORD_BYTES {
                return Err(format!(
                    "one of its arguments or variables is over {} KiB, the most there can be",
                    MAX_WORD_BYTES / 1024
                ));
            }
        }
        let paths = || self.paths().chain([&self.cwd]);
        if paths().any(|path| path.len() > MAX_PATH_BYTES) {
            return Err(format!(
                "one of its paths is over {MAX_PATH_BYTES} bytes, the most there can be"
            ));
        }
        if !self.paths().all(|p| is_full_path(p)) || (self.cwd != "/" && !is_full_path(&self.cwd)) {
            return Err(
                "one of its paths is not a full path, or has an empty part, `.` or `..` in it"
                    .into(),
            );
        }
        if self.words().chain(paths()).any(|word| word.contains('\0')) {
            return Err("one of its arguments, variables or paths has a NUL byte".into());
        }
        let programs = [Some(&self.args), self.health.as_ref().map(|h| &h.args)];
        let has_program = |args: &Vec<String>| args.first().is_some_and(|a| !a.is_empty());
        if !programs.into_iter().flatten().all(has_program) {
            return Err("its command or health check does not name a program".into());
        }
        Ok(())
    }

    fn check_env(&self) -> Result<(), String> {
        let is_variable = |v: &String| v.find('=').is_some_and(|at| at > 0);
        if !self.env.iter().all(is_variable) {
            return Err("one of its variables is not of the form NAME=value".into());
        }
        Ok(())
    }

    fn check_after(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        if !self.after.iter().all(|(service, _)| seen.insert(service)) {
            return Err("it waits for one service twice".into());
        }
        Ok(())
    }

    fn check_names(&self) -> Result<(), String> {
        if !is_name(&self.hostname, MAX_HOSTNAME_BYTES) {
            return Err(format!(
                "its host name must have 1 to {MAX_HOSTNAME_BYTES} letters, digits, `.`, `_` and `-`. Set another `hostname`"
            ));
        }
        let hosts = self.hosts.iter().map(|h| &h.name);
        let names = self.nets.iter().flat_map(|n| &n.names).chain(hosts);
        if !names
            .chain([&self.name])
            .all(|n| is_name(n, MAX_NAME_BYTES))
        {
            return Err(format!(
                "its name, and each name it has on a network, must have 1 to {MAX_NAME_BYTES} letters, digits, `.`, `_` and `-`"
            ));
        }
        Ok(())
    }

    fn check_numbers(&self) -> Result<(), String> {
        let sizes = self.tmpfs.iter().filter_map(|t| t.bytes);
        if !sizes
            .chain(self.memory)
            .all(|b| (1..=MAX_LIMIT_BYTES).contains(&b))
        {
            return Err(format!(
                "a limit of its memory or of a tmpfs must be 1 to {MAX_LIMIT_BYTES} bytes"
            ));
        }
        let modes = self.tmpfs.iter().filter_map(|t| t.mode);
        if !modes
            .chain(self.files.iter().map(|f| f.mode))
            .all(|m| m <= MAX_MODE)
        {
            return Err(format!(
                "one of its files or tmpfs has a mode over {MAX_MODE:o}"
            ));
        }
        if self.groups.len() > MAX_GROUPS {
            return Err(format!(
                "its user is in over {MAX_GROUPS} groups, the most there can be"
            ));
        }
        let of_files = self.files.iter().flat_map(|f| [&f.uid, &f.gid]);
        let mut ids = self
            .groups
            .iter()
            .chain([&self.uid, &self.gid])
            .chain(of_files);
        if ids.any(|id| *id > MAX_NUMBER) {
            return Err(format!(
                "its user or a group has a number over {MAX_NUMBER}"
            ));
        }
        let right = |h: &Health| {
            (1..=MAX_NUMBER).contains(&h.timeout_ms)
                && (1..=MAX_RETRIES).contains(&h.retries)
                && h.start_period_ms <= MAX_NUMBER
        };
        if !self.health.as_ref().is_none_or(right) {
            return Err(format!(
                "its health check needs a timeout of 1 ms to 24 days, 1 to {MAX_RETRIES} retries and a start period of up to 24 days"
            ));
        }
        Ok(())
    }
}

/// Whether `name` can go into the guest's `/etc/hosts` and on a line of its console.
fn is_name(name: &str, most: usize) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    (1..=most).contains(&name.len()) && name.bytes().all(plain)
}

/// Whether `path` starts at `/` and names a place below it, part by part.
fn is_full_path(path: &str) -> bool {
    path.strip_prefix('/')
        .is_some_and(|rest| rest.split('/').all(|part| !matches!(part, "" | "." | "..")))
}

impl Plan {
    /// Reads a plan that [`Plan::to_text`] wrote. Anything else is refused.
    pub fn parse(text: &str) -> Result<Plan, String> {
        read::parse(text)
    }

    /// The text of the plan, or why there can be none. Nothing of a value is in the message.
    pub fn to_text(&self) -> Result<String, String> {
        let count = |what: &str, count: usize, most: usize| {
            if count > most {
                return Err(format!("there are {count} {what}; {most} is the most"));
            }
            Ok(())
        };
        count("services", self.services.len(), MAX_SERVICES)?;
        count("networks", self.networks.len(), MAX_NETWORKS)?;
        let words = self.services.iter().flat_map(Service::words).count();
        count("arguments and variables in all", words, MAX_WORDS)?;
        let mounts = self.services.iter().flat_map(Service::paths).count();
        count("mounts, secrets and configs in all", mounts, MAX_MOUNTS)?;
        let hosts = self.services.iter().map(|s| s.hosts.len()).sum();
        count("`extra_hosts` in all", hosts, MAX_HOSTS)?;
        let is_network =
            |name: &String| !name.is_empty() && !name.contains(|c: char| c.is_ascii_control());
        if !self.networks.iter().all(is_network) {
            return Err("a network has no name, or one with a control character".into());
        }
        for (number, service) in self.services.iter().enumerate() {
            // A pack can come from anybody, and its text is shown on a terminal.
            let name = match is_name(&service.name, MAX_NAME_BYTES) {
                true => service.name.clone(),
                false => number.to_string(),
            };
            service
                .check()
                .map_err(|why| format!("service {name}: {why}"))?;
        }
        let mut lines = vec![FIRST_LINE.to_string()];
        for (index, name) in self.networks.iter().enumerate() {
            lines.push(format!("network {index} {}", encode(name)));
        }
        for (index, service) in self.services.iter().enumerate() {
            lines.extend(service.lines(index));
        }
        lines.push(LAST_LINE.into());
        let text = lines.join("\n") + "\n";
        if text.len() > MAX_PLAN_BYTES {
            return Err(format!(
                "the commands, variables and paths of the services take {} KiB as the guest reads them; {} KiB is the most",
                text.len().div_ceil(1024),
                MAX_PLAN_BYTES / 1024
            ));
        }
        Ok(text)
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
