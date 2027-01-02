//! Several restores of one save at the same moment (`HAIRSPRING_DHYVE_SEEDS_AT_ONCE`, experimental, off by default), each on a
//! host core of its own.
//!
//! The host lock is as strong as for one trial. It is taken once and held until every VM of the group has ended and the save has
//! been checked again, so another run waits and is then told that another run holds the host. Under it, in this order: no VM of
//! this backend may be there already; the names are given out; the save is checked; the memory and the disk are enough for all;
//! the VMs are started one after another, each as a trial alone is (its own name, folder, socket, endpoint and guard, and the
//! module looked at before the start); each is waited for on a thread of its own; the save is checked once more. No result
//! leaves here before that last check: a save that is not what it was voids them all.
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::host::{ENV_SEEDS_AT_ONCE, MAX_SEEDS_AT_ONCE};
use crate::layout::RunPaths;
use crate::logs::{dir_bytes, len_now};
use crate::prepare::Prepared;
use crate::session::Session;
use crate::spawn::Spawner;
use crate::trial::{TrialRun, FIRST_RESTORE_RUN};
use crate::vmname::{is_selector_name, Stamp, VmName};
use std::path::{Path, PathBuf};
use std::time::Instant;

const MIB: u64 = 1024 * 1024;
/// What the module takes for each VM beside the guest's memory: its log ring.
const BESIDE_GUEST_MIB: u64 = 128;
/// What is left to the host.
const HOST_MEMORY_MIB: u64 = 4096;

type Outcome = Result<TrialRun, InfraError>;

/// The free memory that `vms` VMs with guests of `memory_bytes` need, in MiB.
fn memory_needed_mib(vms: u64, memory_bytes: u64) -> u64 {
    vms * (memory_bytes / MIB + BESIDE_GUEST_MIB) + HOST_MEMORY_MIB
}

/// The memory the host can give, in MiB: free pages, inactive ones, and the ZFS cache, which shrinks when memory is asked for. A
/// host without ZFS does not say the last one. `None` when one of the others cannot be read.
fn memory_available_mib(read: impl Fn(&str) -> Option<String>) -> Option<u64> {
    let number = |name: &str| read(name)?.trim().parse::<u64>().ok();
    let pages =
        number("vm.stats.vm.v_free_count")?.saturating_add(number("vm.stats.vm.v_inactive_count")?);
    let cache = number("kstat.zfs.misc.arcstats.size").unwrap_or(0);
    Some(
        pages
            .saturating_mul(number("hw.pagesize")?)
            .saturating_add(cache)
            / MIB,
    )
}

/// The copies of a guest's memory under the state directory. A run removes its own, so one that is there under the host lock was left
/// by an earlier run: one that was killed, or one that was told to keep all its files.
fn memory_copies(state_dir: &Path) -> Vec<PathBuf> {
    let list = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    let mut found: Vec<PathBuf> = list(&state_dir.join("runs"))
        .iter()
        .flat_map(|stamp| list(stamp))
        .map(|run| run.join("state_mem.bin"))
        .filter(|file| len_now(file) > 0)
        .collect();
    found.sort();
    found
}

/// The folders of a group, removed when a panic ends it: nobody gets its results, so nobody else would remove the copies of guest
/// memory in them. Dropped after the threads have been joined, when no VM writes there any more.
struct RemoveOnPanic<'a> {
    session: &'a Session,
    runs: Vec<RunPaths>,
}

impl Drop for RemoveOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for run in &self.runs {
                self.session.clean_run(run, false);
            }
        }
    }
}

impl Session {
    /// How many seeds this session runs at once.
    pub(crate) fn seeds_at_once(&self) -> u32 {
        if self.host.session_stamp.is_some() {
            1
        } else {
            self.host.seeds_at_once
        }
    }

