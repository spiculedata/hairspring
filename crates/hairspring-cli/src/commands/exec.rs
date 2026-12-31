//! `hairspring exec` and `hairspring copy`: one command, or one file read out, in a copy of a stored trial's machine at a chosen moment
//! (experimental). Only here, and only with the switch in the environment: there is no HTTP route, no MCP tool and no job for it.
use super::branch::point;
use super::exec_files::{check_target, log_path, write_target, Entry};
use crate::cli::{CopyArgs, ExecArgs, PointArgs};
use crate::ctx::{CmdResult, Ctx};
use hairspring_core::environment::is_unsafe_display_char;
use hairspring_engine::ask::{Answer, Ask, End, What, MAX_FILE_BYTES, MAX_TIME_MS};
use hairspring_engine::backend::RunRequest;
use hairspring_engine::report::RunStatus;
use hairspring_hermit::interrupt;
use hairspring_store::sha256_hex;
use serde_json::{json, Value};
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
        time_ms: args.time_ms,
        limit: args.output_kib * KIB,
    };
    let answer = answer(ctx, &args.point, ask, out, err)?;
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
        time_ms: MAX_TIME_MS,
        limit: MAX_FILE_BYTES,
    };
    let answer = answer(ctx, &args.point, ask, out, err)?;
    write_target(&args.local_file, args.overwrite, &answer.file)?;
    writeln!(
        out,
        "wrote {} ({} bytes, SHA-256 {})",
        args.local_file.display(),
        answer.file.len(),
        sha256_hex(&answer.file)
    )?;
    Ok(crate::EXIT_OK)
}

/// Checks, logs, runs and logs again. The answer is one that has an end; what the guest could not do is an error.
fn answer(
    ctx: &Ctx,
    args: &PointArgs,
    ask: Ask,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<Answer> {
    let at = point(args.at, args.after_line.as_ref(), args.occurrence)?;
    ask.field()?;
    let svc = ctx.service()?;
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(err, "warning: cannot catch Ctrl-C ({e})")?;
    }
    let (parent, trial, request) =
        svc.point_ask_request(&ctx.engine, &args.run, args.trial, &at, ask.clone())?;
    let what = match &ask.what {
        What::Run(command) => json!({"command": command}),
        What::Copy(path) => json!({"copy": path}),
    };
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
    let answered = outcome.map_err(|e| e.to_string()).and_then(|o| {
        let error = o.error.filter(|_| o.status == RunStatus::Error);
        match (error, o.saved_point) {
            (Some(why), _) => Err(why),
            (None, Some(point)) => {
                let branches = point
                    .branch
                    .and_then(|b| b.steps.last().map(|s| s.branches))
                    .unwrap_or(0);
                let answer = point.answer.ok_or("the backend gave no answer")?;
                Ok((branches, answer))
            }
            (None, None) => Err("the backend gave no answer".into()),
        }
    });
    if let Err(e) = entry.end(end_of(&answered)) {
        writeln!(
            err,
            "warning: how it ended could not be written to the log: {e}"
        )?;
    }
    let (branches, answer) = answered?;
    if let End::NotDone { step, errno } = &answer.end {
        return Err(why_not(step, *errno).into());
    }
    writeln!(
        out,
        "EXPERIMENT, not a test result: a copy of {} trial {} (seed {}), at {branches} branches after the save. It is no run and no finding, and counts in no rate.",
        parent.id, trial.seq, trial.seed
    )?;
    Ok(answer)
}

/// How a use ended, for the log. What a command printed is not written there.
fn end_of(answered: &Result<(u64, Answer), String>) -> Value {
    match answered {
        Err(why) => json!({"error": why}),
        Ok((branches, answer)) => match &answer.end {
            End::NotDone { step, errno } => {
                json!({"branches": branches, "not_done": step, "errno": errno})
            }
            End::Done {
                code,
                signal,
                bytes,
                cut,
                late,
            } => json!({
                "branches": branches,
                "code": code,
                "signal": signal,
                "bytes": bytes,
                "cut": cut,
                "late": late,
                "file_sha256": (!answer.file.is_empty()).then(|| sha256_hex(&answer.file)),
            }),
        },
    }
}

/// In words, because the numbers are Linux's and this host's can be others.
fn why_not(step: &str, errno: u32) -> String {
    match (step, errno) {
        ("exec", 2) => "there is no such program in the guest (a name without a slash is looked for in the PATH of the target's program, and nothing goes through a shell)".into(),
        ("exec", 13) => "the program in the guest may not be run: it is not executable".into(),
        ("open", 2) => "there is no such file in the guest at that moment".into(),
        ("open", 40) => "the path leads through too many links, or out of the program's file system".into(),
        ("type", 40) => "that is a link: name the file it points to".into(),
        ("type", 21) => "that is a folder: one file is read at a time".into(),
        ("type", _) => "that is not a regular file".into(),
        ("size", _) => format!("the file is larger than {MAX_FILE_BYTES} bytes"),
        ("time", _) => "the file could not be read in time".into(),
        _ => format!("the guest could not do it: step `{step}`, Linux error {errno}"),
    }
}

/// A line of the guest's, fit for a terminal: a tab is a space, and any other character that could change the display is `?`.
fn printable(text: &[u8]) -> String {
    String::from_utf8_lossy(text)
        .chars()
        .map(|c| match c {
            '\t' => ' ',
            c if is_unsafe_display_char(c) => '?',
            c => c,
        })
        .collect()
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

    #[test]
    fn a_line_cannot_change_the_terminal() {
        let line = "a\tb \x1b]0;t\x07 \u{202e}x \u{e9}".as_bytes();
        assert_eq!(printable(line), "a b ?]0;t? ?x \u{e9}");
        assert_eq!(printable(b"\xff|  two"), "\u{fffd}|  two");
    }
}
