//! Reads a plan back. Every line is read into a [`Plan`], which must then give the same text again: that one comparison settles
//! the order of the lines, how words are written and every limit, and it cannot come to differ from what is written.
use super::{
    File, Health, Host, Mount, Net, Plan, Role, Service, Tmpfs, Until, FIRST_LINE, LAST_LINE,
    MAX_PLAN_BYTES,
};
use std::collections::BTreeSet;
use std::str::FromStr;

const UNKNOWN: &str = "it has a line that this version does not know";

fn decode(word: &str) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(word.len());
    let mut rest = word.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        if *first != b'%' {
            bytes.push(*first);
            rest = after;
            continue;
        }
        let digits = after.get(..2).and_then(|d| std::str::from_utf8(d).ok());
        let byte = digits.and_then(|d| u8::from_str_radix(d, 16).ok());
        bytes.push(byte.ok_or(UNKNOWN)?);
        rest = &after[2..];
    }
    String::from_utf8(bytes).map_err(|_| "a word in it is not text".into())
}

fn number<T: FromStr>(word: &str) -> Result<T, String> {
    word.parse().map_err(|_| UNKNOWN.to_string())
}

fn octal(word: &str) -> Result<u32, String> {
    u32::from_str_radix(word, 8).map_err(|_| UNKNOWN.to_string())
}

fn optional<T>(word: &str, read: fn(&str) -> Result<T, String>) -> Result<Option<T>, String> {
    (word != "-").then(|| read(word)).transpose()
}

fn list<T>(word: &str, read: fn(&str) -> Result<T, String>) -> Result<Vec<T>, String> {
    word.split(',').map(read).collect()
}

fn read_only(word: &str) -> bool {
    word == "ro"
}

fn role(word: &str) -> Result<Role, String> {
    match word {
        "service" => Ok(Role::Service),
        "test" => Ok(Role::Test),
        _ => Err(UNKNOWN.into()),
    }
}

fn until(word: &str) -> Result<Until, String> {
    match word {
        "started" => Ok(Until::Started),
        "healthy" => Ok(Until::Healthy),
        "completed" => Ok(Until::Completed),
        _ => Err(UNKNOWN.into()),
    }
}

fn empty_service(name: String, role: Role) -> Service {
    Service {
        name,
        role,
        image: 0,
        args: Vec::new(),
        env: Vec::new(),
        cwd: String::new(),
        uid: 0,
        gid: 0,
        groups: Vec::new(),
        hostname: String::new(),
        nets: Vec::new(),
        hosts: Vec::new(),
        volumes: Vec::new(),
        binds: Vec::new(),
        files: Vec::new(),
        tmpfs: Vec::new(),
        read_only: false,
        init: false,
        memory: None,
        health: None,
        after: Vec::new(),
    }
}

fn mount(index: &str, path: &str, access: &str) -> Result<Mount, String> {
    Ok(Mount {
        index: number(index)?,
        path: decode(path)?,
        read_only: read_only(access),
    })
}

impl Service {
    fn read_line(&mut self, words: &[&str]) -> Result<(), String> {
        match words {
            ["image", k] => self.image = number(k)?,
            ["arg", word] => self.args.push(decode(word)?),
            ["env", word] => self.env.push(decode(word)?),
            ["cwd", path] => self.cwd = decode(path)?,
            ["user", uid, gid] => (self.uid, self.gid) = (number(uid)?, number(gid)?),
            ["groups", gids] => self.groups = list(gids, number)?,
            ["hostname", name] => self.hostname = decode(name)?,
            ["net", network, names] => self.nets.push(Net {
                network: number(network)?,
                names: list(names, decode)?,
            }),
            ["host", name, address] => self.hosts.push(Host {
                name: decode(name)?,
                address: number(address)?,
            }),
            ["volume", index, path, access] => self.volumes.push(mount(index, path, access)?),
            ["bind", index, path, access] => self.binds.push(mount(index, path, access)?),
            ["file", index, path, mode, uid, gid] => self.files.push(File {
                index: number(index)?,
                path: decode(path)?,
                mode: octal(mode)?,
                uid: number(uid)?,
                gid: number(gid)?,
            }),
            ["tmpfs", path, bytes, mode, access] => self.tmpfs.push(Tmpfs {
                path: decode(path)?,
                bytes: optional(bytes, number)?,
                mode: optional(mode, octal)?,
                read_only: read_only(access),
            }),
            ["readonly"] => self.read_only = true,
            ["init"] => self.init = true,
            ["memory", bytes] => self.memory = Some(number(bytes)?),
            ["health", timeout, retries, start_period] => {
                self.health = Some(Health {
                    timeout_ms: number(timeout)?,
                    retries: number(retries)?,
                    start_period_ms: number(start_period)?,
                    args: Vec::new(),
                });
            }
            ["harg", word] => {
                let health = self.health.as_mut().ok_or(UNKNOWN)?;
                health.args.push(decode(word)?);
            }
            ["after", service, how] => self.after.push((number(service)?, until(how)?)),
            _ => return Err(UNKNOWN.into()),
        }
        Ok(())
    }
}

/// What can only be said of the whole.
fn check_whole(plan: &Plan) -> Result<(), String> {
    let count = plan.services.len();
    let tests = plan.services.iter().filter(|s| s.role == Role::Test);
    if tests.count() != 1 {
        return Err("it does not have exactly one test".into());
    }
    let mut names = BTreeSet::new();
    for (place, service) in plan.services.iter().enumerate() {
        if !names.insert(&service.name) {
            return Err("two of its services have one name".into());
        }
        let mut networks = BTreeSet::new();
        let is_known = |net: &Net| net.network < plan.networks.len();
        if !service
            .nets
            .iter()
            .all(|n| is_known(n) && networks.insert(n.network))
        {
            return Err("a service is on a network that is not there, or on one twice".into());
        }
        // The packer puts each service after those it waits for, so an order to start in always exists.
        let can_wait = |(other, how): &(usize, Until)| {
            *other < place.min(count)
                && plan.services[*other].role == Role::Service
                && (*how != Until::Healthy || plan.services[*other].health.is_some())
        };
        if !service.after.iter().all(can_wait) {
            return Err("a service waits for something that cannot come".into());
        }
    }
    Ok(())
}

pub(super) fn parse(text: &str) -> Result<Plan, String> {
    if text.len() > MAX_PLAN_BYTES {
        return Err("it is too long".into());
    }
    let mut lines = text.lines();
    if lines.next() != Some(FIRST_LINE) {
        return Err("it is of a version that this build does not know".into());
    }
    let mut plan = Plan {
        networks: Vec::new(),
        services: Vec::new(),
    };
    for line in lines.take_while(|line| *line != LAST_LINE) {
        let words: Vec<&str> = line.split(' ').collect();
        match (words.as_slice(), plan.services.last_mut()) {
            (["network", _, name], _) => plan.networks.push(decode(name)?),
            (["service", _, name, what], _) => {
                let service = empty_service(decode(name)?, role(what)?);
                plan.services.push(service);
            }
            (words, Some(service)) => service.read_line(words)?,
            (_, None) => return Err(UNKNOWN.into()),
        }
    }
    if plan.to_text()? != text {
        return Err("its lines are not as this version writes them".into());
    }
    check_whole(&plan)?;
    Ok(plan)
}
