use crate::ctx::CmdResult;
use clap::{Args, Subcommand};
use hairspring_compose::docker::{self, Request};
use hairspring_compose::Limits;
use hairspring_hermit::interrupt;
use std::io::Write;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum ComposeCommand {
    /// Say which keys of a Compose project Hairspring could take. Nothing is run, built, pulled or written.
    Check(ComposeCheckArgs),
}

#[derive(Args)]
pub struct ComposeCheckArgs {
    /// The Compose file, which must be a file on this computer. Give several to join them in this order, as with `docker compose -f`. An override file is read
    /// only when it is named. The folder of the first is the project folder.
    #[arg(required = true)]
    pub files: Vec<PathBuf>,
    /// Also take the services of this profile. Can be repeated.
    #[arg(long = "profile", value_name = "NAME")]
    pub profiles: Vec<String>,
    /// Read the file's variables from here instead of from `.env` in the project folder. Can be repeated.
    #[arg(long = "env-file", value_name = "FILE")]
    pub env_files: Vec<PathBuf>,
}

pub fn run(command: &ComposeCommand, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    match command {
        ComposeCommand::Check(args) => check(args, out, err),
    }
}

/// Exits 0 when no key is refused, and 2 when one is or a variable has no value.
fn check(args: &ComposeCheckArgs, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    let request = Request {
        files: args.files.clone(),
        profiles: args.profiles.clone(),
        env_files: args.env_files.clone(),
    };
    // `docker` runs in a process group of its own, so Ctrl-C does not reach it. It is stopped when this flag is set.
    interrupt::install_sigint_handler().map_err(|e| format!("cannot catch Ctrl-C: {e}"))?;
    let rendered = match docker::render(&request, &Limits::default(), interrupt::flag()) {
        Ok(rendered) => rendered,
        Err(failure) => {
            write_unset(&failure.unset, err)?;
            writeln!(err, "error: {}", failure.message)?;
            return Ok(crate::status_after_interrupt(
                crate::EXIT_ERROR,
                interrupt::requested(),
            ));
        }
    };
    let dir = docker::project_dir(&request);
    let report = hairspring_compose::check(&rendered.project, &dir, &rendered.variables)?;
    for notice in &rendered.notices {
        writeln!(out, "notice: {notice}")?;
    }
    for notice in &report.notices {
        writeln!(out, "notice: {notice}")?;
    }
    write_unset(&rendered.unset, err)?;
    for refusal in &report.refusals {
        writeln!(err, "error: {refusal}")?;
    }
    let problems = rendered.unset.len() + report.refusals.len();
    if problems > 0 {
        let things = if problems == 1 { "thing" } else { "things" };
        let are = if problems == 1 { "is" } else { "are" };
        writeln!(err, "{problems} {things} in this project {are} refused.")?;
        return Ok(crate::EXIT_ERROR);
    }
    let count = report.services.len();
    let services = if count == 1 { "service" } else { "services" };
    writeln!(
        out,
        "{count} {services} ({}): no key is refused. Nothing was run or packed, and the images were not looked at.",
        report.services.join(", ")
    )?;
    Ok(crate::EXIT_OK)
}

fn write_unset(unset: &[String], err: &mut dyn Write) -> CmdResult<()> {
    for sentence in unset {
        writeln!(err, "error: {sentence}")?;
    }
    Ok(())
}
