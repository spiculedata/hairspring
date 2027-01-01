//! Experiments (experimental): one command run, or one file read out, in a copy of a stored trial's machine at a chosen moment.
//!
//! An experiment is never a result. It is no run, no trial and no failure, and its record is in a table that nothing else reads, so it
//! cannot reach a rate, a finding, a report or a bundle. Who asked for what is recorded before anything starts, and nothing starts
//! when that fails; how it ended is recorded before the answer is given to anybody. What a command printed and what a file held are
//! not stored.
use crate::turns::ExperimentTurn;
use crate::{sanitize, Result, Service, ServiceError};
use hairspring_core::environment::is_unsafe_display_char;
use hairspring_engine::ask::{Answer, Ask, End, What, MAX_FILE_BYTES, MAX_TIME_MS};
use hairspring_engine::backend::RunRequest;
use hairspring_engine::branch::PointAt;
use hairspring_engine::config::DHYVE_BACKEND_ID;
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::EngineError;
use hairspring_store::{now_ms, sha256_hex, ExperimentRecord, NewExperiment, RunFilter, RunState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const DEFAULT_TIME_MS: u32 = 5000;
pub const DEFAULT_OUTPUT_KIB: u32 = 64;
/// Records one list answers with at most.
pub const MAX_EXPERIMENTS_LISTED: u32 = 100;
const KIB: u32 = 1024;
const QUEUE_PAGE: u32 = 200;
const HOST_BUSY: &str = "a run of the dhyve backend is going on this server, or a cancelled one is still being ended, or one waits in the queue of its database, which other servers may share, and an experiment does not go beside one; try again when it has finished";
const REMOTE_TRIAL: &str = "the trial was run by a remote worker, and an experiment runs only on the machine of the server. Use `hairspring exec` or `hairspring copy` on the worker's machine";

/// What to do, and where. Either `command` or `copy` is given.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartExperiment {
    /// The trial, by its number in the run.
    pub trial: u64,
    pub at: PointAt,
    /// The program and its arguments. It goes through no shell.
    #[serde(default)]
    pub command: Option<Vec<String>>,
    /// The absolute path of a file in the guest.
    #[serde(default)]
    pub copy: Option<String>,
    /// In which service, by its name: needed for a target that starts several, and refused for any other.
    #[serde(default)]
    pub service: Option<String>,
    /// The limits of a command.
    #[serde(default)]
    pub time_ms: Option<u32>,
    #[serde(default)]
    pub output_kib: Option<u32>,
}

impl StartExperiment {
    fn ask(&self) -> std::result::Result<Ask, String> {
        let ask = match (&self.command, &self.copy) {
            (Some(command), None) => Ask {
                what: What::Run(command.clone()),
                service: self.service.clone(),
                time_ms: self.time_ms.unwrap_or(DEFAULT_TIME_MS),
                limit: self
                    .output_kib
                    .unwrap_or(DEFAULT_OUTPUT_KIB)
                    .saturating_mul(KIB),
            },
            (None, Some(_)) if self.time_ms.is_some() || self.output_kib.is_some() => {
                return Err("`time_ms` and `output_kib` are for a `command`".into())
            }
            (None, Some(path)) => Ask {
                what: What::Copy(path.clone()),
                service: self.service.clone(),
                time_ms: MAX_TIME_MS,
                limit: MAX_FILE_BYTES,
            },
            _ => return Err("give either `command` or `copy`".into()),
        };
        ask.check()?;
        Ok(ask)
    }
}

/// An experiment that is recorded and may now be run. While there is one, no run of the dhyve backend starts here.
pub struct BegunExperiment {
    pub record: ExperimentView,
    request: RunRequest,
    _turn: ExperimentTurn,
}

/// The record of an experiment, as it is shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExperimentView {
    pub id: String,
    pub run_id: String,
    pub trial: u64,
    /// Who asked, as the server's log names a caller.
    pub who: String,
    pub request: Value,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// How it ended. Absent while it runs, and when the server was stopped first.
    pub end: Option<Value>,
}

impl From<ExperimentRecord> for ExperimentView {
    fn from(r: ExperimentRecord) -> ExperimentView {
        let parsed = |text: &str| serde_json::from_str(text).unwrap_or(Value::Null);
        ExperimentView {
            request: parsed(&r.request_json),
            end: r.end_json.as_deref().map(parsed),
            id: r.id,
            run_id: r.run_id,
            trial: r.trial,
            who: r.who,
            started_at: r.started_at,
            finished_at: r.finished_at,
        }
    }
}

/// An answer, with the branches between the save and the point that was reached.
pub type Answered = std::result::Result<(u64, Answer), String>;