    /// Said and checked at the start of a run, before its prepare, when more than one seed at a time was asked for: what an earlier
    /// run that was killed left behind. A VM that is still there is an error, because it may be running on one of the cores.
    pub(crate) fn start_several(&self) -> Result<(), InfraError> {
        if self.host.seeds_at_once == 1 {
            return Ok(());
        }
        if self.seeds_at_once() == 1 {
            self.say(format!(
                "{ENV_SEEDS_AT_ONCE} has no effect with HAIRSPRING_DHYVE_STAMP: a session with its own stamp runs one seed at a time"
            ));
            return Ok(());
        }
        self.check_access()?;
        let _lock = self.lock()?;
        self.no_vm_is_there()?;
        let copies = memory_copies(&self.host.state_dir);
        if !copies.is_empty() {
            let bytes: u64 = copies.iter().map(|f| len_now(f)).sum();
            let names: Vec<String> = copies.iter().map(|f| f.display().to_string()).collect();
            self.say(format!(
                "{} MiB of copies of guest memory from an earlier run are in the state directory; when no command is running they can be deleted: {}",
                bytes.div_ceil(MIB),
                names.join(", ")
            ));
        }
        let cores: Vec<String> = self
            .host
            .cores()
            .take(self.seeds_at_once() as usize)
            .map(|c| c.to_string())
            .collect();
        self.say(format!(
            "experimental: up to {} seeds at once, on host cores {}",
            cores.len(),
            cores.join(", ")
        ));
        Ok(())
    }

    /// Whether the host has no VM named by this backend. Under the host lock none of another run in this state directory can be
    /// there, so one that is was left behind, or belongs to a run in another state directory.
    pub(crate) fn no_vm_is_there(&self) -> Result<(), InfraError> {
        let entries = match std::fs::read_dir(&self.host.vmm_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(InfraError::io("read the list of VMs", &e)),
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| is_selector_name(n))
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        names.sort();
        for text in &names {
            let what_to_do = VmName::parse(text).map_or_else(String::new, |name| {
                let command = self.spawner(&name.stamp()).manual_destroy_command(&name);
                format!("; if no other run is active, destroy it, as this user, with `{command}`")
            });
            self.warn(format!("the VM {text} is on this host{what_to_do}"));
        }
        // The names alone: a long error is cut short where it is shown, and the commands are in the warnings.
        Err(InfraError::new(
            InfraKind::OtherVms,
            format!(
                "{}; it belongs to another run or was left by one that was killed, and several seeds at once need its core",
                names.join(", ")
            ),
        ))
    }

    /// Whether the memory and the disk are enough for `vms` VMs together.
    pub(crate) fn room_for(
        &self,
        vms: u64,
        spawner: &Spawner,
        saved: &Path,
    ) -> Result<(), InfraError> {
        let memory = self.host.shape.memory_bytes();
        let need = memory_needed_mib(vms, memory);
        let what_to_do = if vms == 1 {
            "for one seed".to_string()
        } else {
            format!("for {vms} seeds at once; set {ENV_SEEDS_AT_ONCE} lower")
        };
        match memory_available_mib(|name| spawner.sysctl_line(name)) {
            Some(free) if free >= need => {}
            Some(free) => {
                return Err(InfraError::new(
                    InfraKind::LowMemory,
                    format!("{free} MiB free, {need} MiB needed {what_to_do}"),
                ))
            }
            None => {
                return Err(InfraError::new(
                    InfraKind::LowMemory,
                    format!("the free memory could not be read, {need} MiB needed {what_to_do}"),
                ))
            }
        }
        let free = spawner.free_kib(&self.host.state_dir)?;
        let need = self
            .trial_bounds()
            .required_free_kib_at_once(vms, memory, dir_bytes(saved));
        if free < need {
            return Err(InfraError::new(
                InfraKind::LowSpace,
                format!("{free} KiB free, {need} KiB needed {what_to_do}"),
            ));
        }
        Ok(())
    }

    /// Restores the checkpoint in `prepared` once for each of `inputs` (one to three), all at the same time. `first` is the ordinal
    /// of the first. The results are in the order of `inputs`. There are fewer when a start failed: that error is the last one, the
    /// restores started before it have run to their end, and none after it was started. An error that concerns them all is the only
    /// one.
    pub fn restore_group(
        &self,
        prepared: &Prepared,
        first: u32,
        inputs: &[Inputs],
    ) -> Vec<Outcome> {
        self.group(prepared, first, inputs)
            .unwrap_or_else(|e| vec![Err(e)])
    }

