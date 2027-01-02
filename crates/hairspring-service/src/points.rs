//! Running other seeds from a chosen moment of a stored trial (experimental, for targets with `branch_points`).
//!
//! A branch is a run of its own, linked to the trial it starts from through the trial-tree tables. Nothing of the run it
//! starts from changes: its rows, its result and its input id stay as they were stored. The worker repeats the trial up to
//! the point and checks it before it runs any seed of the branch, and says so in a receipt; a result without a receipt that
//! answers the request is stored as an error ([`gate`]), so a worker that does not know branches cannot pass plain seeds
//! off as a branch.
use crate::types::{JobPayload, StartRun};
use crate::{sanitize, Apart, Result, Service, ServiceError, MAX_EVENTS};
use hairspring_core::point::{saved_point_hash, saved_run_identity, SavedStep, SAVED_RUN_SCHEME};
use hairspring_engine::ask::Ask;
use hairspring_engine::branch::{
    BranchRequest, BranchStep, PointAt, SavedPoint, MAX_BRANCH_LEVELS, MAX_BRANCH_RUNS,
};
use hairspring_engine::config::{Budget, TargetKind};
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;
use hairspring_store::{
    now_ms, random_seed, sha256_hex, BranchOutcome, BranchRecord, CutKind, IdentityOutcome,
    NewBranch, NewNode, NewTree, NodeOrigin, NodeOutcome, NodeRecord, Operator, RunIdentity,
    RunRecord, RunState, SeedSource, TreeOutcome, TreeRejection, TrialRecord, TrialVerdict,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::hash_map::{Entry, HashMap};

/// Branches one list answers with when the caller does not say, and at most.
pub const DEFAULT_BRANCHES_LISTED: u32 = 100;
pub const MAX_BRANCHES_LISTED: u32 = 200;
const NO_POINT: &str = "the run did not record its input and the save its trials started from, so nothing can be branched from it. Run it again";
const CANCELLED: &str = "the run was cancelled, so it stored nothing of the save its trials started from, and nothing can be branched from it. Run it again";

/// A branch to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartBranch {
    /// The trial to start from, by its number in the run.
    pub trial: u64,
    pub at: PointAt,
    /// How many seeds to run from the point.
    pub seeds: u64,
    /// The first of them, as a decimal string (a seed can exceed 2^53); random when absent.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "maybe_seed")]
    pub first_seed: Option<u64>,
    /// The limit on the branch run's wall-clock time; the target's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_secs: Option<u64>,
}

/// A seed as a decimal string, or as a number that JSON holds exactly.
mod maybe_seed {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Seed {
        Text(String),
        Number(u64),
    }

    pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(n) => s.serialize_str(&n.to_string()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        match Option::<Seed>::deserialize(d)? {
            None => Ok(None),
            Some(Seed::Number(n)) if n <= 1 << 53 => Ok(Some(n)),
            Some(Seed::Text(t)) if t.bytes().all(|b| b.is_ascii_digit()) => {
                t.parse().map(Some).map_err(|_| D::Error::custom(BAD_SEED))
            }
            Some(_) => Err(D::Error::custom(BAD_SEED)),
        }
    }

    const BAD_SEED: &str = "a seed is a whole number from 0 to 18446744073709551615, as a string";
}

/// One branch of a run, as it is listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BranchView {
    /// The branch's own run.
    pub run_id: String,
    pub state: String,
    /// The run and the trial it starts from.
    pub from_run: String,
    pub trial: u64,
    pub trial_seed: String,
    /// 1 for a branch of an ordinary run, 2 for a branch of a branch.
    pub level: usize,
    /// The point as it was asked for.
    pub at: PointAt,
    /// The point in branches after the save the trial started from. For a point named by an output line it is known once
    /// the trial was repeated.
    pub branches: Option<u64>,
    /// The output line right before the point, as the worker saw it. Text from the program under test.
    pub line: Option<String>,
    /// The hash of the input, the seeds and the counts that lead to the point: equal for the same point in any run.
    pub point: Option<String>,
    /// Whether the worker repeated the trial and found the stored result, output, branch count, registers and
    /// memory again; absent while the run has no result, and when it was cancelled.
    pub checked: Option<bool>,
    pub first_seed: String,
    pub seeds: u64,
    pub trials: u64,
    /// Seeds that broke a property. Only of a checked branch: another's seeds are not used as a result.
    pub violations: Option<u64>,
    pub error: Option<String>,
    pub created_at: i64,
}

