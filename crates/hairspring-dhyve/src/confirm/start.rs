//! The saved starts that a seed is run from again: one made afresh, or the finding's own when it was kept.
use super::pace::{Pace, Stop};
use super::Case;
use crate::branch::{took_seed, NoPoint, Reached, Saves, Walk, Way};
use crate::compose_faults::FaultPlan;
use crate::ending::Ending;
use crate::error::{InfraError, InfraKind};
use crate::kept::{InUse, Store};
use crate::prepare::Prepared;
use crate::run::{judge_for, prepare_stoppable, unusable_start, Machine, RemoveOnDrop};
use crate::second_go::{once_more_after_wrong_stop, Asked, SeedStart};
use crate::session::{so_far, Ended};
use crate::trial::TrialRun;
use crate::way::WayBack;
use hairspring_engine::verdict::Verdict;

/// What to do about a machine that did not stop where it was told to, once its seed has had its second go or could not have one.
const RUN_IT_AGAIN: &str = "You can simply run it again";

/// Why a machine gave no answer, with what to do when that is known.
fn text_of(e: &InfraError) -> String {
    match e.kind {
        InfraKind::WrongStop => format!("{e}. {RUN_IT_AGAIN}"),
        _ => e.to_string(),
    }
}

/// How one run of a seed ended.
pub(super) enum Seen {
    Ended(Ending),
    /// The trial was not judged a pass or a failure, for a reason of the program or of the host.
    NoAnswer(String),
    /// The caller wanted no more while it ran.
    Stopped(Stop),
}

/// One run of a seed.
pub(super) struct Ran {
    pub seen: Seen,
    /// Set when the seed had a second go, which is then the one that `seen` is of: why it had one.
    pub second_go: Option<String>,
}

pub(super) struct Start<'m> {
    machine: &'m Machine,
    prepared: Prepared,
    held: Option<InUse<'m>>,
    _remove: Option<RemoveOnDrop>,
    /// The number of the next restore, so that no VM name is used twice.
    next: u32,
    /// Where the seeds start when that is not the save itself.
    point: Option<Point>,
}

/// A moment of an earlier trial that was reached from a start, and its save.
struct Point {
    reached: Box<Reached>,
    _saves: Saves,
}

