//! Whether two runs of a target are alike enough for a difference between them to mean something.
//!
//! It says `same` only of what both runs recorded. Digests are compared here and never served, because a short value can be
//! guessed from its digest.
use super::earlier_view::Alike;
use super::kept::KeptWays;
use crate::types::JobPayload;
use crate::{Result, Service};
use hairspring_core::bundle::Bundle;
use hairspring_core::environment::EnvironmentIdentity;
use hairspring_engine::branch::is_input_id;
use hairspring_store::{FailureFilter, RunInputsRecord, RunRecord};
use std::collections::{BTreeMap, BTreeSet};

/// The recorded inputs that are the program and how it is started, by their name in any scheme.
const PROGRAM_INPUTS: [&str; 4] = ["module_sha", "target_exe_sha", "target_argv", "cwd"];
/// A simulation is compiled into Hairspring itself.
const SIM_PROGRAM: &str = "hairspring_sha";
const SIM_SCHEME: &str = "sim/1";
/// Inputs that the two runs have in common anyway, or that are compared as the backend.
const ALWAYS_SAME: [&str; 2] = ["target", "backend"];
/// How the environment fields of a bundle that are about the program begin.
const PROGRAM_FIELDS: &str = "target.";
/// The program of a WebAssembly target in a bundle.
const MODULE_PARAM: &str = "module_hash";

/// Whether the run is not an ordinary one of its target: it left the faults out, or started from a point of a trial.
pub(crate) fn is_apart(config_json: &str) -> bool {
    payload(config_json).is_some_and(|p| p.without_faults || p.branch.is_some())
}

/// Whether the run started from a point of a trial.
pub(super) fn is_branch(config_json: &str) -> bool {
    payload(config_json).is_some_and(|p| p.branch.is_some())
}

fn payload(config_json: &str) -> Option<JobPayload> {
    serde_json::from_str(config_json).ok()
}

fn entry(what: &'static str, same: Option<bool>) -> Alike {
    Alike {
        what,
        standing: match same {
            Some(true) => "same",
            Some(false) => "differs",
            None => "not_known",
        },
        fields: Vec::new(),
    }
}

/// Recorded values by name; `None` for one that could not be recorded.
type Recorded = BTreeMap<String, Option<String>>;

/// One difference is enough to differ; without one, everything must be recorded in both to be the same.
fn compare(a: &Recorded, b: &Recorded) -> Option<bool> {
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let pairs = names.iter().map(|n| {
        let of = |r: &Recorded| r.get(*n).cloned().flatten();
        Some(of(a)? == of(b)?)
    });
    let pairs: Vec<Option<bool>> = pairs.collect();
    match pairs.contains(&Some(false)) {
        true => Some(false),
        false => (!pairs.is_empty() && !pairs.contains(&None)).then_some(true),
    }
}

/// What a run recorded of its program and of its environment.
#[derive(Default)]
struct Instrument {
    program: Recorded,
    environment: Recorded,
    /// The run has no environment that could change what it does.
    no_environment: bool,
}

fn from_inputs(record: &RunInputsRecord) -> Instrument {
    let sim = record.scheme == SIM_SCHEME;
    let is_program = |name: &str| PROGRAM_INPUTS.contains(&name) || (sim && name == SIM_PROGRAM);
    let recorded = record.fields.iter().map(|(n, v)| (n, Some(v.clone())));
    let all = recorded.chain(record.missing.iter().map(|n| (n, None)));
    let (program, environment) = all
        .filter(|(n, _)| !ALWAYS_SAME.contains(&n.as_str()))
        .map(|(n, v)| (n.clone(), v))
        .partition(|(n, _)| is_program(n));
    Instrument {
        program,
        environment,
        no_environment: sim,
    }
}

fn from_bundle(bundle: &Bundle) -> Instrument {
    let parsed = EnvironmentIdentity::from_bundle(bundle);
    let fields = parsed.identity.iter().flat_map(|i| i.fields());
    let fields = fields.map(|(n, v)| (n.to_owned(), Some(v.to_owned())));
    // Fields that a newer build wrote cannot be compared here.
    let unknown = parsed.unknown_must_match().into_iter().map(String::from);
    let unread = parsed
        .malformed
        .iter()
        .cloned()
        .chain(unknown)
        .map(|n| (n, None));
    let (mut program, environment): (Recorded, Recorded) = fields
        .chain(unread)
        .partition(|(n, _)| n.starts_with(PROGRAM_FIELDS));
    if let Some(module) = bundle.params.get(MODULE_PARAM) {
        program.insert(MODULE_PARAM.into(), Some(module.clone()));
    }
    Instrument {
        program,
        environment,
        no_environment: false,
    }
}

