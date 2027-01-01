//! A small tool for the guest's end-to-end test: it builds the per-target image with the backend's own code and judges a
//! console log with the backend's own judge, so the test checks the real thing and not a copy of it in another language.
//!
//! ```text
//! dhyve-user-tool build-image BASE OUT ROOTFS [--cwd DIR] [--env NAME=VALUE]... [--memory-mib N] -- COMMAND [ARG]...
//! dhyve-user-tool judge LOG [--cap] [--ready] [--timeout SECS]
//! dhyve-user-tool check-prepare LOG
//! dhyve-user-tool build-compose BASE OUT PACK [--memory-mib N] [--faults LEVEL]
//! dhyve-user-tool judge-compose PACK LOG [--cap] [--faults LEVEL --seed N]
//! dhyve-user-tool faults-compose PACK OUT --faults LEVEL --seed N
//! ```
//!
//! `build-image` writes BASE followed by the archive of ROOTFS (and prints the totals the guest will recount); it refuses
//! what a run refuses. `judge` reads the console log of one trial and prints one line: `<kind> <reason>`, where the kind is
//! one of pass, violation, deadlock, hang, inconclusive, infra and error (the run could not judge it at all). `--cap` says
//! the trial ended because its time ran out; `--ready` says it is a ready-mode trial, whose log may hold the seed line. `check-prepare` reads the console log of a prepare and prints `ok <features>
//! <off>` or `error <reason>`, the way a run reads it before any trial. Exit 0 when it printed a line, 2 for bad use.
//! `build-compose` and `judge-compose` do the same for a packed Compose project; that LOG holds the start as well as the trial.
//! `faults-compose` writes the faults of a seed as the guest is given them; the image and the judge have to be asked for them too.
//! Built only with the `driver` feature.
use hairspring_dhyve::compose_tool;
use hairspring_dhyve::image::build_image;
use hairspring_dhyve::prepare_log_verdict;
use hairspring_dhyve::rootwalk::walk_for;
use hairspring_dhyve::serial;
use hairspring_dhyve::user_judge::judge_user_log_as;
use hairspring_dhyve::userdata::user_files;
use hairspring_engine::fault_config::Faults;
use hairspring_engine::verdict::Verdict;
use std::collections::BTreeMap;
use std::path::Path;

const DEFAULT_TIMEOUT_SECS: u64 = 5;
const USAGE: &str = "usage: dhyve-user-tool build-image BASE OUT ROOTFS [--cwd DIR] [--env N=V]... [--memory-mib N] -- COMMAND...\n       dhyve-user-tool judge LOG [--cap] [--ready] [--timeout SECS]\n       dhyve-user-tool check-prepare LOG\n       dhyve-user-tool build-compose BASE OUT PACK [--memory-mib N] [--faults LEVEL]\n       dhyve-user-tool judge-compose PACK LOG [--cap] [--faults LEVEL --seed N]\n       dhyve-user-tool faults-compose PACK OUT --faults LEVEL --seed N";

fn kind_and_reason(v: &Verdict) -> (&'static str, String) {
    match v {
        Verdict::Pass => ("pass", String::new()),
        Verdict::Violation(r) => ("violation", r.clone()),
        Verdict::Deadlock(r) => ("deadlock", r.clone()),
        Verdict::Hang(r) => ("hang", r.clone()),
        Verdict::Inconclusive(r) => ("inconclusive", r.clone()),
        Verdict::Infra(r) => ("infra", r.clone()),
    }
}

