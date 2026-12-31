//! Packs of Compose projects for tests, made by hand: what `hairspring compose pack` writes, without Docker.
use crate::cpio::{Meta, Writer, S_IFDIR, S_IFLNK, S_IFREG};
use hairspring_core::point::encoding::sha256_hex;
use hairspring_pack::manifest::{Manifest, Member, ServiceImage};
use hairspring_pack::plan::{Health, Net, Plan, Role, Service, Until};
use hairspring_pack::{bind_member, file_member, image_member, tar};
use std::collections::BTreeMap;

/// One entry of an image or a mounted folder.
#[derive(Debug, Clone)]
pub struct TestFile {
    name: String,
    meta: Meta,
    data: Vec<u8>,
    /// Entries of one archive with the same number are names of one file.
    file: Option<u32>,
}

impl TestFile {
    fn new(name: &str, mode: u32, data: &[u8]) -> TestFile {
        TestFile {
            name: name.into(),
            meta: Meta {
                mode,
                uid: 0,
                gid: 0,
                mtime: 0,
            },
            data: data.to_vec(),
            file: None,
        }
    }

    pub fn dir(name: &str) -> TestFile {
        TestFile::new(name, S_IFDIR | 0o755, b"")
    }

    pub fn file(name: &str, data: &[u8]) -> TestFile {
        TestFile::new(name, S_IFREG | 0o755, data)
    }

    pub fn symlink(name: &str, target: &str) -> TestFile {
        TestFile::new(name, S_IFLNK | 0o777, target.as_bytes())
    }

    /// A name of the file `file`. The first one has the bytes.
    pub fn linked(name: &str, data: &[u8], file: u32) -> TestFile {
        TestFile {
            file: Some(file),
            ..TestFile::file(name, data)
        }
    }

    pub fn owned_by(mut self, uid: u32, gid: u32) -> TestFile {
        (self.meta.uid, self.meta.gid) = (uid, gid);
        self
    }
}

fn archive(files: &[TestFile]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    let mut inodes = BTreeMap::new();
    let mut names = BTreeMap::new();
    for file in files.iter().filter_map(|f| f.file) {
        *names.entry(file).or_insert(0) += 1;
    }
    for f in files {
        let links = f.file.map_or(0, |file| names[&file]);
        let name = f.name.as_bytes();
        let written = match f.file.map(|file| (file, inodes.get(&file))) {
            None => writer.entry_as(name, &f.meta, &f.data),
            Some((_, Some(inode))) => writer.another_of(name, &f.meta, *inode, links),
            Some((file, None)) => writer
                .entry_with_links(name, &f.meta, f.data.len() as u64, links, &mut &f.data[..])
                .inspect(|placed| {
                    inodes.insert(file, placed.inode);
                }),
        };
        written.expect("a Vec takes every write");
    }
    writer.finish().expect("a Vec takes every write")
}

fn service(name: &str, role: Role) -> Service {
    Service {
        name: name.into(),
        role,
        image: 0,
        args: vec![format!("/bin/{name}")],
        env: vec!["PATH=/bin".into()],
        cwd: "/".into(),
        uid: 0,
        gid: 0,
        groups: Vec::new(),
        hostname: name.into(),
        nets: vec![Net {
            network: 0,
            names: vec![name.into()],
        }],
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

/// A pack that a test can change before its bytes are made.
#[derive(Debug, Clone)]
pub struct TestPack {
    plan: Plan,
    images: Vec<Vec<TestFile>>,
    binds: Vec<Vec<TestFile>>,
    secrets: Vec<Vec<u8>>,
    notices: Vec<String>,
}

impl TestPack {
    /// The project of the documentation: `db` (0) and `web` (1), both with a health check, and the test `check` (2). It has
    /// one small image until it is given others.
    pub fn shop() -> TestPack {
        let health = Health {
            timeout_ms: 1000,
            retries: 3,
            start_period_ms: 0,
            args: vec!["/bin/ready".into()],
        };
        let mut db = service("db", Role::Service);
        let mut web = service("web", Role::Service);
        let mut check = service("check", Role::Test);
        (db.health, web.health) = (Some(health.clone()), Some(health));
        web.after = vec![(0, Until::Healthy)];
        check.after = vec![(1, Until::Healthy)];
        TestPack {
            plan: Plan {
                networks: vec!["default".into()],
                services: vec![db, web, check],
            },
            images: Vec::new(),
            binds: Vec::new(),
            secrets: Vec::new(),
            notices: Vec::new(),
        }
    }

    pub fn with_image(mut self, files: Vec<TestFile>) -> TestPack {
        self.images.push(files);
        self
    }

    pub fn with_bind(mut self, files: Vec<TestFile>) -> TestPack {
        self.binds.push(files);
        self
    }

    pub fn with_secret(mut self, bytes: &[u8]) -> TestPack {
        self.secrets.push(bytes.to_vec());
        self
    }

    pub fn with_notices(mut self, notices: &[&str]) -> TestPack {
        self.notices = notices.iter().map(|n| n.to_string()).collect();
        self
    }

    pub fn change_service(mut self, index: usize, change: impl FnOnce(&mut Service)) -> TestPack {
        change(&mut self.plan.services[index]);
        self
    }

    /// Gives its one network another name.
    pub fn network(mut self, name: &str) -> TestPack {
        self.plan.networks = vec![name.into()];
        self
    }

    pub fn plan_text(&self) -> String {
        self.plan.to_text().expect("the test's plan is valid")
    }

    pub fn bytes(&self) -> Vec<u8> {
        let small = vec![vec![
            TestFile::dir("bin"),
            TestFile::file("bin/all", b"\x7fELF"),
        ]];
        let images = if self.images.is_empty() {
            &small
        } else {
            &self.images
        };
        let mut members = vec![(
            hairspring_pack::plan::NAME.to_string(),
            self.plan_text().into_bytes(),
        )];
        for image in images {
            let bytes = archive(image);
            members.push((image_member(&sha256_hex(&bytes)), bytes));
        }
        for (k, bind) in self.binds.iter().enumerate() {
            members.push((bind_member(k), archive(bind)));
        }
        for (k, secret) in self.secrets.iter().enumerate() {
            members.push((file_member(k), secret.clone()));
        }
        let service = |s: &Service| ServiceImage {
            service: s.name.clone(),
            image: format!("{}:test", s.name),
            member: members[1 + s.image].0.clone(),
        };
        let is_test = |s: &&Service| s.role == Role::Test;
        let test = self.plan.services.iter().find(is_test);
        let manifest = Manifest {
            members: members
                .iter()
                .map(|(name, bytes)| Member {
                    name: name.clone(),
                    size: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                })
                .collect(),
            notices: self.notices.clone(),
            services: self.plan.services.iter().map(service).collect(),
            test: test.map(|s| s.name.clone()).unwrap_or_default(),
        };
        let mut writer = tar::Writer::new(Vec::new());
        let first = (
            hairspring_pack::manifest::NAME.to_string(),
            manifest.to_json().into_bytes(),
        );
        for (name, bytes) in std::iter::once(&first).chain(&members) {
            let written = writer.file(name, bytes.len() as u64, &mut &bytes[..]);
            written.expect("a Vec takes every write");
        }
        writer.finish().expect("a Vec takes every write")
    }
}
