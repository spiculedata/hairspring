//! Taking per-trial records from a worker.
//!
//! A worker is a separate process, possibly remote and possibly compromised, and the text in its records is later shown
//! to people and to AI agents. Every field is therefore re-checked here against the protocol's own limits, the digest
//! is decoded and checked against the catalog the server holds, and a batch is stored all or nothing. A record that breaks
//! a rule is stored as a marked stand-in (`refused_row`); one whose number or seed is wrong refuses the batch.
use crate::digest_cap::stand_in;
use crate::query::is_schedule_fingerprint;
use crate::refused_row::{is_refused_reason, reason_rule};
use crate::sweep::RowRules;
use crate::types::IngestReceipt;
use crate::{Result, Service, ServiceError};
use hairspring_engine::config::MAX_TRIALS_CAP;
use hairspring_engine::kept_faults::{
    KeptEvents, KeptPlan, EVENTS_KEY, FAULTS_KEY, MAX_EVENTS_JSON_BYTES,
};
use hairspring_engine::kept_order::{self, ORDER_KEY};
use hairspring_engine::kept_output::{
    CUT_AT_KEY, ENDS_KEY, END_CODE_KEY, END_SIGNAL_KEY, INCOMPLETE_KEY, MAX_ENDS, MAX_SERVICES,
    MAX_SERVICE_NAME_BYTES, SERVICES_KEY, SERVICE_NAME_KEY,
};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport, MAX_COUNTER};
use hairspring_props::limits::MAX_IDS_PER_RUN;
use hairspring_props::record::{TrialRecord, MAX_DETAIL_BYTES};
use hairspring_props::trial::failure_basis;
use hairspring_props::valid::is_plain_text;
use hairspring_props::{CatalogRow, CatalogUpdate, RunCatalog, TrialDigest};
use hairspring_store::{
    CatalogRowRecord, IngestOutcome, Job, NewTrial, RunRecord, TrialBatch, TrialVerdict,
    MAX_BATCH_BYTES, MAX_CATALOG_ROWS, MAX_KEPT_OUTPUT_BYTES, MAX_TRIALS_PER_BATCH,
};

/// Longest behaviour hash or schedule fingerprint a worker may send, in characters.
const MAX_HASH_CHARS: usize = 64;
/// The largest exit status, or number of a signal, that a service can have ended with.
const MAX_EXIT_STATUS: u64 = 255;
/// Prefix of the worker ids the process itself uses; remote workers get `wrk_` ids from the server.
const LOCAL_WORKER_PREFIX: &str = "local-";

/// Equality that does not stop at the first difference.
fn same_text(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn invalid(why: impl Into<String>) -> ServiceError {
    ServiceError::InvalidRequest(why.into())
}

fn verdict(v: ReportedVerdict) -> TrialVerdict {
    match v {
        ReportedVerdict::Pass => TrialVerdict::Pass,
        ReportedVerdict::Violation => TrialVerdict::Violation,
        ReportedVerdict::Inconclusive => TrialVerdict::Inconclusive,
        ReportedVerdict::Cut => TrialVerdict::Cut,
        ReportedVerdict::Unusable => TrialVerdict::Unusable,
        ReportedVerdict::Infra => TrialVerdict::Infra,
    }
}

fn hash_field(value: &Option<String>, what: &str) -> Result<()> {
    match value {
        Some(h)
            if h.is_empty()
                || h.len() > MAX_HASH_CHARS
                || !h.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            Err(invalid(format!(
                "{what} must be 1-{MAX_HASH_CHARS} letters and digits"
            )))
        }
        _ => Ok(()),
    }
}

/// A schedule fingerprint must be one the `fp` filter can name: 16 to 64 lower case hex digits.
fn fingerprint_field(value: &Option<String>) -> Result<()> {
    match value {
        Some(f) if !is_schedule_fingerprint(f) => Err(invalid(
            "schedule fingerprint must be 16-64 lower case hex digits",
        )),
        _ => Ok(()),
    }
}

