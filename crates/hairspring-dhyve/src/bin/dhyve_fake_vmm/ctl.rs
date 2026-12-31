//! The fake `bhyvectl`, `kldstat`, `env` and `cpuset`.
//!
//! `bhyvectl --destroy --vm=NAME` removes the name (exit 1 when it was not there, as the real one does for a VM that is
//! not there). `bhyvectl --checkpoint=<dir>/boot --vm=NAME` exits 2 with no output when `<dir>` is missing, 1 when the VM
//! does not exist, and otherwise writes the three checkpoint files; the `ctl` file can make it fail or write a file whose
//! restored pointer cannot be decoded.
use super::scenario::{environment_ok, Fake};
use hairspring_dhyve::ckptmeta::{synthetic, synthetic_with_area};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

/// What the fake `kldstat` prints for the `vmm` module, unless the `ctl` file says another line.
const KLD_LINE: &str = " 7    1 0xffffffff82100000 3a000 vmm.ko";

/// The restored pointer the fake's checkpoints decode to.
pub const FAKE_RIP: u64 = 0xffff_ffff_8012_3456;
/// The pointer a checkpoint of a restored VM decodes to. A reading, invented: the offset is not a measurement.
pub const FAKE_RIP2: u64 = FAKE_RIP + 0x40;
/// What the fake writes as the memory file of a checkpoint of a VM that was not restored.
const MEMORY: &[u8] = b"fake memory";
/// The same length as `MEMORY` and other bytes, so that a second-generation checkpoint differs from the first only in
/// content unless a word changes its size.
const MEMORY_C2: &[u8] = b"fake mem.c2";
const MEMORY_C2_LONGER: &[u8] = b"fake memory c2, longer";
/// The memory of a prepare that came out another way (`checkpoint=memory_differs`), and as long as `MEMORY`.
const MEMORY_DIFFERS: &[u8] = b"fake mEmory";
const MEMSIZE: &str = "268435456";
const MEMSIZE_OTHER: &str = "134217728";

/// `kldstat -q -n vmm` (exit status only; the only one that is counted as an ask) and `kldstat -n vmm` (the module's line). `kld=absent` says it is not loaded.
pub fn kldstat(fake: &Fake, args: &[String]) -> i32 {
    fake.log_call(&format!("kldstat {}", args.join(" ")));
    // `kld_after=N` and `kld_line_after=N`: the module is there for the first N asks, then gone or changed.
    // Only the question `-q` counts as an ask, so that a question for the module's line on its own (the input id asks one)
    // does not move the count the scenarios are written against: `kld_after=N` is N pairs of questions.
    let asks = if args.first().map(String::as_str) == Some("-q") {
        fake.count_ask()
    } else {
        fake.asks_so_far()
    };
    let after = |key: &str| {
        fake.setting(key)
            .and_then(|v| v.parse::<usize>().ok())
            .is_some_and(|n| asks > n)
    };
    if fake.setting("kld") == Some("absent".into()) || after("kld_after") {
        return 1;
    }
    if args.first().map(String::as_str) != Some("-q") {
        let mut line = fake
            .setting("kld_line")
            .unwrap_or_else(|| KLD_LINE.to_string());
        if after("kld_line_after") {
            line = " 9    1 0xffffffff83000000 4b000 vmm.ko".to_string();
        }
        if args.first().map(String::as_str) == Some("-v") {
            // The real `kldstat -v`: the file's line with the path it was loaded from, then the modules it contains.
            let path = fake
                .setting("kld_path")
                .unwrap_or_else(|| "/boot/modules/vmm.ko".to_string());
            println!(
                "Id Refs Address                Size Name\n{line} ({path})\n\t\tContains modules:\n\t\t Id Name\n\t\t 12 vmm"
            );
        } else {
            println!("Id Refs Address                Size Name\n{line}");
        }
    }
    0
}

pub fn bhyvectl(fake: &Fake, args: &[String]) -> i32 {
    fake.log_call(&format!("bhyvectl {}", args.join(" ")));
    if let Err(why) = environment_ok(fake) {
        eprintln!("{why}");
        return 70;
    }
    let vm = args.iter().find_map(|a| a.strip_prefix("--vm="));
    let (Some(vm), Some(action)) = (vm, args.first()) else {
        return 64;
    };
    if action == "--destroy" {
        if fake.setting("destroy") == Some("hang".into()) {
            sleep(Duration::from_secs(4));
        }
        // `destroy_fail_from=A` and `destroy_fail_to=B`: the A-th to the B-th destroy of the rig (counting this one) fail.
        let nth = fake
            .read("calls.log")
            .lines()
            .filter(|l| l.contains("--destroy"))
            .count();
        let number = |key: &str| fake.setting(key).and_then(|v| v.parse::<usize>().ok());
        if let (Some(from), Some(to)) = (number("destroy_fail_from"), number("destroy_fail_to")) {
            if (from..=to).contains(&nth) {
                return 1;
            }
        }
        // The `destroy-fails` file: the end of the name of a VM that no destroy removes.
        let kept = fake.read("destroy-fails");
        if !kept.trim().is_empty() && vm.ends_with(kept.trim()) {
            return 1;
        }
        return if fake.setting("destroy") == Some("fail".into()) || !fake.unregister(vm) {
            1
        } else {
            0
        };
    }
    let Some(target) = action.strip_prefix("--checkpoint=") else {
        return 64;
    };
    checkpoint(fake, vm, Path::new(target))
}

