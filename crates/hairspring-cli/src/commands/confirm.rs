use super::confirm_text::{
    exit_code, write_checks, write_confirmation, write_no_answer, CheckLine,
};
use crate::cli::ConfirmArgs;
use crate::ctx::{CmdResult, Ctx};
use hairspring_core::bundle::Bundle;
use hairspring_engine::confirm::{
    answer_of, environment_pinned, finding_status, CheckResult, ConfirmRequest, RAN_KEY,
};
use hairspring_hermit::interrupt;
use hairspring_service::{
    CheckView, FailureChecks, RunDetail, Service, ServiceError, MAX_BUNDLE_BYTES,
};
use std::io::{Read, Write};
use std::path::Path;

const RUN_ID_PREFIX: &str = "run_";
const FAILURE_ID_PREFIX: &str = "fail_";

fn request(args: &ConfirmArgs) -> ConfirmRequest {
    ConfirmRequest {
        reruns: args.reruns,
        control: args.control.clone(),
        strict_verify: args.strict_verify,
        needed_faults: args.needed_faults.then_some(args.needed_faults_runs),
        allow_environment_change: args.allow_environment_change,
        wall_secs: args.wall_secs,
    }
}

fn line_of_result(c: &CheckResult) -> CheckLine {
    CheckLine {
        kind: c.kind.as_str().to_owned(),
        status: c.status.as_str().to_owned(),
        passed: c.counts.passed,
        failed: c.counts.failed,
        inconclusive: c.counts.inconclusive,
        command: c.command.clone(),
        detail: c.detail.clone(),
    }
}

fn line_of_view(c: &CheckView) -> CheckLine {
    CheckLine {
        kind: c.kind.clone(),
        status: c.status.clone(),
        passed: c.counts.passed,
        failed: c.counts.failed,
        inconclusive: c.counts.inconclusive,
        command: c.guest.command.clone(),
        detail: c.guest.detail.clone(),
    }
}

/// The checks of one stored confirmation.
fn lines_of(checks: &FailureChecks, confirmation_id: Option<&String>) -> Vec<CheckLine> {
    checks
        .checks
        .iter()
        .filter(|c| Some(&c.confirmation_id) == confirmation_id)
        .map(line_of_view)
        .collect()
}

/// The checks of the confirmation the finding is derived from, which is the one just stored unless that one did not
/// finish (its wall budget ran out) or changed nothing: then the finding comes from an earlier one, and those are its lines.
fn source_confirmation(checks: &FailureChecks) -> Vec<CheckLine> {
    lines_of(checks, checks.confirmation_id.as_ref())
}

/// Whether the newest stored confirmation is not the one the finding comes from.
fn newest_is_set_aside(checks: &FailureChecks) -> bool {
    match (checks.checks.last(), &checks.confirmation_id) {
        (Some(last), Some(source)) => &last.confirmation_id != source,
        _ => false,
    }
}

/// Whether the newest stored confirmation ran nothing (its bundle was recorded on another backend). The finding is then
/// left as the earlier confirmations had it, and this command still says nothing was shown.
fn newest_ran_nothing(checks: &FailureChecks) -> bool {
    let Some(last) = checks.checks.last() else {
        return false;
    };
    checks
        .checks
        .iter()
        .filter(|c| c.confirmation_id == last.confirmation_id)
        .all(|c| c.guest.detail.get(RAN_KEY).is_some_and(|v| v == "false"))
}

/// Confirms one stored failure and returns what its checks now say.
fn confirm_stored(
    ctx: &Ctx,
    svc: &Service,
    failure_id: &str,
    req: &ConfirmRequest,
) -> CmdResult<FailureChecks> {
    Ok(svc.confirm_failure(&ctx.engine, failure_id, req, &mut |_| {
        !interrupt::requested()
    })?)
}

/// What confirming a run's failures came to: the ones confirmed, and the ones the service refused, each with its words.
pub(super) struct RunConfirmations {
    pub done: Vec<FailureChecks>,
    pub refused: Vec<(String, String)>,
}

/// Confirms every stored failure of a run in turn. A failure the service refuses (its bundle is for another target or
/// cannot be read) is recorded and the run's other failures go on; any other error ends it. `None` when Ctrl-C ended
/// it: the checks that finished are stored and the rest are recorded as skipped.
pub(super) fn confirm_stored_run_partial(
    ctx: &Ctx,
    svc: &Service,
    detail: &RunDetail,
    req: &ConfirmRequest,
) -> CmdResult<Option<RunConfirmations>> {
    let mut all = RunConfirmations {
        done: Vec::with_capacity(detail.failures.len()),
        refused: Vec::new(),
    };
    for failure in &detail.failures {
        match confirm_stored(ctx, svc, &failure.id, req) {
            Ok(checks) => all.done.push(checks),
            Err(e) => match e.downcast::<ServiceError>().map(|b| *b) {
                Ok(ServiceError::InvalidRequest(words)) => {
                    all.refused.push((failure.id.clone(), words));
                }
                Ok(other) => return Err(Box::new(other)),
                Err(e) => return Err(e),
            },
        }
        if interrupt::requested() {
            return Ok(None);
        }
    }
    Ok(Some(all))
}

