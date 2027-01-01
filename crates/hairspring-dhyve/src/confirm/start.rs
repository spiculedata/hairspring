//! The saved starts that a seed is run from again: one made afresh, or the finding's own when it was kept.
use super::pace::{Pace, Stop};
use super::Case;
use crate::ending::Ending;
use crate::error::{InfraError, InfraKind};
use crate::kept::{InUse, Store};
use crate::prepare::Prepared;
use crate::run::{judge_for, prepare_stoppable, unusable_start, Machine, RemoveOnDrop};
use crate::second_go::{once_more_after_wrong_stop, SeedStart};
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
        })
    }

    /// The hash of the saved memory. The two small device files differ between equal prepares and are not compared.
    pub(super) fn memory(&self) -> &str {
        &self.prepared.record.hashes[0]
    }

    /// Runs `seed` once from this start, and removes what the trial left. A seed whose machine did not stop where it was told to has
    /// one second go, as in a sweep, unless `pace` says that nothing more is to start.
    pub(super) fn run(&mut self, seed: u64, pace: &mut Pace) -> Ran {
        let machine = self.machine;
        let ordinal = self.next;
        self.next += 1;
        let session = &machine.session;
        let from = SeedStart {
            session,
            prepared: &self.prepared,
            look: None,
            limit: None,
        };
        let first = from.inputs(seed);
        let first = first.and_then(|inputs| session.restore_trial(&self.prepared, ordinal, inputs));
        let (trial, second_go) = once_more_after_wrong_stop(session, &from, seed, first, || {
            pace.stop().is_none() && pace.next("the same seed, once more").is_ok()
        });
        let second_go = second_go.map(|second| second.said);
        let trial = match trial {
            Ok(trial) => trial,
            Err(e) => {
                let seen = Seen::NoAnswer(text_of(&e));
                return Ran { seen, second_go };
            }
        };
        let framed = machine.user.is_some();
        let project = machine.session.project.as_deref();
        let judged = judge_for(project, framed, machine.ready, &trial, machine.timeout_secs);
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
        if let Some(held) = &mut self.held {
            match (&seen, &judged) {
                (Seen::Ended(_), _) => held.judged(),
                (Seen::NoAnswer(_), Ok(j)) if j.started => held.no_answer(j),
                (Seen::NoAnswer(_), Ok(_)) => held.failed(),
                (Seen::NoAnswer(_), Err(e)) => held.errored(e),
            }
        }
        session.clean_trial(&trial, false);
        Ran { seen, second_go }
    }
}