/// What a run says about points and branches.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunPoints {
    /// Whether a branch can be started from the run's trials here.
    pub available: bool,
    /// Why not, in one sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// The id of the input the run executed with, whole when the run stated it whole.
    pub input_id: Option<String>,
    /// The branch count, from power-on, of the save the run's trials started from.
    pub save_count: Option<u64>,
    /// Set when the run is a branch itself.
    pub branch_of: Option<BranchView>,
    /// The branches that start from this run's trials, newest first.
    pub branches: Vec<BranchView>,
    /// How many there are in all.
    pub branch_count: u64,
}

/// A run's place among trees.
struct Origin {
    tree_id: String,
    request: BranchRequest,
    record: BranchRecord,
    source: NodeRecord,
}

fn invalid(text: impl Into<String>) -> ServiceError {
    ServiceError::InvalidRequest(text.into())
}

pub(crate) fn saved_point_in(finished: &Value) -> Option<SavedPoint> {
    serde_json::from_value(finished.get("saved_point")?.clone()).ok()
}

/// A random first seed whose range does not hold the trial's own seed: one that would is moved past it.
fn first_seed_beside(random: u64, own: u64, seeds: u64) -> u64 {
    match own.wrapping_sub(random) < seeds {
        true => own.wrapping_add(1),
        false => random,
    }
}

fn verdict(v: TrialVerdict) -> ReportedVerdict {
    match v {
        TrialVerdict::Pass => ReportedVerdict::Pass,
        TrialVerdict::Violation => ReportedVerdict::Violation,
        TrialVerdict::Inconclusive => ReportedVerdict::Inconclusive,
        TrialVerdict::Cut => ReportedVerdict::Cut,
        TrialVerdict::Unusable => ReportedVerdict::Unusable,
        TrialVerdict::Infra => ReportedVerdict::Infra,
    }
}

fn step_of(trial: &TrialRecord, at: PointAt) -> BranchStep {
    BranchStep {
        seed: trial.seed,
        at,
        verdict: verdict(trial.verdict),
        reason: trial.reason.clone(),
        behaviour: trial.behaviour_hash.clone(),
    }
}

fn rejected(why: &TreeRejection) -> ServiceError {
    match why {
        TreeRejection::BranchCap => invalid(format!(
            "this run and its branches already have {MAX_BRANCH_RUNS} branch runs"
        )),
        TreeRejection::IdentityMismatch | TreeRejection::Conflict => {
            invalid("the stored record of this run's input is a different one, so nothing can be branched from it")
        }
        other => ServiceError::Internal(format!("the branch could not be linked: {other:?}")),
    }
}

/// The result to store for the job of a branch: an outcome that is not an error must carry the receipt of `request`. For
/// any other job a receipt is not kept.
pub(crate) fn gate(request: Option<&BranchRequest>, outcome: RunOutcome) -> RunOutcome {
    let Some(request) = request else {
        return RunOutcome {
            saved_point: outcome
                .saved_point
                .map(|p| SavedPoint { branch: None, ..p }),
            ..outcome
        };
    };
    let answered = outcome
        .saved_point
        .as_ref()
        .is_some_and(|p| p.answers(request));
    if answered || outcome.status == RunStatus::Error {
        return outcome;
    }
    RunOutcome {
        trials: outcome.trials,
        steps_executed: outcome.steps_executed,
        trials_reported: outcome.trials_reported,
        ..RunOutcome::error(
            "the worker did not say that it repeated and checked the trial this branch starts from, so its result is not used; a worker of this version is needed",
        )
    }
}

