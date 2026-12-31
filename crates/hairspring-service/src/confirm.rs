//! Confirming a failure: the pipeline run on the engine, every check stored, and the failure's standing read back from
//! the stored checks alone.
//!
//! The pipeline runs where the engine is (the CLI's own process, or the server's embedded engine), so its runner is this
//! process and is trusted as the process's own workers are. A remote worker's report would come through
//! [`Service::record_confirmation`] with its own trust flag, after the same validation.
use crate::confirm_sanitize;
use crate::confirm_view::{deciding, failure_checks, summary, FailureChecks, FindingSummary};
use crate::{Result, Service, ServiceError, MAX_BUNDLE_BYTES, MAX_REPLAY_STEPS};
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::Progress;
use hairspring_engine::config::TargetKind;
use hairspring_engine::confirm::{CheckResult, ConfirmRequest};
use hairspring_engine::engine::Engine;
use hairspring_store::{
    now_ms, CheckRecord, ConfirmationOutcome, NewCheck, NewConfirmation, StoreError,
    MAX_CHECK_TAG_BYTES,
};

const NO_TARGET_REFUSAL: &str =
    "this server has no configuration for the failure's target, so it cannot confirm it";
const NOT_A_PROGRAM_REFUSAL: &str =
    "only a failure of a process or compose target can be confirmed, and this one is neither";
const BUNDLE_TARGET_REFUSAL: &str =
    "the failure's bundle is for a different target, so it cannot be confirmed";
const BUNDLE_UNREADABLE_REFUSAL: &str =
    "the failure's bundle cannot be read, so it cannot be confirmed";
const FAILURE_ID_PREFIX: &str = "fail_";
const FAILURE_ID_HEX: usize = 16;

/// What storing a confirmation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationReceipt {
    pub confirmation_id: String,
    pub outcome: ConfirmationOutcome,
}

fn well_formed_failure_id(id: &str) -> bool {
    id.strip_prefix(FAILURE_ID_PREFIX).is_some_and(|hex| {
        hex.len() == FAILURE_ID_HEX && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn checked_failure_id(id: &str) -> Result<()> {
    if well_formed_failure_id(id) {
        Ok(())
    } else {
        Err(ServiceError::InvalidRequest(
            "the failure id is not valid".to_string(),
        ))
    }
}

/// Refuses bundle text that cannot be read, or that is for a target other than `failure_target`. The refusals are fixed
/// words that repeat neither target.
fn require_own_target(failure_target: &str, bundle_text: &str) -> Result<()> {
    let bundle = Bundle::decode(bundle_text)
        .map_err(|_| ServiceError::InvalidRequest(BUNDLE_UNREADABLE_REFUSAL.to_string()))?;
    if bundle.target != failure_target {
        return Err(ServiceError::InvalidRequest(
            BUNDLE_TARGET_REFUSAL.to_string(),
        ));
    }
    Ok(())
}

fn json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| ServiceError::Internal(e.to_string()))
}

fn new_check(check: &CheckResult) -> Result<NewCheck> {
    Ok(NewCheck {
        kind: check.kind.as_str().to_owned(),
        status: check.status.as_str().to_owned(),
        passed: check.counts.passed,
        failed: check.counts.failed,
        inconclusive: check.counts.inconclusive,
        command: check.command.clone(),
        detail_json: json(&check.detail)?,
        artefacts_json: json(&check.artefacts)?,
        environment_json: json(&check.environment)?,
        started_at: check.started_at_ms,
        finished_at: check.finished_at_ms,
    })
}

/// `text` cut to at most `max` bytes, on a character boundary.
fn cut_bytes(text: &str, max: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf8();
            used <= max
        })
        .collect()
}

fn store_error(e: StoreError, failure_id: &str) -> ServiceError {
    match e {
        StoreError::NotFound(_) => ServiceError::NotFound(format!("failure {failure_id}")),
        StoreError::LimitExceeded { what, limit } => {
            ServiceError::InvalidRequest(format!("{what} is over the limit of {limit}"))
        }
        other => ServiceError::Store(other),
    }
}

