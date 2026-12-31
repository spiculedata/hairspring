//! Makes the plan of the guest from a project whose keys were all answered, and lists what has to be copied for it. Every
//! service is checked before an image is exported. Users are looked up later, because that needs the files of the images.
use crate::across;
use crate::image::{Config, Image};
use crate::mounts;
use crate::near::near;
use crate::order;
use crate::places::{self, Places};
use crate::settings;
use crate::tmpfs;
use hairspring_pack::cpio::MODE_BITS;
use hairspring_pack::plan::{File, Host, Mount, Net, Plan, Role, Service, Tmpfs, Until};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FORM: &str = "is not written in a form this command knows";
const SECRET_MODE: u32 = 0o444;
const SECRETS_FOLDER: &str = "/run/secrets";
const DEFAULT_NETWORK: &str = "default";

/// A file or folder that is mounted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Bind {
    /// Its real path.
    Path(PathBuf),
    /// It does not exist, and Docker would make an empty folder.
    Missing(PathBuf),
}

impl Bind {
    pub(crate) fn path(&self) -> &Path {
        let (Bind::Path(path) | Bind::Missing(path)) = self;
        path
    }
}

/// The user, the group and the mode of a file.
type Rights = (u32, u32, u32);

/// Where the bytes of a secret or config come from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    File(PathBuf),
    Variable(String),
}

#[derive(Debug)]
pub(crate) struct Built {
    pub(crate) plan: Plan,
    /// The `user` of each service in the plan, as written.
    pub(crate) users: Vec<String>,
    /// What `binds/<k>.cpio` and `files/<k>` hold, by `k`.
    pub(crate) binds: Vec<Bind>,
    pub(crate) files: Vec<Source>,
    pub(crate) notices: Vec<String>,
}

/// The place of `item` in `items`, where it is put if it is not there.
fn place<T: PartialEq>(items: &mut Vec<T>, item: T) -> usize {
    let found = items.iter().position(|i| *i == item);
    found.unwrap_or_else(|| {
        items.push(item);
        items.len() - 1
    })
}

struct Builder<'a> {
    project: &'a Value,
    project_dir: &'a Path,
    test: &'a str,
    /// The service that is being looked at.
    name: String,
    /// The names of the services by their number in the plan.
    order: Vec<&'a str>,
    networks: Vec<String>,
    /// The names of volumes, or None for one that has no name.
    volumes: Vec<Option<String>>,
    binds: Vec<Bind>,
    files: Vec<Source>,
    notices: Vec<String>,
}

fn text<'a>(service: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match &service[key] {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text)),
        _ => Err(format!("`{key}` {FORM}")),
    }
}

fn items<'a>(service: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    service[key].as_array().into_iter().flatten()
}