impl Service {
    /// The payload of the run's `finished` event; null without one.
    pub(crate) fn finished_event(&self, run_id: &str) -> Result<Value> {
        let text = self.store.last_event_payload(run_id, "finished")?;
        Ok(text
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default())
    }

    /// What the run said of the save its trials started from, when it finished.
    pub(crate) fn stored_saved_point(&self, run_id: &str) -> Result<Option<SavedPoint>> {
        Ok(saved_point_in(&self.finished_event(run_id)?))
    }

    /// The input id a run stated while it was going. A backend states it at its start, so only the first events are read.
    pub(crate) fn stated_input_id(&self, run_id: &str) -> Result<Option<String>> {
        let events = self.store.list_events(run_id, 0, MAX_EVENTS)?;
        Ok(events
            .iter()
            .filter(|e| e.kind == "progress")
            .find_map(|e| {
                let value: Value = serde_json::from_str(&e.payload_json).ok()?;
                sanitize::input_id(value["input_id"].as_str()?).map(str::to_string)
            }))
    }

    fn origin_of(&self, run: &RunRecord) -> Result<Option<Origin>> {
        let Some(record) = self.store.get_tree_branch(&run.id)? else {
            return Ok(None);
        };
        let request = serde_json::from_str::<JobPayload>(&run.config_json)
            .ok()
            .and_then(|p| p.branch);
        let source = self
            .store
            .get_tree_node(&record.tree_id, record.source_node)?;
        // A branch run of another kind (or one whose record is damaged) is not one of these.
        Ok(match (request, source) {
            (Some(request), Some(source)) => Some(Origin {
                tree_id: record.tree_id.clone(),
                request,
                record,
                source,
            }),
            _ => None,
        })
    }