/// The kept output must be `{"stdout": text, "stderr": text}`, plus, for a stream the worker had to cut, the number of
/// bytes it left out (`stdout_omitted_bytes`, `stderr_omitted_bytes`: non-negative integers), `incomplete` (only ever
/// `true`) when more was lost than those say, `cut_at_ns` (from when on, as for the byte counts), `services` (the same fields and a `name` for each other service), `ends` (a
/// name, and a `code` or a `signal`, for each service that ended), `events` and `faults` (a sound [`KeptEvents`] and
/// [`KeptPlan`]), `order` (see [`kept_order`]), and an optional `schedule` object. Nothing else.
fn check_output(text: &str) -> Result<()> {
    if text.len() > MAX_KEPT_OUTPUT_BYTES {
        return Err(invalid("kept output is too large"));
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| invalid("kept output is not valid JSON"))?;
    let Some(object) = value.as_object() else {
        return Err(invalid("kept output must be a JSON object"));
    };
    let shaped = object.iter().all(|(k, v)| match k.as_str() {
        // The scheduler summary. Its fields are checked when it is served, so a bad one costs the summary and not
        // the trial.
        "schedule" => v.is_object(),
        SERVICES_KEY => are_services(v),
        ENDS_KEY => are_ends(v),
        EVENTS_KEY => {
            serde_json::from_value::<KeptEvents>(v.clone()).is_ok_and(|e| e.is_sound())
                && v.to_string().len() <= MAX_EVENTS_JSON_BYTES + 64
        }
        ORDER_KEY => kept_order::is_sound(v),
        FAULTS_KEY => serde_json::from_value::<KeptPlan>(v.clone()).is_ok_and(|f| f.is_sound()),
        _ => is_stream_field(k, v),
    });
    if shaped {
        Ok(())
    } else {
        Err(invalid(
            "kept output may hold only stdout and stderr text, their omitted byte counts, the same for other services, how services ended, sound records of events and faults, and the order in which output came",
        ))
    }
}

fn is_stream_field(key: &str, v: &serde_json::Value) -> bool {
    match key {
        "stdout" | "stderr" => v.is_string(),
        "stdout_omitted_bytes" | "stderr_omitted_bytes" | CUT_AT_KEY => v.is_u64(),
        INCOMPLETE_KEY => v.as_bool() == Some(true),
        _ => false,
    }
}

/// The other services of a guest that runs several: each has a name and the fields of its two streams.
fn are_services(v: &serde_json::Value) -> bool {
    v.as_array().is_some_and(|list| {
        list.len() <= MAX_SERVICES
            && list.iter().all(|one| {
                one.as_object().is_some_and(|o| {
                    o.get(SERVICE_NAME_KEY).is_some_and(is_service_name)
                        && o.iter()
                            .all(|(k, v)| k == SERVICE_NAME_KEY || is_stream_field(k, v))
                })
            })
    })
}

fn is_service_name(v: &serde_json::Value) -> bool {
    v.as_str()
        .is_some_and(|n| !n.is_empty() && is_plain_text(n, MAX_SERVICE_NAME_BYTES))
}

/// How services ended: each has a name, and a code or a signal.
pub(crate) fn are_ends(v: &serde_json::Value) -> bool {
    let is_status = |v: &serde_json::Value| v.as_u64().is_some_and(|n| n <= MAX_EXIT_STATUS);
    let is_end = |one: &serde_json::Value| {
        one.as_object().is_some_and(|o| {
            let number = match (o.get(END_CODE_KEY), o.get(END_SIGNAL_KEY)) {
                (Some(number), None) | (None, Some(number)) => number,
                _ => return false,
            };
            o.len() == 2
                && is_status(number)
                && o.get(SERVICE_NAME_KEY).is_some_and(is_service_name)
        })
    };
    v.as_array()
        .is_some_and(|list| list.len() <= MAX_ENDS && list.iter().all(is_end))
}

