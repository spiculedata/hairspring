//! `hairspring output`: what one trial of a stored run wrote, as far as it was kept; of a Compose project by service.
use super::search_output::stream;
use super::trials::first_trials;
use crate::cli::StreamArg;
use crate::ctx::{CmdResult, Ctx};
use clap::{ArgGroup, Args};
use hairspring_service::ndjson::Listing;
use hairspring_service::view::{OmittedBytes, TrialDetail};
use hairspring_service::{displayable, Service, TrialQuery};
use serde_json::{json, Map};
use std::io::Write;

#[derive(Args)]
#[command(
    group = ArgGroup::new("which").required(true),
    after_help = "Only output that was kept can be shown: most passing trials of a large run keep none, and a passing trial of a `sim` target never has any. Lines are numbered within the kept text of their stream, as in `hairspring search-output`. The command does not show in which order lines of different streams or services came; for a Compose project's trial the web UI shows what is known of it (experimental). Control characters are shown as \\u{1B}; with --json the text is as it was kept.\n\nExit codes:\n  0 shown\n  2 error, including a trial that kept no output"
)]
pub struct OutputArgs {
    /// A run id (run_...).
    pub id: String,
    /// The trial, by its number in the run (the first is 0).
    #[arg(long, group = "which")]
    pub trial: Option<u64>,
    /// The trial, by the seed it ran.
    #[arg(long, group = "which")]
    pub seed: Option<u64>,
    /// Only this service of a target with several (experimental): its name, or its number in the record, where 0 is the test service.
    #[arg(long, value_name = "NAME")]
    pub service: Option<String>,
    /// Only this output stream (default: both).
    #[arg(long, value_enum)]
    pub stream: Option<StreamArg>,
    /// Print NDJSON: one line per stream with its text under `guest`, then `{"_next":null}`.
    #[arg(long)]
    pub json: bool,
}

/// The streams of one program of the trial, and what is missing from them.
struct Source {
    number: usize,
    /// `None` for the only program, or the test service.
    name: Option<String>,
    streams: Vec<&'static str>,
    omitted: OmittedBytes,
    incomplete: bool,
}

struct Shown {
    service: usize,
    name: Option<String>,
    stream: &'static str,
    omitted_bytes: u64,
    incomplete: bool,
    text: String,
}

fn number_of(svc: &Service, args: &OutputArgs) -> CmdResult<u64> {
    let Some(seed) = args.seed else {
        return args
            .trial
            .ok_or_else(|| "--trial or --seed is needed".into());
    };
    let query = TrialQuery {
        seed: Some(seed.to_string()),
        ..TrialQuery::default()
    };
    let (rows, _) = first_trials(svc, &args.id, &query, 1)?;
    let row = rows.first();
    row.map(|t| t.seq)
        .ok_or_else(|| format!("run `{}` has no stored trial with seed {seed}", args.id).into())
}

fn detail_of(svc: &Service, run: &str, seq: u64) -> CmdResult<TrialDetail> {
    if let Some(detail) = svc.trial_detail(run, seq)? {
        return Ok(detail);
    }
    Err(match svc.get_run(run)? {
        Some(_) => format!("run `{run}` has no stored trial {seq}"),
        None => format!("no stored run `{}`", displayable(run)),
    }
    .into())
}

fn sources(d: &TrialDetail) -> Vec<Source> {
    let main = Source {
        number: 0,
        name: None,
        streams: d.output_streams.clone(),
        omitted: d.output_omitted_bytes,
        incomplete: d.output_incomplete,
    };
    let others = d.output_services.iter().map(|s| Source {
        number: s.service,
        name: Some(s.guest.name.clone()),
        streams: s.output_streams.clone(),
        omitted: s.output_omitted_bytes,
        incomplete: s.output_incomplete,
    });
    std::iter::once(main).chain(others).collect()
}