impl Service {
    /// Checks the request and records it. Nothing has run when it returns, and nothing may run when it fails.
    pub fn begin_experiment(
        &self,
        engine: &Engine,
        run_id: &str,
        start: &StartExperiment,
        who: &str,
    ) -> Result<BegunExperiment> {
        let ask = start.ask().map_err(ServiceError::InvalidRequest)?;
        let (parent, trial, branch) =
            self.point_ask_request(engine, run_id, start.trial, &start.at, ask.clone())?;
        // Only a remote worker has a secret. The record of one that is long gone is gone too: then the check that the repeated trial
        // is the stored one decides.
        if self.store.worker_secret_hash(&trial.worker_id)?.is_some() {
            return Err(ServiceError::InvalidRequest(REMOTE_TRIAL.into()));
        }
        // The turn first: a run that is queued after the look at the queue then waits.
        let turn = self.turns.experiment();
        let turn = match turn {
            Some(turn) if !self.dhyve_run_is_queued()? => turn,
            _ => return Err(ServiceError::Busy(HOST_BUSY.into())),
        };
        let new = NewExperiment {
            run_id: parent.id,
            trial: trial.seq,
            who: who.to_owned(),
            request_json: described(&start.at, &ask).to_string(),
        };
        let record = self.store.begin_experiment(&new, now_ms())?;
        Ok(BegunExperiment {
            record: record.into(),
            request: RunRequest::new(parent.target, 0).with_branch(branch),
            _turn: turn,
        })
    }

    fn dhyve_run_is_queued(&self) -> Result<bool> {
        let queued = RunFilter {
            state: Some(RunState::Queued),
            ..RunFilter::default()
        };
        let mut seen = 0;
        loop {
            let page = self.store.list_runs_page(&queued, seen, QUEUE_PAGE)?;
            if page.iter().any(|r| r.backend == DHYVE_BACKEND_ID) {
                return Ok(true);
            }
            if page.len() < QUEUE_PAGE as usize {
                return Ok(false);
            }
            seen += u64::from(QUEUE_PAGE);
        }
    }