fn check_detail(text: &str) -> Result<()> {
    if text.len() > MAX_DETAIL_BYTES {
        return Err(invalid("kept detail is too large"));
    }
    TrialRecord::decode(text.as_bytes()).map_err(|e| invalid(e.to_string()))?;
    Ok(())
}

fn row_record(u: &CatalogUpdate) -> CatalogRowRecord {
    CatalogRowRecord {
        idx: u.idx,
        prop_id: u.row.id.clone(),
        kind: u.row.kind.as_str().to_owned(),
        must_hit: u.row.kind.must_hit(),
        msg: u.row.msg.clone(),
        loc_file: u.row.loc.as_ref().map(|l| l.file.clone()),
        loc_line: u.row.loc.as_ref().map(|l| l.line),
        loc_func: u.row.loc.as_ref().and_then(|l| l.func.clone()),
        decided: u.row.decided,
    }
}

/// Applies a report's catalog updates to `catalog`. An update that repeats a row the server already holds is a
/// resend, not a change.
fn apply_updates(mut catalog: RunCatalog, updates: &[CatalogUpdate]) -> Result<RunCatalog> {
    for u in updates {
        if catalog.get(u.idx) == Some(&u.row) {
            continue;
        }
        catalog = catalog
            .apply(u, MAX_IDS_PER_RUN)
            .map_err(|e| invalid(e.to_string()))?;
    }
    Ok(catalog)
}

/// A digest that says a property failed cannot belong to a pass, and a pass cannot have timed out. A trial that
/// sent no events (an excluded digest) can be a pass: there is nothing in it to contradict.
fn consistent(v: ReportedVerdict, d: &TrialDigest) -> bool {
    if v != ReportedVerdict::Pass {
        return true;
    }
    let failed = d
        .entries
        .iter()
        .any(|e| e.catalogued && failure_basis(e.kind, e.hits, e.falses).is_some());
    !d.flags.inconclusive && !failed
}

struct Checked {
    trial: NewTrial,
    rows: Vec<CatalogRowRecord>,
}

/// Refuses a record that does not belong to the run: one numbered at or past the number of trials the run was started
/// with, or, in a sweep, one whose seed is not the one its number fixes. `rules` come from the job. Nothing could be
/// stored in its place, so it refuses the batch.
fn check_place(r: &TrialReport, rules: RowRules) -> Result<()> {
    if r.seq >= rules.limit.min(MAX_TRIALS_CAP) {
        return Err(invalid(format!(
            "trial {}: sequence number is past the trials this run was started with",
            r.seq
        )));
    }
    if rules.seed_of(r.seq).is_some_and(|seed| seed != r.seed) {
        return Err(invalid(format!(
            "trial {}: seed is not the one this run gives that trial",
            r.seq
        )));
    }
    Ok(())
}

/// What is stored for a record that broke a rule. A pass that its own digest denies is not stored as one.
fn refused(r: &TrialReport, rule: &str) -> NewTrial {
    let denied = TrialDigest::decode(&r.digest).is_ok_and(|d| !consistent(r.verdict, &d));
    let verdict = match denied {
        true => TrialVerdict::Unusable,
        false => verdict(r.verdict),
    };
    crate::refused_row::stand_in(r.seq, r.seed, verdict, &r.reason, rule)
}