impl Service {
    /// Replays and reruns the failure `failure_id` with `req`, stores every check, and returns where the failure now
    /// stands. `progress` is told after each run; returning `false` stops the confirmation, and what did not run is
    /// stored as skipped. Nothing is stored for a request the engine refuses.
    pub fn confirm_failure(
        &self,
        engine: &Engine,
        failure_id: &str,
        req: &ConfirmRequest,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<FailureChecks> {
        checked_failure_id(failure_id)?;
        let record = self
            .store
            .get_failure(failure_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("failure {failure_id}")))?;
        // A bundle that is not stored is not "internal": say so in the fixed words the server uses for it.
        let bundle = self
            .get_bundle(&record.bundle_hash)?
            .ok_or_else(|| ServiceError::InvalidRequest(BUNDLE_UNREADABLE_REFUSAL.to_string()))?;
        // Every way to confirm a stored failure comes through here, so this is where the bundle must be shown to be
        // for the failure's own target: the engine reruns the bundle's target, and the result is stored against the
        // failure. Data stored before the server checked this on ingest can hold a mismatch.
        require_own_target(&record.target, &bundle)?;
        let checks = self.confirm_bundle(engine, &bundle, req, progress)?;
        self.record_confirmation(failure_id, &Service::local_worker_id(), true, &checks)?;
        self.failure_checks(failure_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("failure {failure_id}")))
    }

    /// Whether a failure with this id is stored. A malformed id is a refusal, as everywhere else.
    pub fn failure_exists(&self, failure_id: &str) -> Result<bool> {
        checked_failure_id(failure_id)?;
        Ok(self.store.get_failure(failure_id)?.is_some())
    }

    /// Whether this engine could confirm the stored failure `failure_id`: the id is well formed, the failure exists and
    /// its target is a configured `process` or `compose` target. Nothing runs. The refusals are fixed words that do not repeat the
    /// target's name, so a caller can be answered with them as they are.
    pub fn check_confirmable(&self, engine: &Engine, failure_id: &str) -> Result<()> {
        checked_failure_id(failure_id)?;
        let failure = self
            .store
            .get_failure(failure_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("failure {failure_id}")))?;
        let Some(spec) = engine.config().targets.get(&failure.target) else {
            return Err(ServiceError::InvalidRequest(NO_TARGET_REFUSAL.to_string()));
        };
        if !matches!(
            spec.kind,
            TargetKind::Process { .. } | TargetKind::Compose { .. }
        ) {
            return Err(ServiceError::InvalidRequest(
                NOT_A_PROGRAM_REFUSAL.to_string(),
            ));
        }
        // `confirm_failure` reruns the bundle's own target, not the failure's, so the two must be the same one: a
        // failure stored under a passing target with another target's bundle would have its checks recorded against
        // a target they never ran. The bundle text is stored data, so it is read, not trusted.
        let text = self
            .get_bundle(&failure.bundle_hash)?
            .ok_or_else(|| ServiceError::InvalidRequest(BUNDLE_UNREADABLE_REFUSAL.to_string()))?;
        require_own_target(&failure.target, &text)
    }

    /// Runs the pipeline on bundle text without storing anything: for a bundle that is not a stored failure.
    pub fn confirm_bundle(
        &self,
        engine: &Engine,
        text: &str,
        req: &ConfirmRequest,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<Vec<CheckResult>> {
        if text.len() > MAX_BUNDLE_BYTES {
            return Err(ServiceError::InvalidRequest(format!(
                "bundle exceeds {MAX_BUNDLE_BYTES} bytes"
            )));
        }
        let bundle =
            Bundle::decode(text).map_err(|e| ServiceError::InvalidRequest(e.to_string()))?;
        if bundle.path.len() > MAX_REPLAY_STEPS {
            return Err(ServiceError::InvalidRequest(format!(
                "bundle has {} steps; the limit is {MAX_REPLAY_STEPS} steps",
                bundle.path.len()
            )));
        }
        Ok(engine.confirm(&bundle, req, progress)?)
    }

    /// Validates the checks a runner reports and stores them as one confirmation of `failure_id`. `runner` is an
    /// opaque label, stored and never served; `runner_trusted` is a snapshot of whether it was trusted when it reported.
    /// The confirmation's id comes from its content, so the same report sent again (a retry) is a `Duplicate` and
    /// stores nothing twice.
    pub fn record_confirmation(
        &self,
        failure_id: &str,
        runner: &str,
        runner_trusted: bool,
        reported: &[CheckResult],
    ) -> Result<ConfirmationReceipt> {
        checked_failure_id(failure_id)?;
        let clean = confirm_sanitize::checks(reported)?;
        let checks = clean.iter().map(new_check).collect::<Result<Vec<_>>>()?;
        let runner = cut_bytes(runner, MAX_CHECK_TAG_BYTES);
        if runner.is_empty() {
            return Err(ServiceError::InvalidRequest(
                "the runner label must not be empty".to_string(),
            ));
        }
        let confirmation_id =
            NewConfirmation::content_id(failure_id, &runner, runner_trusted, &checks);
        let new = NewConfirmation {
            id: confirmation_id.clone(),
            failure_id: failure_id.to_owned(),
            runner,
            runner_trusted,
            checks,
        };
        let held = self.store.list_failure_checks(failure_id)?;
        let outcome = self
            .store
            .add_confirmation_keeping(&new, &deciding(&held), now_ms())
            .map_err(|e| store_error(e, failure_id))?;
        Ok(ConfirmationReceipt {
            confirmation_id,
            outcome,
        })
    }

    /// The stored checks of a failure and where they leave it, or `None` for a failure that does not exist.
    pub fn failure_checks(&self, failure_id: &str) -> Result<Option<FailureChecks>> {
        checked_failure_id(failure_id)?;
        if self.store.get_failure(failure_id)?.is_none() {
            return Ok(None);
        }
        let records = self.store.list_failure_checks(failure_id)?;
        failure_checks(failure_id, &records).map(Some)
    }

    /// A failure's standing in one line.
    pub(crate) fn finding_summary(&self, failure_id: &str) -> Result<FindingSummary> {
        let records: Vec<CheckRecord> = self.store.list_failure_checks(failure_id)?;
        summary(&records)
    }
}