/// Confirms every stored failure of a run in turn, and returns what each one's checks now say, or the first refusal as
/// an error. `None` when Ctrl-C ended it.
pub(super) fn confirm_stored_run(
    ctx: &Ctx,
    svc: &Service,
    detail: &RunDetail,
    req: &ConfirmRequest,
) -> CmdResult<Option<Vec<FailureChecks>>> {
    let Some(all) = confirm_stored_run_partial(ctx, svc, detail, req)? else {
        return Ok(None);
    };
    match all.refused.into_iter().next() {
        Some((_, words)) => Err(words.into()),
        None => Ok(Some(all.done)),
    }
}

pub(super) fn write_stored(out: &mut dyn Write, checks: &FailureChecks) -> CmdResult<i32> {
    writeln!(out, "failure {}", checks.failure_id)?;
    if newest_ran_nothing(checks) {
        let tail = if checks.confirmation_id.is_some() {
            "the finding below is from the earlier checks"
        } else {
            "no earlier confirmation ran, so the finding is candidate"
        };
        writeln!(
            out,
            "nothing was run: the bundle was recorded on another backend than the target's, so this confirmation shows nothing about the bug; {tail}"
        )?;
    } else if newest_is_set_aside(checks) && checks.latest_without_answer.is_some() {
        writeln!(
            out,
            "this confirmation changed nothing: some or all of its checks were inconclusive"
        )?;
        write_checks(
            out,
            &lines_of(checks, checks.latest_without_answer.as_ref()),
        )?;
        writeln!(
            out,
            "the finding stays as it was and comes from these earlier checks:"
        )?;
    } else if newest_is_set_aside(checks) {
        writeln!(
            out,
            "this confirmation did not finish (cancelled, or out of time), so the finding comes from the last one that did; its checks are shown"
        )?;
    }
    write_confirmation(
        out,
        &source_confirmation(checks),
        &checks.finding,
        checks.environment_pinned,
    )?;
    let answer = checks.answer_of_newest();
    write_no_answer(out, answer, &checks.finding)?;
    Ok(exit_code(answer))
}

fn bundle_text(ctx: &Ctx, input: &str) -> CmdResult<String> {
    if input == "-" {
        let mut s = String::new();
        std::io::stdin()
            .take(MAX_BUNDLE_BYTES as u64 + 1)
            .read_to_string(&mut s)?;
        return Ok(s);
    }
    if Path::new(input).is_file() {
        let size = std::fs::metadata(input)?.len() as usize;
        if size > MAX_BUNDLE_BYTES {
            return Err(format!("bundle file exceeds {MAX_BUNDLE_BYTES} bytes").into());
        }
        return Ok(std::fs::read_to_string(input)?);
    }
    if input.len() == 64 && input.chars().all(|c| c.is_ascii_hexdigit()) {
        if let Some(text) = ctx.service()?.get_bundle(input)? {
            return Ok(text);
        }
    }
    Err(format!(
        "`{input}` is not a run or failure id, a readable bundle file or a stored bundle hash"
    )
    .into())
}