/// The rule a record breaks, or the row to store and the catalog after it (`None` when it is as it was).
fn check_report(
    r: &TrialReport,
    rules: RowRules,
    catalog: &RunCatalog,
) -> std::result::Result<(Checked, Option<RunCatalog>), String> {
    let text = |e: ServiceError| match e {
        ServiceError::InvalidRequest(why) => why,
        other => other.to_string(),
    };
    reason_rule(&r.reason)?;
    hash_field(&r.behaviour_hash, "behaviour hash").map_err(text)?;
    fingerprint_field(&r.schedule_fp).map_err(text)?;
    let limit = MAX_COUNTER;
    if r.syscalls > limit || r.work_ops > limit || r.elapsed_ms > limit {
        return Err("a counter is out of range".into());
    }
    let digest = TrialDigest::decode(&r.digest).map_err(|e| e.to_string())?;
    if digest.flags.excluded && (!digest.entries.is_empty() || !r.catalog.is_empty()) {
        return Err("an excluded trial carries no ids".into());
    }
    if !consistent(r.verdict, &digest) {
        return Err("the verdict contradicts the digest".into());
    }
    r.detail
        .as_deref()
        .map(check_detail)
        .transpose()
        .map_err(text)?;
    r.output
        .as_deref()
        .map(check_output)
        .transpose()
        .map_err(text)?;
    let changes = r.catalog.iter().any(|u| catalog.get(u.idx) != Some(&u.row));
    let next = changes
        .then(|| apply_updates(catalog.clone(), &r.catalog))
        .transpose()
        .map_err(text)?;
    let ids = next.as_ref().unwrap_or(catalog).len();
    let max_idx = digest.entries.iter().map(|e| e.idx).max();
    if max_idx.is_some_and(|m| m as usize >= ids) {
        return Err("the digest refers to an id the catalog does not hold".into());
    }
    let f = digest.flags;
    if rules.in_no_rate && !f.excluded {
        return Err("a run without the target's faults counts in no rate".into());
    }
    let rated =
        !rules.in_no_rate && !f.excluded && !f.inconclusive && !f.degraded && !f.report_missing;
    let trial = NewTrial {
        seq: r.seq,
        seed: r.seed,
        verdict: verdict(r.verdict),
        reason: r.reason.clone(),
        exit_code: r.exit_code,
        signal: r.signal,
        timed_out: f.inconclusive,
        degraded: f.degraded,
        perturbing: f.perturbing,
        report_missing: f.report_missing,
        rated,
        claimable: rated && !f.perturbing,
        behaviour_hash: r.behaviour_hash.clone(),
        schedule_fp: r.schedule_fp.clone(),
        syscalls: r.syscalls,
        work_ops: r.work_ops,
        elapsed_ms: r.elapsed_ms,
        max_idx,
        digest: r.digest.clone(),
        detail: r.detail.as_ref().map(|d| d.clone().into_bytes()),
        output: r.output.as_ref().map(|o| o.clone().into_bytes()),
        kept_dropped: r.kept_dropped,
        on_digest_cap: None,
    };
    let rows = r.catalog.iter().map(row_record).collect();
    Ok((Checked { trial, rows }, next))
}

fn size_of(r: &TrialReport) -> usize {
    r.digest.len()
        + r.detail.as_ref().map_or(0, String::len)
        + r.output.as_ref().map_or(0, String::len)
}

/// Splits records into batches the store will take: at most [`MAX_TRIALS_PER_BATCH`] records, [`MAX_CATALOG_ROWS`] catalog
/// rows and about [`MAX_BATCH_BYTES`] bytes each.
pub(crate) fn batches(reports: &[TrialReport]) -> Vec<&[TrialReport]> {
    let mut out = Vec::new();
    let (mut start, mut bytes, mut rows) = (0, 0, 0);
    for (i, r) in reports.iter().enumerate() {
        let size = size_of(r);
        let full = i - start >= MAX_TRIALS_PER_BATCH
            || bytes + size > MAX_BATCH_BYTES
            || rows + r.catalog.len() > MAX_CATALOG_ROWS;
        if i > start && full {
            out.push(&reports[start..i]);
            (start, bytes, rows) = (i, 0, 0);
        }
        bytes += size;
        rows += r.catalog.len();
    }
    if start < reports.len() {
        out.push(&reports[start..]);
    }
    out
}

