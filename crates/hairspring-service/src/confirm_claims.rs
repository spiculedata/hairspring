//! What a run's stored confirmation checks say about its failing seeds, for the claim gate and the claim wording.
//!
//! A failure belongs to a seed through its bundle (the scheduling seed it recorded). Its checks give a state (from the trusted runners' confirmations, one confirmation at a time), and the
//! claim ladder sees only that state: nothing is "reproduced" unless the checks derive confirmed or verified.
use crate::confirm_view::derive_for_claim;
use crate::{Result, Service};
use hairspring_core::bundle::Bundle;
use hairspring_engine::confirm::FindingStatus;
use hairspring_store::FailureRecord;
use std::collections::BTreeMap;

/// A failing seed's stored checks, reduced to what a claim needs.
pub(crate) struct CheckedFailure {
    pub status: FindingStatus,
    /// The checks ran in the environment the bundle recorded, and it still matched.
    pub pinned: bool,
    /// Who ran the confirmation the state comes from, and whether that runner was trusted when it reported.
    pub runner: String,
    pub runner_trusted: bool,
}

/// The scheduling seed a bundle records, read as a replay reads it.
pub(crate) fn seed_of(bundle: &Bundle) -> u64 {
    bundle
        .params
        .get("sched_seed")
        .and_then(|s| s.parse().ok())
        .unwrap_or(bundle.seed)
}

impl Service {
    /// The seed of a stored failure, as its bundle has it; none when the bundle is gone or cannot be read.
    pub(crate) fn seed_of_failure(&self, failure: &FailureRecord) -> Result<Option<String>> {
        let text = self.get_bundle(&failure.bundle_hash)?;
        Ok(text
            .and_then(|t| Bundle::decode(&t).ok())
            .map(|b| seed_of(&b).to_string()))
    }

    /// The id of the run's stored failure whose bundle runs `seed`. One whose bundle cannot be read matches no seed.
    pub(crate) fn failure_at(&self, run_id: &str, seed: u64) -> Result<Option<String>> {
        for failure in self.store.list_failures(run_id)? {
            let Some(text) = self.get_bundle(&failure.bundle_hash)? else {
                continue;
            };
            if Bundle::decode(&text).is_ok_and(|b| seed_of(&b) == seed) {
                return Ok(Some(failure.id));
            }
        }
        Ok(None)
    }

    /// The run's failures that have stored checks, by seed. A failure whose bundle cannot be read has no seed to be
    /// matched to and is left out, which leaves its seed unconfirmed.
    pub(crate) fn checked_failures(&self, run_id: &str) -> Result<BTreeMap<u64, CheckedFailure>> {
        let mut out = BTreeMap::new();
        for failure in self.store.list_failures(run_id)? {
            let records = self.store.list_failure_checks(&failure.id)?;
            if records.is_empty() {
                continue;
            }
            let Some(text) = self.get_bundle(&failure.bundle_hash)? else {
                continue;
            };
            let Ok(bundle) = Bundle::decode(&text) else {
                continue;
            };
            let derived = derive_for_claim(&records)?;
            out.insert(
                seed_of(&bundle),
                CheckedFailure {
                    status: derived.status,
                    pinned: derived.pinned,
                    runner: derived.runner,
                    runner_trusted: derived.runner_trusted,
                },
            );
        }
        Ok(out)
    }
}