impl<'m> Start<'m> {
    /// Prepares the machine from the beginning. Never looks at the kept saves and never adds to them. `Ok(Err(..))` is a fault of
    /// the host.
    pub(super) fn fresh(
        machine: &'m Machine,
        prepare_seed: u64,
        pace: &mut Pace,
    ) -> Result<Result<Start<'m>, String>, Stop> {
        pace.next("getting the virtual machine ready from the beginning (this takes minutes)")?;
        machine.session.say(
            "getting the virtual machine ready from the beginning (this takes minutes)".to_string(),
        );
        let inputs = match machine.session.inputs_before_the_save(prepare_seed) {
            Ok(inputs) => inputs,
            Err(e) => return Ok(Err(text_of(&e))),
        };
        let made = prepare_stoppable(&machine.session, inputs, &mut |p| pace.step(p));
        let prepared = match made {
            Ok(prepared) => prepared,
            Err((_, true)) => return Err(pace.stop().unwrap_or(Stop::Cancelled)),
            Err((e, false)) => return Ok(Err(text_of(&e))),
        };
        let remove = RemoveOnDrop(prepared.record.dir.clone());
        if let Some(why) = unusable_start(&machine.session, &prepared) {
            return Ok(Err(why));
        }
        // A stop asked for since the last word is heard before a seed starts.
        pace.next("the virtual machine is ready")?;
        Ok(Ok(Start {
            machine,
            prepared,
            held: None,
            _remove: Some(remove),
            next: 0,
            point: None,
        }))
    }

    /// The very save the finding was found from, when it was kept and is still as it was.
    pub(super) fn recorded(case: &'m Case) -> Option<Start<'m>> {
        let session = &case.machine.session;
        let recorded = case.bundle.params.get("checkpoint_sha256")?;
        let store = Store::for_run(session, &case.input)?;
        let inputs = session.inputs_before_the_save(case.prepare_seed).ok()?;
        let (prepared, held) = store.find(session, inputs).ok()??;
        (prepared.record.hashes.join(",") == *recorded).then_some(Start {
            machine: &case.machine,
            prepared,
            held: Some(held),
            _remove: None,
            next: 0,
            point: None,
        })
    }

    /// The hash of the saved memory. The two small device files differ between equal prepares and are not compared.
    pub(super) fn memory(&self) -> &str {
        &self.prepared.record.hashes[0]
    }

    /// For a finding of a branch: goes the recorded way to the moment its seed started from, with every check of the branch. `Ok(Err(..))`
    /// says why the seed is not to be run.
    pub(super) fn go_on(
        &mut self,
        case: &Case,
        pace: &mut Pace,
    ) -> Result<Result<(), String>, Stop> {
        let Some(way) = &case.way else {
            return Ok(Ok(()));
        };
        let (then, now) = (
            way.request.save_count,
            self.prepared.record.keys.branch_count,
        );
        let why = if then != now {
            format!("the machine was made ready at another branch count ({then} then, {now} now), so the same count is another moment")
        } else {
            match self.go(way, false, pace)? {
                Err(why) => why,
                Ok(counts) if counts != way.counts => format!(
                    "the way led to another moment: {} was recorded, and the stops came after {counts:?} branches",
                    way.text()
                ),
                Ok(_) => return Ok(Ok(())),
            }
        };
        self.point = None;
        Ok(Err(case.not_run(self, &why)))
    }

    /// Goes `way` from this start, which is then where the seeds start, and gives the counts of the stops.
    pub(super) fn go(
        &mut self,
        way: &WayBack,
        is_other_program: bool,
        pace: &mut Pace,
    ) -> Result<Result<Vec<u64>, String>, Stop> {
        let machine = self.machine;
        let judge = |trial: &TrialRun| {
            let project = machine.session.project.as_deref();
            judge_for(
                project,
                machine.user.is_some(),
                machine.ready,
                trial,
                machine.timeout_secs,
            )
        };
        let walk = Walk {
            session: &machine.session,
            prepared: &self.prepared,
            request: &way.request,
            judge: &judge,
            is_other_program,
            say: &mut |text| pace.next(text).is_ok(),
        };
        let reached = walk.reach();
        let (reached, saves) = match reached {
            Ok((Way::Point(reached), saves)) => (reached, saves),
            Ok((Way::Lines(_), _)) => return Ok(Err("no point was asked for".to_string())),
            Err(NoPoint::Because(why)) => return Ok(Err(why)),
            Err(NoPoint::Cancelled) => return Err(pace.stop().unwrap_or(Stop::Cancelled)),
        };
        // The save has been restored and judged; what the seeds from the point do says nothing of it.
        if let Some(held) = &mut self.held {
            held.judged();
        }
        let counts = reached.receipt.steps.iter().map(|s| s.branches).collect();
        self.point = Some(Point {
            reached,
            _saves: saves,
        });
        Ok(Ok(counts))
    }

    /// Whether the machine's devices were in another state when the trial went on from the save at the point.
    pub(super) fn has_other_devices(&self) -> bool {
        let point = self.point.as_ref();
        point.is_some_and(|p| !p.reached.receipt.same_devices)
    }

    /// Runs `seed` once from this start, and removes what the trial left. A seed whose machine did not stop where it was told to has
    /// one second go, as in a sweep, unless `pace` says that nothing more is to start.
    pub(super) fn run(&mut self, seed: u64, pace: &mut Pace) -> Ran {
        self.run_with(seed, None, pace)
    }

    /// The same with another plan of faults, when there is one. The save was made before any fault, so it serves for both.
    pub(super) fn run_with(
        &mut self,
        seed: u64,
        faults: Option<FaultPlan>,
        pace: &mut Pace,
    ) -> Ran {
        let machine = self.machine;
        let ordinal = self.next;
        self.next += 1;
        // A finding of a branch is never given fewer faults, so the save at its point serves only the machine as it is.
        let changed = faults.map(|faults| machine.session.with_faults(faults));
        let session = changed.as_ref().unwrap_or(&machine.session);
        let point = self.point.as_ref().map(|p| &p.reached);
        let from = match point {
            Some(reached) => reached.start(),
            None => SeedStart {
                session,
                prepared: &self.prepared,
                look: None,
                limit: None,
            },
        };
        let mut ask = |what: Asked| match what {
            Asked::OnceMore => {
                pace.stop().is_none() && pace.next("the same seed, once more").is_ok()
            }
            Asked::StillWanted(t) => pace.still(&format!("running the seed{}", so_far(t))),
        };
        let prepared = &self.prepared;
        let first = from.inputs(seed).and_then(|inputs| {
            session.heard(&mut |t| ask(Asked::StillWanted(t)), || match point {
                Some(reached) => reached.restore(ordinal, inputs),
                None => session.restore_trial(prepared, ordinal, inputs),
            })
        });
        let (trial, second_go) = once_more_after_wrong_stop(session, &from, seed, first, &mut ask);
        let second_go = second_go.map(|second| second.said);
        let trial = match trial {
            Ok(trial) => trial,
            Err(e) => {
                let seen = Seen::NoAnswer(text_of(&e));
                return Ran { seen, second_go };
            }
        };
        if trial.ended == Ended::Stopped {
            session.clean_trial(&trial, false);
            let seen = Seen::Stopped(Stop::Cancelled);
            return Ran { seen, second_go };
        }
        let framed = machine.user.is_some();
        let project = session.project.as_deref();
        let judged = judge_for(project, framed, machine.ready, &trial, machine.timeout_secs);
        let judged = match point {
            // What was printed before the point is the first trial's; a guest that did not take the seed only repeats it.
            Some(_) => judged.and_then(|j| took_seed(&trial, seed).map(|()| j)),
            None => judged,
        };
        let seen = match &judged {
            Ok(judged) => match Ending::of(judged, &trial, framed, project) {
                Some(end) => Seen::Ended(end),
                None => Seen::NoAnswer(match &judged.verdict {
                    Verdict::Hang(why) | Verdict::Inconclusive(why) | Verdict::Infra(why) => {
                        why.clone()
                    }
                    _ => "the trial could not be judged".to_string(),
                }),
            },
            Err(e) => Seen::NoAnswer(text_of(e)),
        };
        if let Some(held) = self.held.as_mut().filter(|_| point.is_none()) {
            match (&seen, &judged) {
                (Seen::Ended(_), _) => held.judged(),
                (Seen::Stopped(_), _) => {}
                (Seen::NoAnswer(_), Ok(j)) if j.started => held.no_answer(j),
                (Seen::NoAnswer(_), Ok(_)) => held.failed(),
                (Seen::NoAnswer(_), Err(e)) => held.errored(e),
            }
        }
        session.clean_trial(&trial, false);
        Ran { seen, second_go }
    }
}