    /// Starts a run of `req.seeds` seeds from a point of a stored trial. `created_by` is the caller's token prefix or a
    /// name of the program that asks.
    pub fn start_branch(
        &self,
        engine: &Engine,
        run_id: &str,
        req: &StartBranch,
        created_by: &str,
    ) -> Result<RunRecord> {
        let parent = self
            .store
            .get_run(run_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("run {run_id}")))?;
        let origin = self.origin_of(&parent)?;
        if let Some(why) = self.no_branches_because(engine, &parent, origin.as_ref()) {
            return Err(invalid(why));
        }
        let trial = self
            .store
            .get_trial(&parent.id, req.trial)?
            .ok_or_else(|| ServiceError::NotFound(format!("trial {}", req.trial)))?;
        let request = self.branch_request(&parent, origin.as_ref(), &trial, &req.at)?;
        let given = req.first_seed;
        let first_seed =
            given.unwrap_or_else(|| first_seed_beside(random_seed(), trial.seed, req.seeds));
        request.check(first_seed, req.seeds).map_err(invalid)?;
        self.can_link(&parent, origin.as_ref(), &request)?;
        let spec_budget = engine
            .config()
            .targets
            .get(&parent.target)
            .map_or_else(Budget::default, |t| t.budget);
        let start = StartRun {
            target: parent.target.clone(),
            seed: Some(first_seed),
            budget: Some(Budget {
                max_trials: req.seeds,
                wall_secs: req.wall_secs.unwrap_or(spec_budget.wall_secs),
                ..spec_budget
            }),
        };
        let link = |run: &RunRecord| {
            self.link_branch(
                run,
                &parent,
                origin.as_ref(),
                &trial,
                &request,
                match given {
                    Some(_) => SeedSource::Caller,
                    None => SeedSource::ServerRandom,
                },
                created_by,
            )
        };
        self.queue_run(
            engine,
            &start,
            RunMode::Sweep,
            true,
            Apart::FromAPoint(request.clone()),
            link,
        )
    }

    /// Why no branch can start from the run, or `None`.
    fn no_branches_because(
        &self,
        engine: &Engine,
        run: &RunRecord,
        origin: Option<&Origin>,
    ) -> Option<String> {
        let spec = engine.config().targets.get(&run.target);
        let Some(spec) = spec.filter(|s| s.kind.branch_points()) else {
            return Some(no_branch_points_because(spec.map(|s| &s.kind)).into());
        };
        // The trial is repeated with the faults that the target has now.
        if let Ok(ran) = serde_json::from_str::<JobPayload>(&run.config_json) {
            if ran.without_faults {
                return Some(LEFT_FAULTS_OUT.into());
            }
            if ran.faults.as_ref() != spec.kind.faults() {
                return Some(OTHER_FAULTS.into());
            }
        }
        if !run.state.is_terminal() {
            return Some("the run is not finished yet".into());
        }
        if run.state == RunState::Cancelled {
            return Some(CANCELLED.into());
        }
        if origin.is_some_and(|o| o.request.steps.len() >= MAX_BRANCH_LEVELS) {
            return Some(format!(
                "a branch can be at most {MAX_BRANCH_LEVELS} levels deep"
            ));
        }
        None
    }

    /// The request for a branch of `trial`: the stops of the run it belongs to, and the new one.
    fn branch_request(
        &self,
        parent: &RunRecord,
        origin: Option<&Origin>,
        trial: &TrialRecord,
        at: &PointAt,
    ) -> Result<BranchRequest> {
        let point = self
            .stored_saved_point(&parent.id)?
            .ok_or_else(|| invalid(NO_POINT))?;
        let new = step_of(trial, at.clone());
        let Some(origin) = origin else {
            return Ok(BranchRequest {
                run_id: parent.id.clone(),
                trial: trial.seq,
                run_seed: parent.seed,
                input_id: point.input_id,
                save_count: point.save_count,
                steps: vec![new],
                check_only: false,
                ask: None,
            });
        };
        let point = Some(point)
            .filter(|p| p.answers(&origin.request))
            .ok_or_else(|| {
                invalid("this branch did not repeat and check the trial it starts from, so nothing can be branched from it")
            })?;
        let reached = point.branch.iter().flat_map(|b| &b.steps);
        let mut steps: Vec<BranchStep> = origin
            .request
            .steps
            .iter()
            .zip(reached)
            .map(|(asked, done)| BranchStep {
                at: PointAt::Branches(done.branches),
                ..asked.clone()
            })
            .collect();
        steps.push(new);
        Ok(BranchRequest {
            run_id: parent.id.clone(),
            trial: trial.seq,
            run_seed: origin.request.run_seed,
            input_id: point.input_id,
            save_count: point.save_count,
            steps,
            check_only: false,
            ask: None,
        })
    }

    /// Refuses, before a run is created, what [`Service::link_branch`] would refuse. That checks again, for branches
    /// started at the same time.
    fn can_link(
        &self,
        parent: &RunRecord,
        origin: Option<&Origin>,
        request: &BranchRequest,
    ) -> Result<()> {
        let root = origin.map_or(parent.id.as_str(), |o| o.tree_id.as_str());
        if let Some(stored) = self.store.get_run_identity(root)? {
            let text = saved_run_identity(&parent.target, &request.input_id);
            if stored.scheme != SAVED_RUN_SCHEME || !stored.complete || stored.identity_text != text
            {
                return Err(rejected(&TreeRejection::IdentityMismatch));
            }
        }
        let held = self.store.tree_branches(root, MAX_BRANCH_RUNS)?;
        match held.len() < MAX_BRANCH_RUNS as usize {
            true => Ok(()),
            false => Err(rejected(&TreeRejection::BranchCap)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn link_branch(
        &self,
        run: &RunRecord,
        parent: &RunRecord,
        origin: Option<&Origin>,
        trial: &TrialRecord,
        request: &BranchRequest,
        seed_source: SeedSource,
        created_by: &str,
    ) -> Result<()> {
        let now = now_ms();
        let root = origin.map_or(parent.id.as_str(), |o| o.tree_id.as_str());
        let identity = match self.store.get_run_identity(root)? {
            Some(stored) if stored.scheme == SAVED_RUN_SCHEME && stored.complete => stored,
            Some(_) => return Err(rejected(&TreeRejection::IdentityMismatch)),
            None => {
                let text = saved_run_identity(&parent.target, &request.input_id);
                let new = RunIdentity {
                    run_id: root.to_string(),
                    scheme: SAVED_RUN_SCHEME.into(),
                    identity_hash: sha256_hex(text.as_bytes()),
                    identity_text: text,
                    complete: true,
                    reporter_id: trial.worker_id.clone(),
                    reporter_trusted: trial.worker_trusted,
                };
                self.put_identity(&new)?;
                new
            }
        };
        self.put_identity(&RunIdentity {
            run_id: run.id.clone(),
            ..identity.clone()
        })?;
        let tree = NewTree {
            run_id: root.to_string(),
            backend: parent.backend.clone(),
            target: parent.target.clone(),
            identity_hash: Some(identity.identity_hash.clone()),
        };
        if let TreeOutcome::Rejected(why) = self.store.create_tree(&tree, now)? {
            return Err(rejected(&why));
        }
        let source = self.source_node(root, origin, trial)?;
        let counts: Option<Vec<SavedStep>> = request
            .steps
            .iter()
            .map(|s| match s.at {
                PointAt::Branches(branches) => Some(SavedStep {
                    seed: s.seed,
                    branches,
                }),
                PointAt::AfterLine { .. } => None,
            })
            .collect();
        let asked = serde_json::json!({
            "verb": "branch",
            "run": run.id,
            "seeds": request.steps.iter().map(|s| s.seed.to_string()).collect::<Vec<_>>(),
            "at": request.steps.iter().map(|s| &s.at).collect::<Vec<_>>(),
        })
        .to_string();
        let branch = NewBranch {
            run_id: run.id.clone(),
            tree_id: root.to_string(),
            source_node: source,
            cut_kind: CutKind::Branches,
            // 0 says that the count is in the branch's receipt, because the point was named by an output line.
            cut_at: match request.steps.last().map(|s| &s.at) {
                Some(PointAt::Branches(n)) => *n,
                _ => 0,
            },
            point_hash: match &counts {
                Some(steps) => saved_point_hash(&identity.identity_text, steps),
                None => sha256_hex(format!("hairspring-named-point v1\n{asked}").as_bytes()),
            },
            command_hash: sha256_hex(asked.as_bytes()),
            command_json: asked,
            seed_source,
            created_by: created_by.to_string(),
        };
        crate::tree_input::check_new_branch(&branch)?;
        match self.store.add_tree_branch(&branch, now)? {
            BranchOutcome::Added(_) => Ok(()),
            BranchOutcome::Existing(_) => Err(rejected(&TreeRejection::Conflict)),
            BranchOutcome::Rejected(why) => Err(rejected(&why)),
        }
    }

    fn put_identity(&self, identity: &RunIdentity) -> Result<()> {
        match self.store.put_run_identity(identity)? {
            IdentityOutcome::Rejected(why) => Err(rejected(&why)),
            _ => Ok(()),
        }
    }

    /// The tree node of the trial a branch starts from, added when this is the first branch from it.
    fn source_node(
        &self,
        tree_id: &str,
        origin: Option<&Origin>,
        trial: &TrialRecord,
    ) -> Result<u64> {
        let find = || self.store.tree_node_of_trial(&trial.run_id, trial.seq);
        if let Some(node) = find()? {
            return Ok(node.node);
        }
        let reached = match origin {
            Some(o) => self
                .stored_saved_point(&o.record.run_id)?
                .and_then(|p| p.branch)
                .and_then(|b| b.steps.last().map(|s| s.branches)),
            None => None,
        };
        let new = NewNode {
            run_id: trial.run_id.clone(),
            seq: trial.seq,
            parent_node: origin.map(|o| o.record.source_node),
            operator: origin.map_or(Operator::Root, |_| Operator::Explore),
            cut_kind: origin.map_or(CutKind::None, |_| CutKind::Branches),
            cut_at: reached.unwrap_or(0),
            suffix_seed: origin.map(|_| trial.seed),
            edge_ref: None,
            origin: NodeOrigin::Server,
            reporter_id: trial.worker_id.clone(),
            reporter_trusted: trial.worker_trusted,
        };
        match self.store.add_tree_node(tree_id, &new, now_ms())? {
            NodeOutcome::Added(node) => Ok(node.node),
            // Another branch from the same trial was started at the same time.
            NodeOutcome::Rejected(TreeRejection::TrialAlreadyInTree) => find()?
                .map(|n| n.node)
                .ok_or_else(|| ServiceError::Internal("a tree node vanished".into())),
            NodeOutcome::Rejected(why) => Err(rejected(&why)),
        }
    }

    /// The points and branches of a run; `None` when there is no such run. At most `limit` branches are listed.
    pub fn run_points(
        &self,
        engine: &Engine,
        run_id: &str,
        limit: Option<u32>,
    ) -> Result<Option<RunPoints>> {
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let origin = self.origin_of(&run)?;
        let point = self.stored_saved_point(run_id)?;
        let why_not = self
            .no_branches_because(engine, &run, origin.as_ref())
            .or_else(|| point.is_none().then(|| NO_POINT.to_string()));
        let limit = limit
            .unwrap_or(DEFAULT_BRANCHES_LISTED)
            .clamp(1, MAX_BRANCHES_LISTED) as usize;
        let mut from_here = Vec::new();
        if let Some(tree) = self.store.tree_of_run(run_id)? {
            // Many branches start from few trials, so each trial is looked up once.
            let mut is_here = HashMap::new();
            for record in self.store.tree_branches(&tree, MAX_BRANCH_RUNS)? {
                let here = match is_here.entry(record.source_node) {
                    Entry::Occupied(known) => *known.get(),
                    Entry::Vacant(new) => {
                        let source = self.store.get_tree_node(&tree, record.source_node)?;
                        *new.insert(source.is_some_and(|n| n.run_id == run_id))
                    }
                };
                if here {
                    from_here.push(record.run_id);
                }
            }
        }
        let branch_count = from_here.len() as u64;
        let mut branches = Vec::new();
        for id in from_here.iter().rev().take(limit) {
            if let Some(child) = self.store.get_run(id)? {
                if let Some(origin) = self.origin_of(&child)? {
                    branches.push(self.branch_view(&child, &origin)?);
                }
            }
        }
        let save_count = point.as_ref().map(|p| p.save_count);
        let input_id = match point {
            Some(point) => Some(point.input_id),
            None => self.stated_input_id(run_id)?,
        };
        Ok(Some(RunPoints {
            available: why_not.is_none(),
            why_not,
            save_count,
            input_id,
            branch_of: origin.map(|o| self.branch_view(&run, &o)).transpose()?,
            branches,
            branch_count,
        }))
    }

    fn branch_view(&self, run: &RunRecord, origin: &Origin) -> Result<BranchView> {
        let request = &origin.request;
        let point = self.stored_saved_point(&run.id)?;
        let checked = point.as_ref().is_some_and(|p| p.answers(request));
        let receipt = point.and_then(|p| p.branch).filter(|_| checked);
        let reached: Option<Vec<SavedStep>> = receipt.as_ref().map(|r| {
            let steps = r.steps.iter();
            steps
                .map(|s| SavedStep {
                    seed: s.seed,
                    branches: s.branches,
                })
                .collect()
        });
        let identity = self.store.get_run_identity(&run.id)?;
        let last = request.steps.last();
        let asked = last.and_then(|s| match s.at {
            PointAt::Branches(n) => Some(n),
            PointAt::AfterLine { .. } => None,
        });
        // A cancelled run stores no result, so whether its trial was checked is not known.
        let answered = run.state.is_terminal() && (checked || run.state != RunState::Cancelled);
        Ok(BranchView {
            run_id: run.id.clone(),
            state: run.state.as_str().to_string(),
            from_run: origin.source.run_id.clone(),
            trial: origin.source.seq,
            trial_seed: last.map(|s| s.seed.to_string()).unwrap_or_default(),
            level: request.steps.len(),
            at: last.map_or(PointAt::Branches(0), |s| s.at.clone()),
            branches: reached
                .as_ref()
                .and_then(|r| r.last().map(|s| s.branches))
                .or(asked),
            line: receipt.and_then(|r| r.line),
            point: match (&reached, &identity) {
                (Some(steps), Some(id)) => Some(saved_point_hash(&id.identity_text, steps)),
                _ => None,
            },
            checked: answered.then_some(checked),
            first_seed: run.seed.to_string(),
            seeds: serde_json::from_str::<JobPayload>(&run.config_json)
                .ok()
                .and_then(|p| p.budget)
                .map_or(0, |b| b.max_trials),
            trials: run.trials,
            violations: match checked {
                true => Some(
                    self.store
                        .count_trials_with(&run.id, TrialVerdict::Violation)?,
                ),
                false => None,
            },
            error: run.error.clone(),
            created_at: origin.record.created_at,
        })
    }

    /// A request that only repeats a stored trial, to list its output lines with their counts. The caller runs it on an
    /// engine itself: nothing is queued or stored.
    pub fn point_lines_request(
        &self,
        engine: &Engine,
        run_id: &str,
        trial: u64,
    ) -> Result<(RunRecord, BranchRequest)> {
        // The point is not used: no save is made.
        let at = PointAt::Branches(1);
        let (parent, _, request) = self.request_at(engine, run_id, trial, &at)?;
        let request = BranchRequest {
            check_only: true,
            ..request
        };
        request.check(0, 1).map_err(invalid)?;
        Ok((parent, request))
    }

    /// A request to do `ask` once at the point `at` of a stored trial, which is given too. The caller runs it on an engine itself: it
    /// is no run, and nothing is queued or stored.
    pub fn point_ask_request(
        &self,
        engine: &Engine,
        run_id: &str,
        trial: u64,
        at: &PointAt,
        ask: Ask,
    ) -> Result<(RunRecord, TrialRecord, BranchRequest)> {
        let (parent, trial, request) = self.request_at(engine, run_id, trial, at)?;
        // Here too, so that a wrong name is refused before anything is recorded or started. When the services cannot be read here the
        // backend says so itself.
        if let Some(spec) = engine.config().targets.get(&parent.target) {
            let services = match &spec.kind {
                TargetKind::Compose { .. } => engine.target_services(spec),
                _ => Some(Vec::new()),
            };
            if let Some(services) = services {
                let names: Vec<String> = services.into_iter().map(|s| s.name).collect();
                ask.place(&names).map_err(ServiceError::InvalidRequest)?;
            }
        }
        let request = BranchRequest {
            ask: Some(ask),
            ..request
        };
        request.check(0, 1).map_err(invalid)?;
        Ok((parent, trial, request))
    }

    fn request_at(
        &self,
        engine: &Engine,
        run_id: &str,
        trial: u64,
        at: &PointAt,
    ) -> Result<(RunRecord, TrialRecord, BranchRequest)> {
        let parent = self
            .store
            .get_run(run_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("run {run_id}")))?;
        let origin = self.origin_of(&parent)?;
        if let Some(why) = self.no_branches_because(engine, &parent, origin.as_ref()) {
            return Err(invalid(why));
        }
        let trial = self
            .store
            .get_trial(&parent.id, trial)?
            .ok_or_else(|| ServiceError::NotFound(format!("trial {trial}")))?;
        let request = self.branch_request(&parent, origin.as_ref(), &trial, at)?;
        Ok((parent, trial, request))
    }
}

pub(crate) fn is_dhyve(kind: &TargetKind) -> bool {
    kind.backend_id() == hairspring_engine::config::DHYVE_BACKEND_ID
}

const LEFT_FAULTS_OUT: &str =
    "the run left the target's faults out, so a branch would repeat its trial with faults it did not have. Branch from a run with them";
const OTHER_FAULTS: &str = "the run did not have the faults that the target has in its table: they were chosen on the command line, or the table was changed. Run it again with the table's faults, and branch from that run";

/// Why a target without `branch_points` can't be branched from. Only one that takes the setting is told that it lacks it.
fn no_branch_points_because(kind: Option<&TargetKind>) -> &'static str {
    match kind {
        Some(kind) if is_dhyve(kind) => "the target does not have `branch_points = true`",
        _ => "only a target of the dhyve backend with `branch_points = true` can be branched from",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::branch::{BranchReceipt, ReachedStep};
    use hairspring_store::{SqliteStore, Store};
    use std::sync::Arc;

    #[test]
    fn a_target_is_told_to_set_branch_points_only_when_it_can() {
        let said = |text: &str| {
            let config = hairspring_engine::config::Config::parse(text).unwrap();
            no_branch_points_because(config.targets.get("t").map(|s| &s.kind))
        };
        let program = "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"r\"\ncommand = [\"/a\"]\n";
        assert!(said(program).contains("does not have"));
        let project = "[target.t]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"p\"\n";
        assert!(said(project).contains("does not have"));
        assert!(said("").contains("only a target of the dhyve backend"));
    }

    #[test]
    fn a_random_range_that_holds_the_trials_seed_is_moved_past_it() {
        for (random, own, seeds, first) in [
            (95, 100, 10, 101),
            (100, 100, 1, 101),
            (91, 100, 10, 101),
            (90, 100, 10, 90),
            (101, 100, 10, 101),
            (u64::MAX - 2, u64::MAX, 3, 0),
        ] {
            assert_eq!(first_seed_beside(random, own, seeds), first, "{random}");
        }
    }

    #[test]
    fn a_receipt_is_kept_only_for_the_branch_that_was_asked_for() {
        let step = ReachedStep {
            seed: 1,
            branches: 5,
            behaviour: "b1".into(),
        };
        let receipt = BranchReceipt {
            run_id: "run_a".into(),
            trial: 0,
            checked: true,
            same_devices: true,
            steps: vec![step],
            line: None,
        };
        let outcome = RunOutcome {
            saved_point: Some(SavedPoint {
                input_id: "ab".repeat(32),
                save_count: 9,
                branch: Some(receipt),
                lines: vec![],
                answer: None,
            }),
            ..RunOutcome::passed(0, 1, 5)
        };
        let kept = gate(None, outcome).saved_point.unwrap();
        assert_eq!((kept.save_count, kept.branch), (9, None));
    }

    #[test]
    fn a_branch_that_cannot_be_linked_is_never_queued() {
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
        let svc = Service::new(store.clone());
        let registry = Arc::new(hairspring_engine::demos::default_registry());
        let config = hairspring_engine::config::Config::from_registry(&registry);
        let engine = Engine::new(registry, config);
        let start = StartRun {
            target: "pubsub-atomic".into(),
            seed: Some(1),
            budget: None,
        };
        let refuse = |_: &RunRecord| Err(rejected(&TreeRejection::BranchCap));
        let made = svc.queue_run(&engine, &start, RunMode::Sweep, true, Apart::No, refuse);
        assert!(made.unwrap_err().to_string().contains("branch runs"));
        assert_eq!(store.queued_job_count().unwrap(), 0);
        assert_eq!(store.list_runs(9).unwrap()[0].state, RunState::Error);
    }
}
