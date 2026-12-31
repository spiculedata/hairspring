use crate::ctx::CmdResult;
use clap::{Args, Subcommand};
use hairspring_compose::docker::{self, Rendered, Request};
use hairspring_compose::pack::{self, Order, Packed};
use hairspring_compose::{Limits, Report};
use hairspring_hermit::interrupt;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const MIB: u64 = 1024 * 1024;

#[derive(Subcommand)]
pub enum ComposeCommand {
    /// Say which keys of a Compose project Hairspring could take. Nothing is run, built, pulled or written.
    Check(ComposeProject),
    /// Pack a Compose project and its images into one file. Nothing is run, built or pulled. The file holds the values of your
    /// services' variables and secrets, so use test passwords only.
    Pack(ComposePackArgs),
}

#[derive(Args)]
pub struct ComposeProject {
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

#[derive(Args)]
pub struct ComposePackArgs {
    #[command(flatten)]
    pub project: ComposeProject,
    /// The service that is the test: it starts when all others are ready, and ends with 0 when all is well.
    #[arg(long, value_name = "SERVICE")]
    pub test: String,
    /// The file to write. It must not exist.
    #[arg(short, long, value_name = "FILE")]
    pub output: PathBuf,
}

pub fn run(command: &ComposeCommand, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    // `docker` runs in a process group of its own, so Ctrl-C does not reach it. It is stopped when this flag is set.
    let cannot_catch = |e| format!("cannot catch Ctrl-C: {e}");
    match command {
        ComposeCommand::Check(args) => {
            interrupt::install_sigint_handler().map_err(cannot_catch)?;
            check(args, out, err)
        }
        // A second Ctrl-C must not end it either: it would leave a container, and a folder with the project's secrets.
        ComposeCommand::Pack(args) => {
            interrupt::install_lasting_sigint_handler().map_err(cannot_catch)?;
            let _said = SaysWhenStopped::new();
            pack(args, out, err)
        }
    }
}

const LOOK_EVERY: Duration = Duration::from_millis(50);

/// Says at the first Ctrl-C that the command is ending, which can take a while when Docker is slow.
struct SaysWhenStopped {
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SaysWhenStopped {
    fn new() -> SaysWhenStopped {
        let done = Arc::new(AtomicBool::new(false));
        let is_done = Arc::clone(&done);
        let thread = std::thread::spawn(move || loop {
            // Read before the flag of Ctrl-C, so that one that came at the very end is said too.
            let is_last = is_done.load(Ordering::SeqCst);
            if interrupt::requested() {
                eprintln!("stopping, removing the container");
                return;
            }
            if is_last {
                return;
            }
            std::thread::park_timeout(LOOK_EVERY);
        });
        SaysWhenStopped {
            done,
            thread: Some(thread),
        }
    }
}

impl Drop for SaysWhenStopped {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// A project of which every key was answered, and none refused.
struct Answered {
    request: Request,
    rendered: Rendered,
    report: Report,
}

fn failed(message: &str, err: &mut dyn Write) -> CmdResult<i32> {
    writeln!(err, "error: {message}")?;
    Ok(crate::status_after_interrupt(
        crate::EXIT_ERROR,
        interrupt::requested(),
    ))
}

/// Reads the project and prints what there is to say about its keys. The status to end with when it cannot be taken.
fn answer(
    args: &ComposeProject,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<Result<Answered, i32>> {
    let request = Request {
        files: args.files.clone(),
        profiles: args.profiles.clone(),
        env_files: args.env_files.clone(),
    };
    let rendered = match docker::render(&request, &Limits::default(), interrupt::flag()) {
        Ok(rendered) => rendered,
        Err(failure) => {
            write_unset(&failure.unset, err)?;
            return failed(&failure.message, err).map(Err);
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
        return Ok(Err(crate::EXIT_ERROR));
    }
    Ok(Ok(Answered {
        request,
        rendered,
        report,
    }))
}

fn counted(count: usize, one: &str) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {one}{s}")
}

/// Exits 0 when no key is refused, and 2 when one is or a variable has no value.
fn check(args: &ComposeProject, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    let report = match answer(args, out, err)? {
        Ok(answered) => answered.report,
        Err(status) => return Ok(status),
    };
    writeln!(
        out,
        "{} ({}): no key is refused. Nothing was run or packed, and the images were not looked at.",
        counted(report.services.len(), "service"),
        report.services.join(", ")
    )?;
    Ok(crate::EXIT_OK)
}

/// Exits 0 when the pack was written, and 2 when there is none.
fn pack(args: &ComposePackArgs, out: &mut dyn Write, err: &mut dyn Write) -> CmdResult<i32> {
    let answered = match answer(&args.project, out, err)? {
        Ok(answered) => answered,
        Err(status) => return Ok(status),
    };
    let said = answered.report.notices.iter().map(|line| line.to_string());
    let order = Order {
        request: &answered.request,
        project: &answered.rendered.project,
        test: &args.test,
        output: &args.output,
        notices: answered
            .rendered
            .notices
            .iter()
            .cloned()
            .chain(said)
            .collect(),
    };
    // A progress line that cannot be written is no reason to stop.
    let mut progress = |line: &str| {
        let _ = writeln!(err, "{line}");
    };
    match pack::pack(&order, interrupt::flag(), &mut progress) {
        Ok(packed) => write_packed(&packed, out),
        Err(message) => failed(&message, err),
    }
}

fn write_packed(packed: &Packed, out: &mut dyn Write) -> CmdResult<i32> {
    for notice in &packed.notices {
        writeln!(out, "notice: {notice}")?;
    }
    let (least, most) = packed.memory;
    let at_worst = match most {
        Some(most) if most == least => String::new(),
        Some(most) => format!(", or up to {most} if they do not compress"),
        None => ", and may not fit any if they do not compress".into(),
    };
    writeln!(
        out,
        "packed {}, {}, {} MiB of files. The files need a `memory_mib` of at least {least}{at_worst}; what the services use comes on top.",
        counted(packed.services, "service"),
        counted(packed.images, "image"),
        packed.bytes.div_ceil(MIB),
    )?;
    writeln!(
        out,
        "The file holds the values of your services' variables and secrets. Use test passwords only."
    )?;
    Ok(crate::EXIT_OK)
}

fn write_unset(unset: &[String], err: &mut dyn Write) -> CmdResult<()> {
    for sentence in unset {
        writeln!(err, "error: {sentence}")?;
    }
    Ok(())
}