impl Service {
    /// Whether rows from this worker may back a claim. The process's own workers are trusted; a remote worker is
    /// trusted only when an administrator said so.
    pub(crate) fn worker_is_trusted(&self, worker_id: &str) -> Result<bool> {
        if worker_id.starts_with(LOCAL_WORKER_PREFIX) {
            return Ok(true);
        }
        Ok(self.store.worker_trusted(worker_id)?.unwrap_or(false))
    }

    /// The run's catalog as the server holds it, or an empty one when the job is on a newer attempt than the rows.
    fn catalog_for(&self, run: &RunRecord, job: &Job) -> Result<RunCatalog> {
        if u64::from(job.attempts) > run.ingest_attempt {
            return Ok(RunCatalog::new());
        }
        let rows = self
            .store
            .get_catalog(&run.id)?
            .into_iter()
            .map(|r| stored_row(&r))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| ServiceError::Internal("a stored catalog row is unreadable".into()))?;
        RunCatalog::from_rows(rows).map_err(|e| ServiceError::Internal(e.to_string()))
    }

    /// Stores a batch of trial records from the worker holding the job's lease, all or nothing. Sending a batch
    /// again changes nothing. A record that breaks a rule is stored as a stand-in and counted in the receipt.
    ///
    /// This form is for code running inside the process (the embedded workers and the in-process path of
    /// [`Service::complete`]), which holds the job's lease directly and has no network caller to authenticate. It
    /// skips the credential check, so no network handler may call it: a remote worker uses
    /// [`Service::ingest_trials_with_secret`].
    pub fn ingest_trials(
        &self,
        job_id: &str,
        worker_id: &str,
        reports: &[TrialReport],
    ) -> Result<IngestReceipt> {
        self.ingest_authenticated(job_id, worker_id, reports)
    }

    /// Checks that the caller really is the worker it names. A worker id is not a credential (anyone with a `run`
    /// token can see ids), so a remote worker proves itself with the secret it was given at registration. There is
    /// no exemption by id: the process's own workers never come through here. Trust is only ever read for an
    /// authenticated worker.
    pub fn authenticate_worker(&self, worker_id: &str, secret: Option<&str>) -> Result<()> {
        let denied = || invalid("invalid worker credential");
        let given = secret.filter(|s| !s.is_empty()).ok_or_else(denied)?;
        let stored = self
            .store
            .worker_secret_hash(worker_id)?
            .ok_or_else(denied)?;
        if same_text(&hairspring_store::sha256_hex(given.as_bytes()), &stored) {
            Ok(())
        } else {
            Err(denied())
        }
    }

    /// Stores a batch of trial records from a remote worker, after checking its secret. See
    /// [`Service::ingest_trials`].
    pub fn ingest_trials_with_secret(
        &self,
        job_id: &str,
        worker_id: &str,
        secret: Option<&str>,
        reports: &[TrialReport],
    ) -> Result<IngestReceipt> {
        self.authenticate_worker(worker_id, secret)?;
        self.ingest_authenticated(job_id, worker_id, reports)
    }

    /// Stores catalog rows from a remote worker ahead of the trial that brings them, after checking its secret. A
    /// worker uses it for a trial whose catalog does not fit in one request with the trial. The rows are checked as a
    /// trial's own are and count towards the same limit for the run, but nothing here says whether the trial may have a
    /// catalog at all (an excluded one may not): it is checked without it when it arrives. All or nothing; sending rows again
    /// changes nothing. Returns how many rows were taken.
    pub fn ingest_catalog_with_secret(
        &self,
        job_id: &str,
        worker_id: &str,
        secret: Option<&str>,
        updates: &[CatalogUpdate],
    ) -> Result<u64> {
        self.authenticate_worker(worker_id, secret)?;
        let (run, job) = self.run_open_for(job_id, worker_id)?;
        apply_updates(self.catalog_for(&run, &job)?, updates)?;
        let batch = TrialBatch {
            catalog: updates.iter().map(row_record).collect(),
            trials: Vec::new(),
            kept_bytes_cap: self.cfg.kept_bytes_per_run,
            digest_bytes_cap: self.cfg.digest_bytes_per_run,
        };
        let trusted = self.worker_is_trusted(worker_id)?;
        let outcome = self.send_batch(job_id, worker_id, trusted, &batch)?;
        self.receipt(job_id, worker_id, outcome, 0)?;
        Ok(updates.len() as u64)
    }

    /// The job that `worker_id` holds and its run, when the run still takes rows.
    fn run_open_for(&self, job_id: &str, worker_id: &str) -> Result<(RunRecord, Job)> {
        let job = self.owned_running_job(job_id, worker_id)?;
        let run = self
            .store
            .get_run(&job.run_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("run {}", job.run_id)))?;
        if run.state.is_terminal() {
            return Err(invalid("the run is already finished"));
        }
        Ok((run, job))
    }

    /// Everything after authentication: the caller has already shown it is `worker_id`.
    fn ingest_authenticated(
        &self,
        job_id: &str,
        worker_id: &str,
        reports: &[TrialReport],
    ) -> Result<IngestReceipt> {
        if reports.len() > MAX_TRIALS_PER_BATCH {
            return Err(invalid(format!(
                "a batch may hold at most {MAX_TRIALS_PER_BATCH} trials"
            )));
        }
        let (run, job) = self.run_open_for(job_id, worker_id)?;
        let mut catalog = self.catalog_for(&run, &job)?;
        let rules = crate::sweep::row_rules(&job.payload_json);
        let (mut trials, mut rows) = (Vec::with_capacity(reports.len()), Vec::new());
        let mut refused_rows = 0;
        for r in reports {
            check_place(r, rules)?;
            match check_report(r, rules, &catalog) {
                Ok((checked, next)) => {
                    catalog = next.unwrap_or(catalog);
                    rows.extend(checked.rows);
                    trials.push(checked.trial);
                }
                Err(rule) => {
                    refused_rows += 1;
                    // Its new ids are taken when they are good by themselves. Later records name an id by its place in the
                    // catalog, so without them one bad record would cost the run every record that uses one.
                    if let Ok(next) = apply_updates(catalog.clone(), &r.catalog) {
                        catalog = next;
                        rows.extend(r.catalog.iter().map(row_record));
                    }
                    trials.push(refused(r, &rule));
                }
            }
        }
        // Stand-ins are built up front only when this batch could pass the run's digest allowance by what is known
        // now. Otherwise the store, which decides under the run's lock, asks for them (`NeedsStandIn`) and the batch is
        // sent once more with them.
        let incoming: u64 = trials.iter().map(|t| t.digest.len() as u64).sum();
        let used = self.store.run_digest_use(&run.id)?.bytes;
        let eager = used.saturating_add(incoming) > self.cfg.digest_bytes_per_run;
        let mut batch = TrialBatch {
            catalog: rows,
            trials: if eager {
                with_stand_ins(trials)
            } else {
                trials
            },
            kept_bytes_cap: self.cfg.kept_bytes_per_run,
            digest_bytes_cap: self.cfg.digest_bytes_per_run,
        };
        let trusted = self.worker_is_trusted(worker_id)?;
        let mut outcome = self.send_batch(job_id, worker_id, trusted, &batch)?;
        if outcome == IngestOutcome::NeedsStandIn {
            batch.trials = with_stand_ins(std::mem::take(&mut batch.trials));
            outcome = self.send_batch(job_id, worker_id, trusted, &batch)?;
        }
        self.receipt(job_id, worker_id, outcome, refused_rows)
    }

    /// What the worker is told of a batch the store has answered. A batch that was taken renews the job's lease.
    fn receipt(
        &self,
        job_id: &str,
        worker_id: &str,
        outcome: IngestOutcome,
        refused: u32,
    ) -> Result<IngestReceipt> {
        match outcome {
            IngestOutcome::Applied {
                inserted,
                duplicates,
            } => {
                self.heartbeat(job_id, worker_id)?;
                Ok(IngestReceipt {
                    inserted,
                    duplicates,
                    refused,
                })
            }
            IngestOutcome::NotLeased => Err(invalid("job is not leased by this worker")),
            IngestOutcome::RunNotOpen => Err(invalid("the run is already finished")),
            IngestOutcome::Rejected(why) => Err(invalid(why)),
            // Every trial offered its stand-in, so the store cannot ask again.
            IngestOutcome::NeedsStandIn => Err(ServiceError::Internal(
                "the store asked for digest stand-ins that were already offered".into(),
            )),
        }
    }

    fn send_batch(
        &self,
        job_id: &str,
        worker_id: &str,
        trusted: bool,
        batch: &TrialBatch,
    ) -> Result<IngestOutcome> {
        Ok(self.store.ingest_trials(
            job_id,
            worker_id,
            trusted,
            batch,
            hairspring_store::now_ms(),
        )?)
    }
}

