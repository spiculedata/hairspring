//! Builds the environment identity for a run: the host, the Hermit executable and the guest's inputs.
use crate::env::guest_env;
use crate::exec::{resolve_bin, ProcessSpec};
use crate::hermit_version::{self, Asked};
use crate::host_identity::{self, GuestInputs, HermitIdentity, HostSources};
use hairspring_core::environment::{sha256_file, EnvironmentIdentity};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

pub struct EnvironmentProbe {
    sources: HostSources,
    /// `hermit --version` answers, by the hash of the executable that gave them, so an upgrade in place is asked again.
    versions: Mutex<BTreeMap<String, String>>,
    /// Executables whose `--version` ran and did not answer. They are not asked again for the backend's lifetime, so a
    /// build that hangs costs one probe, not one per run. An upgrade in place changes the hash and so is asked afresh.
    /// One that could not be started is not among them: that can pass, and is asked again by the next run.
    silent: Mutex<BTreeSet<String>>,
}

impl EnvironmentProbe {
    pub fn new(sources: HostSources) -> Self {
        EnvironmentProbe {
            sources,
            versions: Mutex::new(BTreeMap::new()),
            silent: Mutex::new(BTreeSet::new()),
        }
    }

    pub fn with_sources(self, sources: HostSources) -> Self {
        EnvironmentProbe { sources, ..self }
    }

    fn hermit(&self, configured: &Path) -> HermitIdentity {
        let bin = resolve_bin(configured);
        let Ok(sha256) = sha256_file(&bin) else {
            return HermitIdentity::default();
        };
        let cached = self
            .versions
            .lock()
            .ok()
            .and_then(|map| map.get(&sha256).cloned());
        let known_silent = self
            .silent
            .lock()
            .is_ok_and(|silent| silent.contains(&sha256));
        let version = cached.or_else(|| {
            if known_silent {
                return None;
            }
            let asked = match hermit_version::ask(&bin) {
                Asked::Version(asked) => asked,
                Asked::NotKnown => return None,
                Asked::NoAnswer => {
                    if let Ok(mut silent) = self.silent.lock() {
                        silent.insert(sha256.clone());
                    }
                    return None;
                }
            };
            if let Ok(mut map) = self.versions.lock() {
                map.insert(sha256.clone(), asked.clone());
            }
            Some(asked)
        });
        HermitIdentity {
            sha256: Some(sha256),
            version,
        }
    }

    /// The environment this run would record, or that a replay compares against.
    pub fn identity(
        &self,
        hermit_bin: &Path,
        extra_env_names: &[String],
        p: &ProcessSpec,
    ) -> EnvironmentIdentity {
        let env = guest_env(p.command, p.env);
        host_identity::collect(
            &self.sources,
            &self.hermit(hermit_bin),
            &GuestInputs {
                command: p.command,
                cwd: p.cwd,
                env: &env,
                extra_env_names,
                hermit_args: p.hermit_args,
                pass_env: p.pass_env,
            },
        )
    }
}
