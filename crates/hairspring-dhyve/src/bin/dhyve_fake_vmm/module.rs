//! The VM module the stand-in plays: what it says of itself and the saves it writes. The sizes come from the descriptions of real
//! saves (`tests/fixtures/real_saves.json`) and never from what Hairspring expects, so that a wrong expectation shows.
//!
//! Lines of the `ctl` file:
//! * `module=`      `installed` (the default) or `next`, the two versions; `mixed`, `stock` and `silent` answer the question for the
//!   settings in ways that fit neither: half of the newer settings, none of this project's, and no answer.
//! * `writes=`      `installed` or `next`: the saves are of this version, whatever `module` says.
//! * `vmcx_size=`   the size of the `vmcx` entry, for a test that takes it from a real save.
//! * `cpu_entry=`   `long` or `short`: the form of the `vm` entry.
use super::scenario::Fake;
use serde_json::Value;

const REAL_SAVES: &str = include_str!("../../../tests/fixtures/real_saves.json");
/// The settings below `hw.vmm.vmx` as the installed version lists them, and those the next one has besides, in part.
const OF_BOTH: [&str; 23] = [
    "l1d_flush_sw",
    "l1d_flush",
    "vpid_alloc_failed",
    "dhyve_p2_perfcap",
    "cap.tpr_shadowing",
    "cap.freeze_while_smm",
    "cap.rdseed_exit",
    "cap.rdrand_exit",
    "cap.invpcid",
    "cap.rdpmc_exit",
    "cap.monitor_trap",
    "cap.unrestricted_guest",
    "cap.rdtscp",
    "cap.rdpid",
    "cap.wbinvd_exit",
    "cap.pause_exit",
    "cap.halt_exit",
    "initialized",
    "cr4_zeros_mask",
    "cr4_ones_mask",
    "cr0_zeros_mask",
    "cr0_ones_mask",
    "no_flush_rsb",
];
const OF_THE_NEXT: [&str; 2] = ["det_timer_margin", "det_wrong_stop_ends"];
const RIP_AT: usize = 200;
const FORMAT_AT: usize = 228;
const AREA_LEN_AT: usize = 232;

fn module(fake: &Fake) -> String {
    fake.setting("module").unwrap_or_else(|| "installed".into())
}

/// The line `kldstat` has for the module.
pub fn kld_line(fake: &Fake) -> &'static str {
    match module(fake).as_str() {
        "next" => " 7    1 0xffffffff82100000   353090 vmm.ko",
        _ => " 7    1 0xffffffff82100000   34d090 vmm.ko",
    }
}

/// `sysctl -N hw.vmm.vmx`: the names of the settings, one a line.
pub fn sysctl(fake: &Fake, args: &[String]) -> i32 {
    fake.log_call(&format!("sysctl {}", args.join(" ")));
    if args != ["-N", "hw.vmm.vmx"] {
        return 64;
    }
    let names: Vec<&str> = match module(fake).as_str() {
        "silent" => return 1,
        "stock" => vec!["initialized", "cap.halt_exit"],
        "mixed" => OF_BOTH.into_iter().chain([OF_THE_NEXT[0]]).collect(),
        "next" => OF_BOTH.into_iter().chain(OF_THE_NEXT).collect(),
        _ => OF_BOTH.to_vec(),
    };
    for name in names {
        println!("hw.vmm.vmx.{name}");
    }
    0
}

fn real_save(version: &str) -> Value {
    let all: Vec<Value> = serde_json::from_str(REAL_SAVES).unwrap_or_default();
    let found = all.into_iter().find(|s| s["module"] == version);
    found.unwrap_or_else(|| {
        panic!("the ctl file names a module whose saves are not known: {version}")
    })
}

fn word(save: &Value, name: &str) -> [u8; 4] {
    let n = save[name].as_u64().and_then(|n| u32::try_from(n).ok());
    n.unwrap_or_default().to_le_bytes()
}

/// The description and the state file of a save whose CPU resumes at `rip`. `vmcx` is the size of that entry, when it is to be another
/// than the version's own.
pub fn save(fake: &Fake, rip: u64, vmcx: Option<u64>) -> (Value, Vec<u8>) {
    let played = || match module(fake).as_str() {
        "next" => "next".to_string(),
        _ => "installed".to_string(),
    };
    let version = fake.setting("writes").unwrap_or_else(played);
    let mut save = real_save(&version);
    let form = match fake.setting("cpu_entry").as_deref() {
        Some("long") => real_save("next"),
        Some("short") => real_save("installed"),
        _ => save.clone(),
    };
    let size_in = |s: &Value, device: &str| {
        let entries = s["meta"]["kern_structs"].as_array().cloned();
        let of = |e: &Value| e["size"].as_u64().unwrap_or_default();
        entries
            .unwrap_or_default()
            .iter()
            .find(|e| e["device"] == device)
            .map_or(0, of)
    };
    let said = fake.setting("vmcx_size").and_then(|v| v.parse().ok());
    let vmcx = vmcx.or(said).unwrap_or_else(|| size_in(&save, "vmcx"));
    let vm = size_in(&form, "vm");
    let mut at = 0;
    let mut vm_at = 0;
    for list in ["kern_structs", "devices"] {
        for entry in save["meta"][list].as_array_mut().into_iter().flatten() {
            match entry["device"].as_str() {
                Some("vmcx") => entry["size"] = vmcx.into(),
                Some("vm") => {
                    entry["size"] = vm.into();
                    vm_at = at as usize;
                }
                _ => {}
            }
            entry["file_offset"] = at.into();
            at += entry["size"].as_u64().unwrap_or_default();
        }
    }
    let mut kern = vec![0u8; at as usize];
    kern[vm_at + RIP_AT..][..8].copy_from_slice(&rip.to_le_bytes());
    kern[vm_at + FORMAT_AT..][..4].copy_from_slice(&word(&form, "vm_format"));
    kern[vm_at + AREA_LEN_AT..][..4].copy_from_slice(&word(&form, "vm_area_bytes"));
    (save["meta"].take(), kern)
}