    fn group(
        &self,
        prepared: &Prepared,
        first: u32,
        inputs: &[Inputs],
    ) -> Result<Vec<Outcome>, InfraError> {
        if self.crash || !(1..=MAX_SEEDS_AT_ONCE as usize).contains(&inputs.len()) {
            return Err(InfraError::new(
                InfraKind::Settings,
                "that many VMs may not run at once",
            ));
        }
        let limit = self.before_restore(prepared)?;
        // A session for each VM, which differs in its core alone.
        let sessions: Vec<Session> = self
            .host
            .cores()
            .take(inputs.len())
            .map(|core| {
                let mut own = self.clone();
                own.host.core = core;
                own
            })
            .collect();
        let lock = self.lock()?;
        self.no_vm_is_there()?;
        let names = (first.saturating_add(FIRST_RESTORE_RUN)..)
            .take(inputs.len())
            .map(|number| self.restore_name(&lock, prepared, number))
            .collect::<Result<Vec<_>, _>>()?;
        if !prepared.record.unchanged() {
            return Err(InfraError::bare(InfraKind::CheckpointChanged));
        }
        self.room_for(
            inputs.len() as u64,
            &self.restore_spawner(prepared, &prepared.stamp, limit),
            &prepared.record.dir,
        )?;
        let _folders = RemoveOnPanic {
            session: self,
            runs: names
                .iter()
                .map(|(stamp, name)| self.layout.run_paths(stamp, name))
                .collect(),
        };
        let mut runs: Vec<Outcome> = std::thread::scope(|scope| {
            let mut started = Vec::new();
            for ((own, (stamp, name)), inputs) in sessions.iter().zip(names).zip(inputs) {
                match own.start_one(prepared, stamp, name, *inputs, limit) {
                    // Waited for from its start, so that its time and its logs are watched while the next one starts.
                    Ok(running) => started.push(Ok(scope.spawn(move || own.end_one(running)))),
                    Err(e) => {
                        started.push(Err(e));
                        break;
                    }
                }
            }
            // All of them are waited for before a panic in one goes on.
            let ended: Vec<_> = started.into_iter().map(|s| s.map(|t| t.join())).collect();
            ended
                .into_iter()
                .map(|s| s.and_then(|t| t.unwrap_or_else(|p| std::panic::resume_unwind(p))))
                .collect()
        });
        if runs.iter().any(Result::is_ok) && !prepared.record.unchanged() {
            for run in &mut runs {
                if let Ok(trial) = run {
                    self.clean_trial(trial, true);
                    *run = Err(InfraError::new(
                        InfraKind::CheckpointChanged,
                        "seen after the seeds that ran at once had ended, so none of them counts",
                    ));
                }
            }
        }
        drop(lock);
        Ok(runs)
    }

    fn start_one(
        &self,
        prepared: &Prepared,
        stamp: Stamp,
        name: VmName,
        inputs: Inputs,
        limit: u64,
    ) -> Result<crate::trial::Running<'_>, InfraError> {
        let started = Instant::now();
        let run: RunPaths = self.layout.run_paths(&stamp, &name);
        let spawner = self.restore_spawner(prepared, &stamp, limit);
        self.make_dirs(&run)
            .and_then(|()| {
                self.start_restore(prepared, spawner, stamp, name, inputs, limit, started)
            })
            .inspect_err(|_| self.clean_run(&run, false))
    }

    fn end_one(&self, running: crate::trial::Running<'_>) -> Outcome {
        let run = running.run.clone();
        self.see_out(running)
            .map(|ended| self.collect(ended))
            .inspect_err(|_| self.clean_run(&run, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(cache: Option<&'static str>, free: &'static str) -> impl Fn(&str) -> Option<String> {
        move |name| {
            match name {
                "hw.pagesize" => Some("4096\n"),
                "vm.stats.vm.v_free_count" => Some(free),
                "vm.stats.vm.v_inactive_count" => Some("512"),
                "kstat.zfs.misc.arcstats.size" => cache,
                _ => None,
            }
            .map(String::from)
        }
    }

    #[test]
    fn the_memory_the_host_can_give_is_the_free_the_inactive_and_the_cache() {
        assert_eq!(memory_available_mib(host(None, "256")), Some(3));
        assert_eq!(memory_available_mib(host(Some("1048576"), "256")), Some(4));
        assert_eq!(memory_available_mib(host(None, "")), None);
        assert_eq!(memory_available_mib(|_| None), None);
    }

    #[test]
    fn three_guests_of_3_gib_need_13_gib_and_what_is_beside_them() {
        assert_eq!(memory_needed_mib(3, 3072 * MIB), 3 * 3200 + 4096);
    }
}
