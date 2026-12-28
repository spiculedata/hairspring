use super::test::write_bundle;
use crate::cli::{CheckArgs, CheckFormat};
use crate::ctx::{CmdResult, Ctx};
use hairspring_core::check::Limits;
use hairspring_engine::sim_check::CheckStatus;
use std::io::Write;

/// Runs the exhaustive check. Exit codes: 0 completed with no violation, 1 violation, 2 error (the caller maps `Err`),
/// 3 a limit was reached and nothing is concluded. A violation whose bundle file cannot be written is printed first
/// and then exits 2: a violation is never reported as anything softer than an error.
pub fn run(
    ctx: &Ctx,
    args: &CheckArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    let limits = Limits {
        max_states: args.max_states,
        max_depth: args.max_depth,
    };
    let report = ctx.engine.check(&args.target, limits)?;
    let saved = report.failure.as_ref().map(|f| {
        write_bundle(&args.bundle_dir, &args.target, &f.bundle).map_err(|e| e.to_string())
    });
    match args.format {
        CheckFormat::Text => {
            write!(out, "{}", report.to_text())?;
            match &saved {
                Some(Ok(path)) => writeln!(
                    out,
                    "bundle written: {}  (replay with `hairspring replay {}`)",
                    path.display(),
                    path.display()
                )?,
                Some(Err(e)) => writeln!(
                    err,
                    "error: the violation was found but its bundle was not written: {e}"
                )?,
                None => {}
            }
        }
        CheckFormat::Json => {
            let mut doc = serde_json::to_value(&report)?;
            doc["bundle_file"] = match &saved {
                Some(Ok(p)) => serde_json::json!(p.display().to_string()),
                _ => serde_json::Value::Null,
            };
            if let Some(Err(e)) = &saved {
                doc["bundle_error"] = serde_json::json!(e);
            }
            writeln!(out, "{}", serde_json::to_string_pretty(&doc)?)?;
        }
    }
    if matches!(saved, Some(Err(_))) {
        return Ok(crate::EXIT_ERROR);
    }
    Ok(match report.status {
        CheckStatus::NoViolation => crate::EXIT_OK,
        CheckStatus::Violation => crate::EXIT_VIOLATION,
        CheckStatus::StateLimit | CheckStatus::DepthLimit => crate::EXIT_INCONCLUSIVE,
    })
}