impl<'a> Builder<'a> {
    fn service(&self, name: &str) -> &'a Value {
        &self.project["services"][name]
    }

    fn nets(&mut self, name: &str, service: &Value) -> Result<Vec<Net>, String> {
        if service["network_mode"] == "none" {
            return Ok(Vec::new());
        }
        let usual = Map::from_iter([(DEFAULT_NETWORK.to_string(), Value::Null)]);
        let networks = service["networks"].as_object().unwrap_or(&usual);
        let project = self.project["name"].as_str().unwrap_or_default();
        // Docker finds a container by its own name too, and Compose gives it this one.
        let container = match text(service, "container_name")? {
            Some(own) => own.to_string(),
            None => format!("{project}-{name}-1"),
        };
        let hostname = text(service, "hostname")?.map(str::to_string);
        let mut nets = Vec::new();
        for (network, use_) in networks {
            let mut names = vec![name.to_string(), container.clone()];
            names.extend(settings::texts(use_, "aliases")?.unwrap_or_default());
            names.extend(hostname.clone());
            let mut seen = BTreeSet::new();
            names.retain(|name| seen.insert(name.clone()));
            nets.push(Net {
                network: place(&mut self.networks, network.clone()),
                names,
            });
        }
        nets.sort_by_key(|net| net.network);
        Ok(nets)
    }

    fn bind(&mut self, mount: &Value) -> Result<usize, String> {
        let source = Path::new(mount["source"].as_str().unwrap_or_default());
        let real = mounts::resolve(source).filter(|p| p.starts_with(self.project_dir));
        let real = real.ok_or("a file or folder it mounts has moved out of the project folder")?;
        let bind = if real.symlink_metadata().is_ok() {
            Bind::Path(real)
        } else {
            Bind::Missing(real)
        };
        Ok(place(&mut self.binds, bind))
    }

    fn mounts(&mut self, service: &Value, places: &mut Places) -> Result<Mounted, String> {
        let mut mounted = Mounted::default();
        for mount in items(service, "volumes") {
            let path = places.take(mount["target"].as_str().unwrap_or_default())?;
            let read_only = mount["read_only"] == true;
            let at = |index| Mount {
                index,
                path: path.clone(),
                read_only,
            };
            match (mount["type"].as_str(), mount["source"].as_str()) {
                (Some("volume"), Some(name)) => {
                    // Two keys with one name are one volume for Docker.
                    let real = self.project["volumes"][name]["name"].as_str();
                    let real = real.unwrap_or(name).to_string();
                    let index = place(&mut self.volumes, Some(real));
                    mounted.volumes.push(at(index));
                }
                (Some("volume"), None) => {
                    self.volumes.push(None);
                    mounted.volumes.push(at(self.volumes.len() - 1));
                }
                (Some("bind"), _) => mounted.binds.push(at(self.bind(mount)?)),
                (Some("tmpfs"), _) => {
                    let (bytes, mode) = tmpfs::long(&mount["tmpfs"])
                        .ok_or_else(|| format!("`volumes.tmpfs` {FORM}"))?;
                    mounted.tmpfs.push(Tmpfs {
                        path: path.clone(),
                        bytes,
                        mode,
                        read_only,
                    });
                }
                _ => return Err(format!("`volumes` {FORM}")),
            }
        }
        for entry in settings::texts(service, "tmpfs")?.unwrap_or_default() {
            let written = tmpfs::short(&entry);
            mounted.tmpfs.push(Tmpfs {
                path: places.take(written.path)?,
                bytes: written.bytes,
                mode: written.mode,
                read_only: written.read_only,
            });
        }
        Ok(mounted)
    }

    /// A folder that the image declares as a volume can be written to also when the rest cannot, and has the image's files also when
    /// something is mounted above it. Otherwise it needs nothing.
    fn image_volumes(
        &mut self,
        image: &Image,
        read_only: bool,
        places: &mut Places,
        mounted: &mut Mounted,
    ) {
        let above = mounted.paths();
        let is_covered = |path: &str| above.iter().any(|a| path.starts_with(&format!("{a}/")));
        let declared = image
            .config
            .volumes
            .iter()
            .filter_map(|p| places::clean_path(p));
        for path in declared.filter(|path| read_only || is_covered(path)) {
            let path = path.as_str();
            if let Ok(path) = places.take(path) {
                self.volumes.push(None);
                mounted.volumes.push(Mount {
                    index: self.volumes.len() - 1,
                    path,
                    read_only: false,
                });
            }
        }
    }

    /// The owner, group and mode of a secret or config. Compose mounts a file as it is, and takes these keys only for what
    /// comes from a variable.
    fn rights(&mut self, what: &str, used: &Value, source: &Source) -> Result<Rights, String> {
        let written = |key: &str, read: fn(&Value) -> Option<u32>| match &used[key] {
            Value::Null => Ok(None),
            value => read(value)
                .map(Some)
                .ok_or_else(|| format!("`{what}.{key}` {FORM}")),
        };
        // The mode is `"0440"`, which is how Docker prints it.
        let (uid, gid, mode) = (
            written("uid", id)?,
            written("gid", id)?,
            written("mode", octal)?,
        );
        let Source::File(path) = source else {
            return Ok((
                uid.unwrap_or(0),
                gid.unwrap_or(0),
                mode.unwrap_or(SECRET_MODE),
            ));
        };
        let shown = near(self.project_dir, path);
        let found = std::fs::metadata(path)
            .map_err(|e| format!("the file {shown} of `{what}` cannot be read: {e}"))?;
        let own = found.mode() & MODE_BITS;
        let lost = [("uid", uid, 0), ("gid", gid, 0), ("mode", mode, own)];
        let lost = lost
            .iter()
            .filter(|(_, written, has)| written.is_some_and(|w| w != *has));
        let lost: Vec<String> = lost.map(|(key, ..)| format!("`{key}`")).collect();
        let (keys, have) = match lost.as_slice() {
            [] => return Ok((0, 0, own)),
            [one] => (one.clone(), "has"),
            [first @ .., last] => (format!("{} and {last}", first.join(", ")), "have"),
        };
        self.notices.push(format!(
            "service {}: the {keys} in `{what}` {have} no effect, as with Docker Compose: {shown} keeps the mode it has here ({own:04o}), and in the service it belongs to root",
            self.name
        ));
        Ok((0, 0, own))
    }

    fn files(&mut self, service: &Value, places: &mut Places) -> Result<Vec<File>, String> {
        let mut files = Vec::new();
        for (kind, folder) in [("secrets", SECRETS_FOLDER), ("configs", "")] {
            for used in items(service, kind) {
                let name = used["source"].as_str().unwrap_or_default();
                let declared = &self.project[kind][name];
                let source = match (declared["file"].as_str(), declared["environment"].as_str()) {
                    (Some(file), _) => Source::File(file.into()),
                    (None, Some(variable)) => Source::Variable(variable.into()),
                    _ => return Err(format!("`{kind}` names one that the file does not declare")),
                };
                let target = used["target"].as_str().unwrap_or(name);
                let path = if target.starts_with('/') {
                    places.take(target)?
                } else {
                    places.take(&format!("{folder}/{target}"))?
                };
                let (uid, gid, mode) = self.rights(kind, used, &source)?;
                files.push(File {
                    uid,
                    gid,
                    mode,
                    index: place(&mut self.files, source),
                    path,
                });
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    fn after(&self, service: &Value) -> Result<Vec<(usize, Until)>, String> {
        let mut after = Vec::new();
        for (name, how) in service["depends_on"].as_object().into_iter().flatten() {
            if name == self.test {
                return Err(
                    "it waits for the test, which starts only when all others are ready".into(),
                );
            }
            let place = self.order.iter().position(|n| n == name);
            let place = place.ok_or("it waits for a service that is not there")?;
            let until = match how["condition"].as_str() {
                Some("service_started") => Until::Started,
                Some("service_healthy") => Until::Healthy,
                Some("service_completed_successfully") => Until::Completed,
                _ => return Err(format!("`depends_on` {FORM}")),
            };
            after.push((place, until));
        }
        after.sort_by_key(|(place, _)| *place);
        Ok(after)
    }

    /// The variables of a service. A seed that the test has is a stand-in for the one a run gives it, so that the same file works
    /// with Docker alone.
    fn environment(
        &mut self,
        name: &str,
        service: &Value,
        image: &Config,
        hostname: &str,
    ) -> Result<Vec<String>, String> {
        let mut service = service.clone();
        let own = service["environment"].as_object_mut();
        if name == self.test && own.is_some_and(|own| own.remove(settings::SEED).is_some()) {
            self.notices.push(format!(
                "service {name}: its {} is not packed: each run gives it the seed",
                settings::SEED
            ));
        }
        settings::environment(&service, image, hostname)
    }

    fn build(&mut self, name: &str, image: &Image, number: usize) -> Result<Service, String> {
        self.name = name.to_string();
        let service = self.service(name);
        let config = &image.config;
        let hostname = text(service, "hostname")?.unwrap_or(name).to_string();
        let is_test = name == self.test;
        let read_only = service["read_only"] == true;
        let mut places = Places::default();
        let mut mounted = self.mounts(service, &mut places)?;
        let files = self.files(service, &mut places)?;
        self.image_volumes(image, read_only, &mut places, &mut mounted);
        let Mounted {
            mut volumes,
            mut binds,
            mut tmpfs,
        } = mounted;
        volumes.sort_by(|a, b| a.path.cmp(&b.path));
        binds.sort_by(|a, b| a.path.cmp(&b.path));
        tmpfs.sort_by(|a, b| a.path.cmp(&b.path));
        let cwd = text(service, "working_dir")?.unwrap_or(&config.working_dir);
        Ok(Service {
            name: name.to_string(),
            role: if is_test { Role::Test } else { Role::Service },
            image: number,
            args: settings::command(service, config)?,
            env: self.environment(name, service, config, &hostname)?,
            cwd: if cwd.is_empty() {
                "/".into()
            } else {
                places::clean_path(cwd)
                    .ok_or("its `working_dir` is not a full path without `..`")?
            },
            uid: 0,
            gid: 0,
            groups: Vec::new(),
            hostname,
            nets: self.nets(name, service)?,
            hosts: hosts(service)?,
            volumes,
            binds,
            files,
            tmpfs,
            read_only,
            init: service["init"] == true,
            memory: settings::memory_limit(service),
            // Health is looked at only until the save, and the test starts after it.
            health: if is_test {
                None
            } else {
                settings::health(service, config)?
            },
            after: self.after(service)?,
        })
    }
}

#[derive(Default)]
struct Mounted {
    volumes: Vec<Mount>,
    binds: Vec<Mount>,
    tmpfs: Vec<Tmpfs>,
}

impl Mounted {
    fn paths(&self) -> Vec<String> {
        let mounts = self.volumes.iter().chain(&self.binds).map(|m| &m.path);
        mounts
            .chain(self.tmpfs.iter().map(|t| &t.path))
            .cloned()
            .collect()
    }
}

/// The number of a user or group.
pub(crate) fn id(value: &Value) -> Option<u32> {
    match value {
        Value::String(digits) => digits.parse().ok(),
        _ => value.as_u64()?.try_into().ok(),
    }
}

/// The names of `extra_hosts`. One for the computer that Docker runs on has a notice from the check, and is left out.
fn hosts(service: &Value) -> Result<Vec<Host>, String> {
    let mut hosts = Vec::new();
    for entry in settings::texts(service, "extra_hosts")?.unwrap_or_default() {
        match entry.split_once('=') {
            Some((_, "host-gateway")) => {}
            Some((name, address)) => hosts.push(Host {
                name: name.to_string(),
                address: address
                    .parse()
                    .map_err(|_| format!("`extra_hosts` {FORM}"))?,
            }),
            None => return Err(format!("`extra_hosts` {FORM}")),
        }
    }
    Ok(hosts)
}

fn octal(value: &Value) -> Option<u32> {
    let mode = u32::from_str_radix(value.as_str()?, 8).ok()?;
    (mode <= MODE_BITS).then_some(mode)
}

/// Makes the plan. `images` has the image of each service and its number in the pack.
pub(crate) fn build(
    project: &Value,
    project_dir: &Path,
    test: &str,
    images: &BTreeMap<String, (usize, Image)>,
) -> Result<Built, String> {
    let mut builder = Builder {
        project,
        project_dir,
        test,
        name: String::new(),
        order: order::of(project, test)?,
        networks: Vec::new(),
        volumes: Vec::new(),
        binds: Vec::new(),
        files: Vec::new(),
        notices: Vec::new(),
    };
    let (mut services, mut users) = (Vec::new(), Vec::new());
    for name in builder.order.clone() {
        let named = |why| format!("service {name}: {why}");
        let (number, image) = images
            .get(name)
            .ok_or_else(|| named("it has no image".into()))?;
        let own = text(builder.service(name), "user").map_err(named)?;
        users.push(own.unwrap_or(&image.config.user).to_string());
        services.push(builder.build(name, image, *number).map_err(named)?);
    }
    let plan = Plan {
        networks: builder.networks,
        services,
    };
    across::look(&plan, &builder.binds, project_dir, &mut builder.notices)?;
    plan.to_text()?;
    Ok(Built {
        plan,
        users,
        binds: builder.binds,
        files: builder.files,
        notices: builder.notices,
    })
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;
