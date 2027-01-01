//! What a VM start may be given, option by option and value by value. A start gives the VM program this user's device, so an option that names a
//! network backend, a disk, a console device, or a path outside this run's own directory is refused, whatever its name: a
//! network backend may make a library load a kernel module, and a device or a path hands the guest or the VM program a
//! host resource. Every option is allowed once, with the one value the builder gives it, or a plain number where the value
//! is a number, or a path that is exactly one of this run's own files.
use crate::fwcfg::{ASK, FAULTS_FIELD, FIELDS, LOOK};
use crate::host::HostConfig;
use crate::layout::StateLayout;
use crate::vmargs::{guest_core, CMDLINE, CPUS, LOG_MASK, READY_PATTERN, UUID};
use crate::vmname::{Stamp, VmName};
use std::collections::BTreeSet;
use std::path::Path;

/// The restore options after their common prefix, and whether each takes a plain number.
const RESTORE_KEYS: [(&str, bool); 7] = [
    ("kind", false),
    ("stop_seq", true),
    ("branch_count", true),
    ("vtime_ns", true),
    ("probe_id", true),
    ("probe_arg0", true),
    ("vcpu_id", true),
];
const RESTORE_PREFIX: &str = "dhyve.director.restore.";

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn number(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit())
}

const LIMIT_KEY: &str = "deterministic.max_branches";

/// What a start's branch limit option must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitRule {
    /// The limit was not told: every start is refused.
    Untold,
    /// Counted from power-on, the target's own limit: the option, when it is there, has exactly this value. (It has always
    /// been so; a list a reference made without it is still approved.)
    PowerOn(u64),
    /// Counted from the checkpoint: the option is there with exactly this value, or, for `None`, is not there at all. A start
    /// that leaves its limit out when one is expected, or gives one when none is, is refused, so that a trial cannot start
    /// without its limit by mistake.
    Exactly(Option<u64>),
}

/// Whether `args` (the VM program's arguments, the name last) is a start of this session: every value is one the builder
/// gives for the run named by the last argument, whose number is at most `max_run` when there is a bound.
///
/// `limit` is what its branch limit option must be, and `restore_kind` the only kind of stop it may restore.
#[allow(clippy::too_many_arguments)] // Each is one fact the caller already has; there is one caller.
pub(crate) fn start_args_ok(
    host: &HostConfig,
    layout: &StateLayout,
    stamp: &Stamp,
    checkpoint_dir: &Path,
    max_run: Option<u32>,
    limit: LimitRule,
    restore_kind: &str,
    args: &[String],
) -> bool {
    if limit == LimitRule::Untold {
        return false;
    }
    let Some((name_text, options)) = args.split_last() else {
        return false;
    };
    let Some(name) = VmName::parse(name_text).filter(|n| n.stamp() == *stamp && n.within(max_run))
    else {
        return false;
    };
    let run = layout.run_paths(stamp, &name);
    let ckpt = shown(&checkpoint_dir.join("boot"));
    let mut seen = BTreeSet::new();
    let mut at = 0;
    while at < options.len() {
        let (Some(flag), Some(value)) = (options.get(at), options.get(at + 1)) else {
            return false;
        };
        let fixed = |want: &str| (value == want).then(|| flag.clone());
        let key = match flag.as_str() {
            "-c" => fixed(CPUS),
            "-p" => fixed(&guest_core(host)),
            "-m" => fixed(&host.shape.memory_arg()),
            "-s" => fixed("31,lpc"),
            "-l" => fixed("com1,det"),
            "-r" => fixed(&ckpt),
            "-f" => value
                .strip_prefix("name=opt/hs/")
                .and_then(|rest| rest.split_once(",file="))
                .filter(|(field, file)| {
                    let more = [LOOK.0, FAULTS_FIELD];
                    let known = FIELDS.iter().any(|(f, _)| f == field) || more.contains(field);
                    // A request goes only to a machine that starts from a save at a chosen count, so no prepare and no ordinary trial can have one.
                    (known || (*field == ASK && restore_kind == "fence"))
                        && *file == shown(&run.fwcfg_dir.join(field))
                })
                .map(|(field, _)| format!("-f {field}")),
            "-o" => value.split_once('=').and_then(|(k, v)| {
                option_ok(host, &run, limit, restore_kind, k, v).then(|| format!("-o {k}"))
            }),
            _ => None,
        };
        let Some(key) = key else {
            return false;
        };
        if !seen.insert(key) {
            return false;
        }
        at += 2;
    }
    // Left out, the guest's processor would run on core 0 and nothing would say so.
    if !seen.contains("-p") {
        return false;
    }
    match limit {
        LimitRule::Exactly(expected) => {
            seen.contains(&format!("-o {LIMIT_KEY}")) == expected.is_some()
        }
        _ => true,
    }
}

fn option_ok(
    host: &HostConfig,
    run: &crate::layout::RunPaths,
    limit: LimitRule,
    restore_kind: &str,
    key: &str,
    value: &str,
) -> bool {
    if let Some(rest) = key.strip_prefix(RESTORE_PREFIX) {
        return RESTORE_KEYS.iter().any(|(k, numeric)| {
            *k == rest
                && if *numeric {
                    number(value)
                } else {
                    value == restore_kind
                }
        });
    }
    match key {
        "dhyve.director.enabled" => value == "true",
        "dhyve.director.control" => value == shown(&run.control_sock),
        "dhyve.director.heuristic_ready_pattern" => value == READY_PATTERN,
        "dhyve.director.uart_log" => value == shown(&run.uart_log),
        "dhyve.log_mask" => value == LOG_MASK,
        "lpc.fwcfg" => value == "qemu",
        "linux.kernel" => value == shown(&host.kernel),
        "linux.initrd" => value == shown(&host.initrd),
        "linux.cmdline" => value == CMDLINE,
        "deterministic.seed" => number(value),
        LIMIT_KEY => match limit {
            LimitRule::PowerOn(n) | LimitRule::Exactly(Some(n)) => value == n.to_string(),
            LimitRule::Untold | LimitRule::Exactly(None) => false,
        },
        "deterministic.state_manifest" => value == shown(&run.state_manifest),
        "deterministic.state_regs" => value == shown(&run.state_regs),
        "deterministic.state_mem" => value == shown(&run.state_mem),
        "deterministic.state_devices" => value == shown(&run.state_devices),
        "uuid" => value == UUID,
        _ => false,
    }
}