/// Each trial with the stand-in the store keeps if its digest does not fit.
fn with_stand_ins(trials: Vec<NewTrial>) -> Vec<NewTrial> {
    trials
        .into_iter()
        .map(|t| NewTrial {
            // A refused row's digest is the excluded one already, and its reason must stay as it is.
            on_digest_cap: Some(Box::new(match is_refused_reason(&t.reason) {
                true => t.clone(),
                false => stand_in(&t),
            })),
            ..t
        })
        .collect()
}

/// A stored catalog row as a protocol row, or `None` if its kind is not one this build knows.
pub(crate) fn stored_row(r: &CatalogRowRecord) -> Option<CatalogRow> {
    Some(CatalogRow {
        id: r.prop_id.clone(),
        kind: hairspring_props::AssertKind::from_wire(&r.kind)?,
        msg: r.msg.clone(),
        loc: r.loc_file.as_ref().map(|file| hairspring_props::Loc {
            file: file.clone(),
            line: r.loc_line.unwrap_or(0),
            func: r.loc_func.clone(),
        }),
        decided: r.decided,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_props::AssertKind;

    fn report(seq: u64, rows: u32) -> TrialReport {
        TrialReport {
            seq,
            seed: seq,
            verdict: ReportedVerdict::Pass,
            reason: String::new(),
            exit_code: Some(0),
            signal: None,
            behaviour_hash: None,
            schedule_fp: None,
            syscalls: 0,
            work_ops: 0,
            elapsed_ms: 0,
            catalog: (0..rows)
                .map(|idx| CatalogUpdate {
                    idx,
                    row: CatalogRow {
                        id: format!("id{idx}"),
                        kind: AssertKind::Always,
                        msg: String::new(),
                        loc: None,
                        decided: seq > 0,
                    },
                })
                .collect(),
            digest: vec![1, 0, 0, 0],
            detail: None,
            output: None,
            kept_dropped: false,
        }
    }

    /// An id can have a row from a trial that did not decide it and one from a trial that did.
    #[test]
    fn a_batch_holds_no_more_catalog_rows_than_the_store_takes() {
        let half = MAX_CATALOG_ROWS as u32 / 2;
        let sizes = |rows: [u32; 3]| -> Vec<usize> {
            let reports: Vec<_> = (0..).zip(rows).map(|(i, r)| report(i, r)).collect();
            batches(&reports).iter().map(|b| b.len()).collect()
        };
        assert_eq!(sizes([half, half, 0]), [3]);
        assert_eq!(sizes([half, half + 1, 0]), [1, 2]);
        assert_eq!(sizes([half + 1, half, half]), [1, 2]);
    }
}
