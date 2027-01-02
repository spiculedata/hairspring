//! Hairspring engine: ties the core algorithms to named targets, configuration,
//! pluggable backends and reports. Everything above this crate (CLI, server,
//! MCP) talks to [`engine::Engine`].
pub mod ask;
pub mod backend;
pub mod backend_info;
pub mod branch;
pub mod claim_standing;
pub mod config;
pub mod confirm;
pub mod coverage;
pub mod crash_checks;
pub mod crash_text;
pub mod demos;
pub mod engine;
pub mod erased;
pub mod fault_config;
pub mod format;
mod format_props;
mod format_rate;
mod format_sweep;
pub mod guest_env;
pub mod head_tail;
pub mod hermit_args;
pub mod in_order;
pub mod judged;
pub mod kept_capture;
pub mod kept_faults;
pub mod kept_order;
pub mod kept_output;
pub mod mode;
pub mod no_answer;
pub mod output_record;
pub mod probe;
pub mod report;
pub mod scheduler;
pub mod sim_backend;
pub mod sim_check;
mod sim_rounds;
mod sim_sweep;
pub mod sweep;
pub mod triage;
pub mod trial_log;
pub mod verdict;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    UnknownTarget(String),
    BackendUnavailable(String),
    /// The backend a target names is not usable: it is not registered, two backends claim its id, or it cannot run
    /// the target's kind. The text uses fixed words and never repeats text from a file.
    BackendChoice(String),
    InvalidBundle(String),
    Replay(String),
    Backend(String),
    /// Replay was refused because the host differs from the one the bundle was recorded on in a way that makes the
    /// recorded schedule unreliable. The caller can retry with `ReplayOptions::allow_environment_change`.
    EnvironmentMismatch(String),
    /// The caller asked for something the engine will not do (for example more reruns than the limit). Safe to show.
    InvalidRequest(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::UnknownTarget(t) => write!(f, "unknown target `{t}`"),
            EngineError::BackendUnavailable(k) => {
                write!(f, "no backend available for target kind `{k}`")
            }
            EngineError::BackendChoice(m) => write!(f, "backend choice refused: {m}"),
            EngineError::InvalidBundle(m) => write!(f, "invalid bundle: {m}"),
            EngineError::Replay(m) => write!(f, "replay failed: {m}"),
            EngineError::Backend(m) => write!(f, "backend error: {m}"),
            EngineError::EnvironmentMismatch(m) => write!(f, "environment mismatch: {m}"),
            EngineError::InvalidRequest(m) => write!(f, "invalid request: {m}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<hairspring_core::bundle::BundleError> for EngineError {
    fn from(e: hairspring_core::bundle::BundleError) -> Self {
        EngineError::InvalidBundle(e.to_string())
    }
}