/// The source that `wanted` names. A name goes before a number, so that a service called `1` can be asked for.
fn only_service(all: Vec<Source>, wanted: Option<&str>) -> CmdResult<Vec<Source>> {
    let Some(wanted) = wanted else {
        return Ok(all);
    };
    let by_name = all.iter().position(|s| s.name.as_deref() == Some(wanted));
    let by_number = || all.iter().position(|s| s.number.to_string() == wanted);
    if let Some(at) = by_name.or_else(by_number) {
        return Ok(all.into_iter().skip(at).take(1).collect());
    }
    let names: Vec<String> = all
        .iter()
        .filter_map(|s| s.name.as_deref())
        .map(displayable)
        .collect();
    Err(match names.as_slice() {
        [] => "this trial's output is of one program, so there is no other service to name".into(),
        names => format!(
            "this trial kept no output of a service with that name; there are {} (and 0, the test service)",
            names.join(", ")
        )
        .into(),
    })
}

fn read(svc: &Service, args: &OutputArgs, seq: u64, sources: Vec<Source>) -> CmdResult<Vec<Shown>> {
    let wanted = args.stream.map(stream);
    let mut shown = Vec::new();
    for s in sources {
        for name in s
            .streams
            .iter()
            .copied()
            .filter(|n| wanted.is_none_or(|w| w == *n))
        {
            let Some(text) = svc.trial_service_output(&args.id, seq, s.number, name)? else {
                continue;
            };
            shown.push(Shown {
                service: s.number,
                name: s.name.clone(),
                stream: name,
                omitted_bytes: if name == "stderr" {
                    s.omitted.stderr
                } else {
                    s.omitted.stdout
                },
                incomplete: s.incomplete,
                text,
            });
        }
    }
    Ok(shown)
}

fn write_text(shown: &[Shown], out: &mut dyn Write) -> CmdResult<()> {
    for s in shown {
        let service = s
            .name
            .as_deref()
            .map(|n| format!("service {}  ", displayable(n)));
        let cut = (s.omitted_bytes > 0)
            .then(|| format!("  ({} bytes cut from the middle)", s.omitted_bytes));
        let lost = s
            .incomplete
            .then_some("  (some of it was or may have been lost)");
        writeln!(
            out,
            "{}{}{}{}",
            service.unwrap_or_default(),
            s.stream,
            cut.unwrap_or_default(),
            lost.unwrap_or_default()
        )?;
        let mut lines: Vec<&str> = s.text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        for (i, line) in lines.iter().enumerate() {
            writeln!(out, "    {:>6}  {}", i + 1, displayable(line))?;
        }
    }
    Ok(())
}

fn write_json(shown: &[Shown], detail: &TrialDetail, out: &mut dyn Write) -> CmdResult<()> {
    let item = |s: &Shown| {
        json!({
            "run_id": detail.run_id, "seq": detail.trial.seq, "seed": detail.trial.seed,
            "service": s.service, "stream": s.stream,
            "omitted_bytes": s.omitted_bytes, "incomplete": s.incomplete,
            "guest": { "service": s.name, "text": s.text },
        })
    };
    let listing = Listing {
        items: shown.iter().map(item).collect(),
        next: None,
        page: Map::new(),
    };
    write!(out, "{}", listing.encode())?;
    Ok(())
}

pub fn run(ctx: &Ctx, args: &OutputArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let svc = ctx.service()?;
    let seq = number_of(&svc, args)?;
    let detail = detail_of(&svc, &args.id, seq)?;
    if !detail.trial.has_output {
        let why = match detail.trial.kept {
            "dropped_cap" => "the run had used its allowance for kept output",
            _ => "most passing trials keep none, a passing trial of a `sim` target never has any, and `sim` and `wasm` trials stored by an older version have none",
        };
        return Err(format!("no output was kept for trial {seq}: {why}").into());
    }
    let sources = only_service(sources(&detail), args.service.as_deref())?;
    let shown = read(&svc, args, seq, sources)?;
    if shown.is_empty() {
        return Err(
            format!("the record of trial {seq} has no such stream, or cannot be read").into(),
        );
    }
    if args.json {
        write_json(&shown, &detail, out)?;
    } else {
        write_text(&shown, out)?;
    }
    Ok(crate::EXIT_OK)
}