fn build(args: &[String]) -> Result<(), String> {
    let [base, out, rootfs, rest @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let (mut cwd, mut env, mut command) = (None, BTreeMap::new(), Vec::new());
    let mut memory_mib = 256u32;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cwd" => cwd = it.next().cloned(),
            "--memory-mib" => {
                memory_mib = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--memory-mib wants a number")?;
            }
            "--env" => {
                let kv = it.next().ok_or(USAGE)?;
                let (k, v) = kv.split_once('=').ok_or("--env wants NAME=VALUE")?;
                env.insert(k.to_string(), v.to_string());
            }
            "--" => {
                command = it.by_ref().cloned().collect();
            }
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    let files = user_files(&command, &env, cwd.as_deref())?;
    let tree = walk_for(Path::new(rootfs), memory_mib).map_err(|e| e.to_string())?;
    build_image(Path::new(base), Path::new(out), &files, &tree, memory_mib)
        .map_err(|e| e.to_string())?;
    let totals = tree.totals();
    println!("built entries={} bytes={}", totals.entries, totals.bytes);
    Ok(())
}

fn judge(args: &[String]) -> Result<(), String> {
    let [log, rest @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let cap = rest.iter().any(|a| a == "--cap");
    let timeout = rest
        .iter()
        .position(|a| a == "--timeout")
        .and_then(|i| rest.get(i + 1))
        .and_then(|t| t.parse().ok())
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    let bytes = std::fs::read(log).map_err(|e| format!("cannot read the log: {e}"))?;
    let serial = serial::parse(&bytes, false);
    let ready = rest.iter().any(|a| a == "--ready");
    match judge_user_log_as(
        &serial,
        cap,
        hairspring_dhyve::runlog::LogEnd::Unchecked,
        timeout,
        ready,
    ) {
        Ok(j) => {
            let (kind, reason) = kind_and_reason(&j.verdict);
            println!("{kind} {reason}");
        }
        Err(e) => println!("error {e}"),
    }
    Ok(())
}

fn check_prepare(args: &[String]) -> Result<(), String> {
    let [log] = args else {
        return Err(USAGE.to_string());
    };
    let bytes = std::fs::read(log).map_err(|e| format!("cannot read the log: {e}"))?;
    let serial = serial::parse(&bytes, false);
    match prepare_log_verdict(&serial, true) {
        Ok(Some(image)) => println!("ok {} {}", image.features.as_str(), image.off_text()),
        Ok(None) => println!("ok none -"),
        Err(e) => println!("error {e}"),
    }
    Ok(())
}

/// The options of the commands for Compose projects.
struct ComposeOptions {
    memory_mib: u32,
    is_over_time: bool,
    faults: Option<Faults>,
    seed: u64,
}

fn compose_options(args: &[String]) -> Result<ComposeOptions, String> {
    let mut options = ComposeOptions {
        memory_mib: 256,
        is_over_time: false,
        faults: None,
        seed: 0,
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if flag == "--cap" {
            options.is_over_time = true;
            continue;
        }
        let value = it.next().ok_or(USAGE)?;
        let number = || format!("{flag} wants a number");
        match flag.as_str() {
            "--memory-mib" => options.memory_mib = value.parse().map_err(|_| number())?,
            "--seed" => options.seed = value.parse().map_err(|_| number())?,
            "--faults" => {
                let table =
                    serde_json::json!({"level": value, "kinds": ["restart", "pause", "cut"]});
                let faults = serde_json::from_value(table).map_err(|e| e.to_string())?;
                options.faults = Some(faults);
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(options)
}

fn build_compose(args: &[String]) -> Result<(), String> {
    let [base, out, pack, rest @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let o = compose_options(rest)?;
    let (base, out, pack) = (Path::new(base), Path::new(out), Path::new(pack));
    let bytes = compose_tool::build(base, out, pack, o.memory_mib, o.faults.as_ref())
        .map_err(|e| e.to_string())?;
    println!("built archive_bytes={bytes}");
    Ok(())
}

fn faults_compose(args: &[String]) -> Result<(), String> {
    let [pack, out, rest @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let o = compose_options(rest)?;
    let faults = o.faults.ok_or(USAGE)?;
    let field = compose_tool::fault_field(Path::new(pack), &faults, o.seed);
    let field = field.map_err(|e| e.to_string())?;
    std::fs::write(out, field.bytes()).map_err(|e| format!("cannot write the faults: {e}"))
}

fn judge_compose(args: &[String]) -> Result<(), String> {
    let [pack, log, rest @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let o = compose_options(rest)?;
    let console = std::fs::read(log).map_err(|e| format!("cannot read the log: {e}"))?;
    let faults = o.faults.as_ref();
    match compose_tool::judge(Path::new(pack), &console, o.is_over_time, faults, o.seed) {
        Ok(verdict) => {
            let (kind, reason) = kind_and_reason(&verdict);
            println!("{kind} {reason}");
        }
        Err(e) => println!("error {e}"),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build-image") => build(&args[1..]),
        Some("judge") => judge(&args[1..]),
        Some("build-compose") => build_compose(&args[1..]),
        Some("judge-compose") => judge_compose(&args[1..]),
        Some("faults-compose") => faults_compose(&args[1..]),
        Some("check-prepare") => check_prepare(&args[1..]),
        _ => Err(USAGE.to_string()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