/// Which settings the two runs were started with differ. `None` when one cannot be read.
fn settings(a: &RunRecord, b: &RunRecord) -> Option<Vec<&'static str>> {
    let (x, y) = (payload(&a.config_json)?, payload(&b.config_json)?);
    let branch = |p: &JobPayload| serde_json::to_string(&p.branch).unwrap_or_default();
    let faults = |p: &JobPayload| serde_json::to_string(&p.faults).unwrap_or_default();
    let differ = [
        ("backend", a.backend != b.backend),
        ("budget", x.budget != y.budget),
        ("mode", x.mode != y.mode),
        (
            "faults",
            x.without_faults != y.without_faults || faults(&x) != faults(&y),
        ),
        ("start", branch(&x) != branch(&y)),
    ];
    let named = differ.into_iter().filter(|(_, d)| *d).map(|(n, _)| n);
    Some(named.collect())
}

/// Two input ids, each whole or cut to its first characters. `None` for a text that is too short to be one.
fn same_id(a: &str, b: &str) -> Option<bool> {
    (is_input_id(a) && is_input_id(b)).then(|| a.starts_with(b) || b.starts_with(a))
}

fn first_bundle(svc: &Service, run_id: &str) -> Result<Option<Bundle>> {
    let filter = FailureFilter {
        run_id: Some(run_id.to_owned()),
        ..FailureFilter::default()
    };
    let Some(failure) = svc.store.list_failures_page(&filter, 0, 1)?.pop() else {
        return Ok(None);
    };
    let blob = svc.store.get_blob(&failure.bundle_hash)?;
    Ok(blob
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|text| Bundle::decode(&text).ok()))
}

/// What the two runs recorded of the program and the machine, by the best that both have: the inputs of the run, one id for all
/// of its input, or the bundle of a failure.
fn instruments(svc: &Service, a: &str, b: &str) -> Result<Vec<Alike>> {
    let inputs = Option::zip(svc.store.get_run_inputs(a)?, svc.store.get_run_inputs(b)?);
    if let Some((x, y)) = inputs.filter(|(x, y)| x.scheme == y.scheme) {
        return Ok(compared(&from_inputs(&x), &from_inputs(&y)));
    }
    if let Some((x, y)) = Option::zip(svc.stated_input_id(a)?, svc.stated_input_id(b)?) {
        return Ok(vec![entry("input", same_id(&x, &y))]);
    }
    let bundle = |id| -> Result<Instrument> {
        let bundle = first_bundle(svc, id)?;
        Ok(bundle.as_ref().map(from_bundle).unwrap_or_default())
    };
    Ok(compared(&bundle(a)?, &bundle(b)?))
}

fn compared(x: &Instrument, y: &Instrument) -> Vec<Alike> {
    let mut out = vec![entry("program", compare(&x.program, &y.program))];
    if !(x.no_environment && y.no_environment) {
        out.push(entry(
            "environment",
            compare(&x.environment, &y.environment),
        ));
    }
    out
}

pub(super) fn alike(
    svc: &Service,
    (a, ways_a): (&RunRecord, &KeptWays),
    (b, ways_b): (&RunRecord, &KeptWays),
) -> Result<Vec<Alike>> {
    let mut out = instruments(svc, &a.id, &b.id)?;
    let differ = settings(a, b);
    out.push(Alike {
        fields: differ.clone().unwrap_or_default(),
        ..entry("settings", differ.map(|d| d.is_empty()))
    });
    let stored = !ways_a.ran.is_empty() && !ways_b.ran.is_empty();
    let seeds = stored.then(|| ways_a.ran.same(&ways_b.ran)).flatten();
    out.push(entry("seeds", seeds));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pairs: &[(&str, Option<&str>)]) -> Recorded {
        let owned = pairs
            .iter()
            .map(|(n, v)| (n.to_string(), v.map(String::from)));
        owned.collect()
    }

    #[test]
    fn one_difference_is_enough_and_the_same_needs_all_of_it() {
        let whole = of(&[("a", Some("1")), ("b", Some("2"))]);
        let part = of(&[("a", Some("1")), ("b", None)]);
        let other = of(&[("a", Some("9")), ("b", None)]);
        assert_eq!(compare(&whole, &whole), Some(true));
        assert_eq!(compare(&whole, &part), None);
        assert_eq!(compare(&part, &part), None);
        assert_eq!(compare(&whole, &other), Some(false));
        assert_eq!(compare(&whole, &of(&[("a", Some("1"))])), None);
        assert_eq!(compare(&of(&[]), &of(&[])), None);
    }

    #[test]
    fn an_id_cut_short_is_compared_as_far_as_it_goes() {
        let (short, whole) = ("ab".repeat(6), "ab".repeat(32));
        assert_eq!(same_id(&short, &whole), Some(true));
        assert_eq!(same_id(&"ac".repeat(6), &whole), Some(false));
        assert_eq!(same_id("a", &whole), None, "too short to say anything");
    }
}