/// The three files of a checkpoint. A VM that was not restored writes the same plain files whatever it is asked. A
/// restored VM's differ in memory bytes, in the pointer and in a `lineage` key of the meta, so that a second-generation
/// checkpoint never hashes equal to the first; the words change one property each. Reading only: no run has taken such a
/// checkpoint.
fn files_for(rip2: Option<u64>, mode: Option<&str>) -> (&'static [u8], String, Vec<u8>) {
    // `<word>_old_module` is that word and another module's `vmcx` size as well.
    let (mode, other_module) = match mode {
        Some(m) if m != "old_module" && m.ends_with("_old_module") => {
            (Some(m.trim_end_matches("_old_module")), true)
        }
        m => (m, false),
    };
    let (plain_meta, plain_kern) = synthetic(FAKE_RIP);
    match mode {
        Some("memory_differs") if rip2.is_none() => {
            return (MEMORY_DIFFERS, plain_meta, plain_kern)
        }
        Some("undecodable") => return (MEMORY, "{}".to_string(), vec![0u8; 8]),
        Some("old_module") => return (MEMORY, plain_meta.replace("1155", "1139"), plain_kern),
        Some("same_as_c1") => return (MEMORY, plain_meta, plain_kern),
        _ if rip2.is_none() => return (MEMORY, plain_meta, plain_kern),
        _ => {}
    }
    let (meta, kern) = synthetic(rip2.unwrap_or(FAKE_RIP));
    let mut doc: serde_json::Value = serde_json::from_str(&meta).unwrap_or_default();
    doc["lineage"] = serde_json::json!(2);
    let mut meta = doc.to_string();
    if mode == Some("memsize_differs") {
        meta = meta.replace(MEMSIZE, MEMSIZE_OTHER);
    }
    let memory = if mode == Some("size_differs") {
        MEMORY_C2_LONGER
    } else {
        MEMORY_C2
    };
    if other_module {
        meta = meta.replace("1155", "1139");
    }
    (memory, meta, kern)
}

fn checkpoint(fake: &Fake, vm: &str, target: &Path) -> i32 {
    let dir_missing = target.parent().is_none_or(|d| !d.is_dir());
    if dir_missing {
        return 2;
    }
    // A reading, not a measurement: a checkpoint of a VM that was itself restored is a second generation (see `files_for`).
    // `checkpoint_c2=` words apply to such a VM only, and `checkpoint=` words to any other.
    let restored = fake.is_restored(vm);
    let mode = fake.setting(if restored {
        "checkpoint_c2"
    } else {
        "checkpoint"
    });
    if !fake.exists(vm) || mode.as_deref() == Some("fail") {
        return 1;
    }
    if mode.as_deref() == Some("hang") {
        sleep(Duration::from_secs(20));
    }
    // A restored VM is saved at another address; after a `fence_stop`, at the one its register file says.
    let rip2 = restored.then(|| {
        let said = fake.read("stop_rip");
        said.lines()
            .last()
            .and_then(|l| l.parse().ok())
            .unwrap_or(FAKE_RIP2)
    });
    let (memory, mut meta, mut kern) = files_for(rip2, mode.as_deref());
    // `cpu_entry=long`: the other form of the CPU entry (see `ckptmeta`).
    if fake.setting("cpu_entry") == Some("long".into()) {
        (meta, kern) = synthetic_with_area(rip2.unwrap_or(FAKE_RIP));
    }
    let of_guest = super::timeline::memory_of(fake, vm);
    let memory = of_guest.as_deref().unwrap_or(memory);
    let slow = mode.as_deref() == Some("slow");
    if mode.as_deref() == Some("partial") {
        // The memory file is written and the command then does not return, so a kill finds a partial checkpoint.
        let _ = std::fs::write(target, files_for(rip2, None).0);
        sleep(Duration::from_secs(20));
        return 1;
    }
    let written = std::fs::write(target, memory)
        .and_then(|()| std::fs::write(format!("{}.kern", target.display()), kern))
        .and_then(|()| {
            if slow {
                sleep(Duration::from_millis(150));
            }
            std::fs::write(format!("{}.meta", target.display()), meta)
        });
    i32::from(written.is_err())
}

/// `env -i NAME=VALUE... <program> <args...>`: runs the program in place of itself, with only those variables, as `env`
/// does. `env-mode` `vanish` removes the fake's own link first, so that the next start of it fails.
pub fn env(fake: &Fake, args: &[String]) -> i32 {
    fake.log_call("env");
    let rest = match args.split_first() {
        Some((flag, rest)) if flag == "-i" => rest,
        _ => return 64,
    };
    let assignments = rest.iter().take_while(|a| a.contains('=')).count();
    let (variables, command) = rest.split_at(assignments);
    let Some((program, program_args)) = command.split_first() else {
        return 64;
    };
    if fake.env_mode().as_deref() == Some("vanish") {
        // After this one command the `env` link is gone, so the next program started through it cannot be.
        let _ = std::fs::remove_file(std::env::args().next().unwrap_or_default());
    }
    let mut run = Command::new(program);
    run.args(program_args).env_clear();
    for assignment in variables {
        if let Some((name, value)) = assignment.split_once('=') {
            run.env(name, value);
        }
    }
    let error = run.exec();
    eprintln!("could not run the program: {}", error.kind());
    127
}

/// `cpuset -l <core> <program> <args...>`: runs the program in place of itself, as the real one does after pinning it.
pub fn cpuset(fake: &Fake, args: &[String]) -> i32 {
    let core = args.get(1).map_or("", String::as_str);
    fake.log_call(&format!("cpuset -l {core}"));
    match args {
        [flag, core, program, rest @ ..] if flag == "-l" && core.parse::<u32>().is_ok() => {
            let error = Command::new(program).args(rest).exec();
            eprintln!("could not run the program: {}", error.kind());
            127
        }
        _ => 64,
    }
}
