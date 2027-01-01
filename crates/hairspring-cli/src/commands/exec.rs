//! `hairspring exec` and `hairspring copy`: one command, or one file read out, in a copy of a stored trial's machine at a chosen moment
//! (experimental), run by this process and only with the switch in the environment. The server has routes of its own for it; there is no MCP
//! tool and no job.
use super::branch::point;
use super::exec_files::{check_target, log_path, write_target, Entry};
use crate::cli::{CopyArgs, ExecArgs, PointArgs};
use crate::ctx::{CmdResult, Ctx};
use hairspring_engine::ask::{Answer, Ask, End, What, MAX_FILE_BYTES, MAX_TIME_MS};
use hairspring_engine::backend::RunRequest;
use hairspring_hermit::interrupt;
use hairspring_service::experiments::{describe_end, printable, read_outcome, why_not};
use hairspring_store::sha256_hex;
use serde_json::json;
use std::io::Write;

const SWITCH: &str = "HAIRSPRING_ALLOW_EXEC";
const KIB: u32 = 1024;

/// Before anything is opened: a setting of the environment, so that neither a target's configuration nor a stored run can turn it on.
fn check_switch(value: Option<&str>) -> CmdResult<()> {
    match value {
        Some("1") => Ok(()),
        _ => Err(format!(
            "commands in a trial's machine are off. They are experimental and run as root in the guest; set {SWITCH}=1 in the environment to allow them"
        )
        .into()),
    }
}

pub fn exec(
    ctx: &Ctx,
    args: &ExecArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    check_switch(std::env::var(SWITCH).ok().as_deref())?;
    let ask = Ask {
        what: What::Run(args.command.clone()),
        service: args.point.service.clone(),
        time_ms: args.time_ms,
        limit: args.output_kib * KIB,
    };
    let answer = answer(ctx, &args.point, ask, None, out, err)?;
    for line in &answer.lines {
        let stream = if line.stderr { "err" } else { "out" };
        writeln!(out, "{stream} | {}", printable(&line.text))?;
    }
    let End::Done {
        code,
        signal,
        bytes,
        cut,
        late,
    } = answer.end
    else {
        return Err("the guest gave no end".into());
    };
    if cut {
        writeln!(
            out,
            "the output is cut: only the first {} KiB were kept",
            args.output_kib
        )?;
    }
    match (late, signal) {
        (true, _) => writeln!(
            out,
            "the command was ended after its {} ms (of the guest's time)",
            args.time_ms
        )?,
        (false, 0) => writeln!(
            out,
            "the command's exit code: {code} ({bytes} bytes of output)"
        )?,
        (false, n) => writeln!(
            out,
            "the command was ended by signal {n} ({bytes} bytes of output)"
        )?,
    }
    Ok(crate::EXIT_OK)
}

pub fn copy(
    ctx: &Ctx,
    args: &CopyArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    check_switch(std::env::var(SWITCH).ok().as_deref())?;
    check_target(&args.local_file, args.overwrite)?;
    let ask = Ask {
        what: What::Copy(args.guest_path.clone()),
        service: args.point.service.clone(),
        time_ms: MAX_TIME_MS,
        limit: MAX_FILE_BYTES,
    };
    let save = |bytes: &[u8]| write_target(&args.local_file, args.overwrite, bytes);
    let answer = answer(ctx, &args.point, ask, Some(&save), out, err)?;
    writeln!(
        out,
        "wrote {} ({} bytes, SHA-256 {})",
        args.local_file.display(),
        answer.file.len(),
        sha256_hex(&answer.file)
    )?;
    Ok(crate::EXIT_OK)
}

/// Writes the file that was read out.
type Save<'a> = &'a dyn Fn(&[u8]) -> CmdResult<()>;

/// Checks, logs, runs, saves a file and logs again. The answer is one that has an end; what the guest could not do is an error.
fn answer(
    ctx: &Ctx,
    args: &PointArgs,
    ask: Ask,
    save: Option<Save>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<Answer> {
    let at = point(args.at, args.after_line.as_ref(), args.occurrence)?;
    ask.check()?;
    let svc = ctx.service()?;
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(err, "warning: cannot catch Ctrl-C ({e})")?;
    }
    let (parent, trial, request) =
        svc.point_ask_request(&ctx.engine, &args.run, args.trial, &at, ask.clone())?;
    let mut what = match &ask.what {
        What::Run(command) => json!({"command": command}),
        What::Copy(path) => json!({"copy": path}),
    };
    if let Some(service) = &ask.service {
        what["service"] = json!(service);
    }
    let entry = Entry::start(
        &log_path(&ctx.db),
        json!({
            "user": std::env::var("USER").ok(),
            "run": parent.id,
            "target": parent.target,
            "trial": trial.seq,
            "at": at.to_string(),
            "what": what,
            "time_ms": ask.time_ms,
            "limit": ask.limit,
        }),
    )?;
    let request = RunRequest::new(parent.target.clone(), 0).with_branch(request);
    let mut last = String::new();
    let outcome = ctx.engine.run(&request, &mut |p| {
        if p.message != last {
            let _ = writeln!(err, "hairspring: {}", printable(p.message.as_bytes()));
            last = p.message;
        }
        !interrupt::requested()
    });
    let answered = read_outcome(outcome);
    let mut end = describe_end(&answered);
    let mut saved = Ok(());
    if let (Some(save), Ok((_, answer))) = (save, &answered) {
        if matches!(answer.end, End::Done { .. }) {
            saved = save(&answer.file);
            end["written"] = json!(saved.is_ok());
        }
    }
    if let Err(e) = entry.end(end) {
        writeln!(
            err,
            "warning: how it ended could not be written to the log: {e}"
        )?;
    }
    let (branches, answer) = answered?;
    if let End::NotDone { step, errno } = &answer.end {
        return Err(why_not(step, *errno).into());
    }
    saved?;
    let place = ask.service.as_ref();
    let place = place.map_or(String::new(), |s| format!(", in the service {s}"));
    writeln!(
        out,
        "EXPERIMENT, not a test result: a copy of {} trial {} (seed {}), at {branches} branches after the save{place}. It is no run and no finding, and counts in no rate.",
        parent.id, trial.seq, trial.seed
    )?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_switch_turns_it_on() {
        assert!(check_switch(Some("1")).is_ok());
        for off in [None, Some(""), Some("0"), Some("true"), Some("1 ")] {
            let why = check_switch(off).unwrap_err().to_string();
            assert!(why.contains("HAIRSPRING_ALLOW_EXEC=1"), "{off:?}: {why}");
        }
    }
}