    /// Runs a recorded experiment and records how it ended. The answer is given only when that was recorded.
    pub fn run_experiment(
        &self,
        engine: &Engine,
        begun: &BegunExperiment,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Answered> {
        let answered = read_outcome(engine.run(&begun.request, &mut |_| go_on()))
            .map_err(|why| sanitize::public_text(&why));
        let end = describe_end(&answered).to_string();
        if !self
            .store
            .end_experiment(&begun.record.id, &end, now_ms())?
        {
            return Err(ServiceError::Internal(format!(
                "the end of experiment {} could not be recorded",
                begun.record.id
            )));
        }
        Ok(answered)
    }

    pub fn experiment(&self, id: &str) -> Result<Option<ExperimentView>> {
        Ok(self.store.get_experiment(id)?.map(Into::into))
    }

    /// The experiments made with a run, newest first, at most [`MAX_EXPERIMENTS_LISTED`]. They stay when the run is removed.
    pub fn experiments_of(&self, run_id: &str) -> Result<Vec<ExperimentView>> {
        let records = self
            .store
            .list_experiments(run_id, MAX_EXPERIMENTS_LISTED)?;
        Ok(records.into_iter().map(Into::into).collect())
    }
}

/// What is asked for, for a record.
pub fn described(at: &PointAt, ask: &Ask) -> Value {
    let mut v = json!({"at": at, "time_ms": ask.time_ms, "limit": ask.limit});
    match &ask.what {
        What::Run(command) => v["command"] = json!(command),
        What::Copy(path) => v["copy"] = json!(path),
    }
    if let Some(service) = &ask.service {
        v["service"] = json!(service);
    }
    v
}

/// The answer in what a backend gave, or why there is none.
pub fn read_outcome(outcome: std::result::Result<RunOutcome, EngineError>) -> Answered {
    let outcome = outcome.map_err(|e| e.to_string())?;
    if let Some(why) = outcome.error.filter(|_| outcome.status == RunStatus::Error) {
        return Err(why);
    }
    let point = outcome.saved_point.ok_or("the backend gave no answer")?;
    let branches = point
        .branch
        .and_then(|b| b.steps.last().map(|s| s.branches))
        .unwrap_or(0);
    Ok((branches, point.answer.ok_or("the backend gave no answer")?))
}

/// How a use ended, for a record. What a command printed is not in it.
pub fn describe_end(answered: &Answered) -> Value {
    match answered {
        Err(why) => json!({"error": why}),
        Ok((branches, answer)) => match &answer.end {
            End::NotDone { step, errno } => {
                json!({"branches": branches, "not_done": step, "errno": errno, "why": why_not(step, *errno)})
            }
            End::Done {
                code,
                signal,
                bytes,
                cut,
                late,
            } => json!({
                "branches": branches,
                "code": code,
                "signal": signal,
                "bytes": bytes,
                "cut": cut,
                "late": late,
                "file_sha256": (!answer.file.is_empty()).then(|| sha256_hex(&answer.file)),
            }),
        },
    }
}

/// In words, because the numbers are Linux's and this host's can be others.
pub fn why_not(step: &str, errno: u32) -> String {
    match (step, errno) {
        ("exec", 2) => "there is no such program in the guest (a name without a slash is looked for in the PATH of the target's program, and nothing goes through a shell)".into(),
        ("exec", 13) => "the program in the guest may not be run: it is not executable".into(),
        ("open", 2) => "there is no such file in the guest at that moment".into(),
        ("open", 40) => "the path leads through too many links, or out of the program's file system".into(),
        ("type", 40) => "that is a link: name the file it points to".into(),
        ("type", 21) => "that is a folder: one file is read at a time".into(),
        ("type", _) => "that is not a regular file".into(),
        ("size", _) => format!("the file is larger than {MAX_FILE_BYTES} bytes"),
        ("gone", _) => "the service is not running at that moment: it has ended, or it is not started".into(),
        ("held", _) => "a fault has paused the service at that moment, and a command in it would stand still too: take another moment or another service. Its files can be copied".into(),
        ("enter", _) => format!("the service could not be entered at that moment, so nothing was run or read there (Linux error {errno})"),
        ("time", _) => "the file could not be read in time".into(),
        _ => format!("the guest could not do it: step `{step}`, Linux error {errno}"),
    }
}

/// A line of the guest's, fit to show: a tab is a space, and any other character that could change the display is `?`.
pub fn printable(text: &[u8]) -> String {
    String::from_utf8_lossy(text)
        .chars()
        .map(|c| match c {
            '\t' => ' ',
            c if is_unsafe_display_char(c) => '?',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(body: Value) -> std::result::Result<Ask, String> {
        serde_json::from_value::<StartExperiment>(body)
            .map_err(|e| e.to_string())?
            .ask()
    }

    #[test]
    fn one_thing_is_asked_for_within_the_limits() {
        let at = json!({"branches": 5});
        let run = ask(json!({"trial": 0, "at": at, "command": ["ls"]})).unwrap();
        assert_eq!((run.time_ms, run.limit), (5000, 65536));
        let copy = ask(json!({"trial": 0, "at": at, "copy": "/a"})).unwrap();
        assert_eq!((copy.time_ms, copy.limit), (MAX_TIME_MS, MAX_FILE_BYTES));
        assert_eq!(copy.service, None);
        let point: PointAt = serde_json::from_value(at.clone()).unwrap();
        assert!(described(&point, &copy).get("service").is_none());
        let named = ask(json!({"trial": 0, "at": at, "copy": "/a", "service": "db"})).unwrap();
        assert_eq!(described(&point, &named)["service"], "db");
        for (body, part) in [
            (json!({"trial": 0, "at": at}), "either"),
            (
                json!({"trial": 0, "at": at, "command": ["ls"], "copy": "/a"}),
                "either",
            ),
            (
                json!({"trial": 0, "at": at, "command": []}),
                "which command",
            ),
            (json!({"trial": 0, "at": at, "copy": "a"}), "absolute"),
            (
                json!({"trial": 0, "at": at, "copy": "/a", "time_ms": 1}),
                "for a `command`",
            ),
            (
                json!({"trial": 0, "at": at, "command": ["ls"], "time_ms": 10001}),
                "time limit",
            ),
            (
                json!({"trial": 0, "at": at, "command": ["ls"], "output_kib": 257}),
                "size limit",
            ),
            (
                json!({"trial": 0, "at": at, "command": ["ls"], "output_kib": u32::MAX}),
                "size limit",
            ),
            (
                json!({"trial": 0, "at": at, "command": ["ls"], "user": 0}),
                "unknown field",
            ),
        ] {
            let why = ask(body).unwrap_err();
            assert!(why.contains(part), "{why}");
        }
    }

    #[test]
    fn a_line_cannot_change_what_shows_it() {
        let line = "a\tb \x1b]0;t\x07 \u{202e}x \u{e9}".as_bytes();
        assert_eq!(printable(line), "a b ?]0;t? ?x \u{e9}");
        assert_eq!(printable(b"\xff|  two"), "\u{fffd}|  two");
    }
}