/// Confirms a bundle that is not a stored failure. Nothing is stored.
fn confirm_bundle(
    ctx: &Ctx,
    svc: &Service,
    input: &str,
    req: &ConfirmRequest,
    json: bool,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> CmdResult<i32> {
    let text = bundle_text(ctx, input)?;
    let checks = svc.confirm_bundle(&ctx.engine, &text, req, &mut |_| !interrupt::requested())?;
    if interrupt::requested() {
        return write_interrupted(err, false);
    }
    let finding = finding_status(&checks).as_str();
    let answer = answer_of(&checks);
    if json {
        let value = serde_json::json!({ "finding": finding, "stored": false, "checks": checks });
        writeln!(out, "{value}")?;
    } else {
        let bundle = Bundle::decode(&text).map_err(|e| format!("invalid bundle: {e}"))?;
        writeln!(
            out,
            "bundle of target `{}` (not stored: it is not a stored failure; confirm its run id or failure id to keep the checks)",
            bundle.target
        )?;
        let lines: Vec<CheckLine> = checks.iter().map(line_of_result).collect();
        write_confirmation(out, &lines, finding, environment_pinned(&checks))?;
        write_no_answer(out, answer, finding)?;
    }
    Ok(exit_code(answer))
}

/// What Ctrl-C leaves behind, said on stdout where the rest of the confirmation is.
pub(super) fn write_interrupted(err: &mut dyn Write, stored: bool) -> CmdResult<i32> {
    let kept = if stored {
        "the checks that finished are stored and the rest are recorded as skipped"
    } else {
        "nothing was stored"
    };
    writeln!(
        err,
        "hairspring: interrupted; any check still running was stopped and what it had started was ended ({kept})"
    )?;
    Ok(crate::EXIT_INTERRUPTED)
}

pub fn run(
    ctx: &Ctx,
    args: &ConfirmArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(
            err,
            "warning: cannot catch Ctrl-C ({e}); it will end hairspring without ending what a check has started"
        )?;
    }
    let req = request(args);
    let svc = ctx.service()?;
    let input = args.input.as_str();
    if input.starts_with(FAILURE_ID_PREFIX) {
        let checks = confirm_stored(ctx, &svc, input, &req)?;
        if interrupt::requested() {
            return write_interrupted(err, true);
        }
        if args.json {
            writeln!(out, "{}", serde_json::to_string(&checks)?)?;
            return Ok(exit_code(checks.answer_of_newest()));
        }
        return write_stored(out, &checks);
    }
    if input.starts_with(RUN_ID_PREFIX) {
        let detail = svc
            .get_run(input)?
            .ok_or_else(|| format!("no stored run `{input}`"))?;
        if detail.failures.is_empty() {
            return Err(format!("run `{input}` has no failure to confirm").into());
        }
        let Some(RunConfirmations { done: all, refused }) =
            confirm_stored_run_partial(ctx, &svc, &detail, &req)?
        else {
            return write_interrupted(err, true);
        };
        // A refused failure is said on stderr, in the service's fixed words, and makes the exit status an error even
        // though the run's other failures were confirmed.
        for (id, words) in &refused {
            writeln!(err, "failure {id}: not confirmed: {words}")?;
        }
        let refused_code = if refused.is_empty() {
            crate::EXIT_OK
        } else {
            crate::EXIT_ERROR
        };
        if args.json {
            // One document however many failures the run has: an array with an entry per failure. A failure the service
            // refused has `{"failure_id": ..., "refused": "<its words>"}` in place of its checks.
            let mut entries = all
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            entries.extend(
                refused
                    .iter()
                    .map(|(id, words)| serde_json::json!({ "failure_id": id, "refused": words })),
            );
            writeln!(out, "{}", serde_json::to_string(&entries)?)?;
            return Ok(all
                .iter()
                .map(|checks| exit_code(checks.answer_of_newest()))
                .fold(refused_code, i32::max));
        }
        let mut code = refused_code;
        for checks in &all {
            code = code.max(write_stored(out, checks)?);
        }
        return Ok(code);
    }
    confirm_bundle(ctx, &svc, input, &req, args.json, (out, err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_service::CheckGuest;
    use std::collections::BTreeMap;

    fn view(confirmation: &str, kind: &str, status: &str, ran: bool) -> CheckView {
        let detail = if ran {
            BTreeMap::new()
        } else {
            BTreeMap::from([("ran".to_string(), "false".to_string())])
        };
        CheckView {
            id: format!("{confirmation}-{kind}"),
            confirmation_id: confirmation.into(),
            ordinal: 0,
            kind: kind.into(),
            status: status.into(),
            counts: Default::default(),
            artefacts: vec![],
            environment: BTreeMap::new(),
            started_at: 0,
            finished_at: 0,
            runner_trusted: true,
            created_at: 0,
            guest: CheckGuest {
                command: String::new(),
                detail,
            },
        }
    }

    fn after_a_confirmed_finding(second: CheckView) -> FailureChecks {
        let no_answer = second.status == "inconclusive";
        FailureChecks {
            latest_without_answer: no_answer.then(|| second.confirmation_id.clone()),
            failure_id: "fail_1".into(),
            finding: "confirmed".into(),
            confirmation_id: Some("c1".into()),
            environment_pinned: false,
            checks: vec![
                view("c1", "same_seed_rerun", "pass", true),
                view("c1", "bundle_replay", "pass", true),
                second,
            ],
        }
    }

    #[test]
    fn a_confirmation_that_ran_nothing_exits_3_whatever_the_finding_stays_at() {
        let checks = after_a_confirmed_finding(view("c2", "bundle_replay", "inconclusive", false));
        assert_eq!(
            exit_code(checks.answer_of_newest()),
            crate::EXIT_INCONCLUSIVE
        );
    }

    #[test]
    fn a_confirmation_without_an_answer_exits_3_and_shows_its_own_checks_before_the_earlier_ones() {
        for finding in ["confirmed", "not_reproducible", "control_failed"] {
            let mut second = view("c2", "strict_verify", "inconclusive", true);
            let why = ("inconclusive".to_string(), "no machine".to_string());
            second.guest.detail = BTreeMap::from([why]);
            let mut checks = after_a_confirmed_finding(second);
            checks.finding = finding.into();
            let mut out = Vec::new();
            let code = write_stored(&mut out, &checks).unwrap();
            let said = String::from_utf8(out).unwrap();
            assert_eq!(code, crate::EXIT_INCONCLUSIVE, "{said}");
            let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}: {said}"));
            assert!(at("changed nothing") < at("no machine"), "{said}");
            assert!(at("no machine") < at("stays as it was"), "{said}");
            assert!(at("stays as it was") < at("same_seed_rerun"), "{said}");
            assert!(said.contains(&format!("finding: {finding}")), "{said}");
            assert!(!said.contains("did not finish"), "{said}");
        }
    }

    /// The same checks give the same exit code, first or after any finding.
    #[test]
    fn the_exit_code_comes_from_the_newest_confirmations_own_checks() {
        let kinds = ["same_seed_rerun", "bundle_replay", "strict_verify"];
        for (statuses, code) in [
            (&["pass", "pass"][..], crate::EXIT_VIOLATION),
            (&["pass", "pass", "pass"], crate::EXIT_VIOLATION),
            (&["pass", "pass", "fail"], crate::EXIT_VIOLATION),
            (&["fail", "fail"], crate::EXIT_OK),
            (&["pass"], crate::EXIT_INCONCLUSIVE),
            (&["pass", "pass", "inconclusive"], crate::EXIT_INCONCLUSIVE),
            (&["pass", "pass", "skipped"], crate::EXIT_INCONCLUSIVE),
            (&["fail", "inconclusive"], crate::EXIT_INCONCLUSIVE),
        ] {
            let own = kinds.iter().zip(statuses);
            let own: Vec<CheckView> = own.map(|(k, s)| view("c2", k, s, true)).collect();
            for finding in ["candidate", "confirmed", "not_reproducible"] {
                let mut checks = after_a_confirmed_finding(own[0].clone());
                checks.checks.extend(own[1..].iter().cloned());
                checks.finding = finding.into();
                let mut out = Vec::new();
                assert_eq!(write_stored(&mut out, &checks).unwrap(), code, "{own:?}");
                checks.checks.drain(..2);
                checks.confirmation_id = Some("c2".into());
                assert_eq!(write_stored(&mut out, &checks).unwrap(), code, "{own:?}");
            }
        }
    }

    /// A miss beside a run that failed otherwise is no fix, so it is not the 0 of a miss.
    #[test]
    fn a_miss_beside_another_failure_exits_3() {
        let mut other = view("c2", "bundle_replay", "fail", true);
        let how = ("other_failure".to_string(), "exit 4".to_string());
        other.guest.detail = BTreeMap::from([how]);
        let mut checks = after_a_confirmed_finding(other);
        checks.finding = "candidate".into();
        checks.confirmation_id = Some("c2".into());
        let mut out = Vec::new();
        assert_eq!(
            write_stored(&mut out, &checks).unwrap(),
            crate::EXIT_INCONCLUSIVE
        );
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("another failure"), "{said}");
    }

    #[test]
    fn with_no_earlier_confirmation_it_says_so_and_does_not_point_at_earlier_checks() {
        let mut checks =
            after_a_confirmed_finding(view("c2", "bundle_replay", "inconclusive", false));
        checks.checks.drain(..2);
        checks.finding = "candidate".into();
        checks.confirmation_id = None;
        let mut out = Vec::new();
        write_stored(&mut out, &checks).unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains("no earlier confirmation ran"), "{said}");
        assert!(!said.contains("from the earlier checks"), "{said}");
    }

    #[test]
    fn a_confirmation_that_ran_nothing_is_said_so_and_not_called_unfinished() {
        let checks = after_a_confirmed_finding(view("c2", "bundle_replay", "inconclusive", false));
        let mut out = Vec::new();
        let code = write_stored(&mut out, &checks).unwrap();
        let said = String::from_utf8(out).unwrap();
        assert_eq!(code, crate::EXIT_INCONCLUSIVE);
        assert!(said.contains("nothing was run"), "{said}");
        assert!(!said.contains("did not finish"), "{said}");
    }
}
