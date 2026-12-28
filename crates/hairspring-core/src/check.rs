//! Exhaustive check: visit every reachable state of a `Sim` within stated limits.
//!
//! Breadth-first, single-threaded and deterministic, so the first violation found is a shortest one. States are
//! told apart by `Sim::state_key` (full byte comparison, never a hash), not by `signature`.
//!
//! Memory: the check stores one key and one small record for each state it has found, and clones of the states still
//! waiting to be expanded. Both are bounded by `Limits::max_states`, so memory is at most about `max_states` times
//! the size of one state plus its key. Nothing is spilled to disk.
//!
//! The answer is about the model, not about any real program it stands for.
use crate::{ActionId, Sim};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most distinct states the check will keep. The root counts as one.
    pub max_states: usize,
    /// Deepest level (number of actions from the root) whose states are expanded.
    pub max_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_states: 1_000_000,
            max_depth: 1_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A violating state is reachable; `path` is a shortest action sequence to it.
    Violation { path: Vec<ActionId> },
    /// Every reachable state was visited and none violates.
    NoViolation,
    /// A new state was found when `max_states` states were already kept. Nothing is concluded.
    StateLimit,
    /// A state at `max_depth` has a successor that was not visited at any shallower level. Nothing is concluded.
    DepthLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub verdict: Verdict,
    /// Distinct states kept (by key), the root included.
    pub states: usize,
    /// Deepest level reached by a kept state.
    pub depth: usize,
    /// Successor states computed.
    pub transitions: u64,
    /// Whether every state also had `state_text`, so equal keys were compared on text as well as on enabled actions.
    pub text_checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckError {
    /// A state returned `None` from `state_key`: the target gives no exact key.
    NoStateKey,
    /// `max_states` was 0.
    NoStateBudget,
    /// Two enabled actions of one state share an `action_id`, so one of them could never be explored or replayed.
    DuplicateActionId { id: ActionId, depth: usize },
    /// `enabled()` gave different actions for a state the second time it was asked: the model is not deterministic.
    UnstableEnabled { depth: usize },
    /// Two states with the same key differ in their enabled actions or their text: the key leaves something out.
    InexactKey {
        differs: &'static str,
        first: String,
        second: String,
    },
}

struct Node {
    parent: Option<usize>,
    action: ActionId,
    depth: usize,
}

fn path_to(nodes: &[Node], mut at: usize, last: Option<ActionId>) -> Vec<ActionId> {
    let mut path: Vec<ActionId> = last.into_iter().collect();
    while let Some(parent) = nodes[at].parent {
        path.push(nodes[at].action);
        at = parent;
    }
    path.reverse();
    path
}

/// What a state's key is cross-checked against when the key is met again. Hashes are enough: a collision only
/// misses a warning. The key itself is always compared in full.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    enabled: u64,
    text: Option<u64>,
}

/// Longest state description put in an error message.
const MAX_TEXT: usize = 300;

fn hash_of<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn bounded(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_string(),
    }
}

/// Hash of the sorted ids of `actions`, or an error if two share an id.
fn ids_hash<S: Sim>(actions: &[S::Action], depth: usize) -> Result<u64, CheckError> {
    let mut ids: Vec<ActionId> = actions.iter().map(S::action_id).collect();
    ids.sort_unstable();
    match ids.windows(2).find(|w| w[0] == w[1]) {
        Some(w) => Err(CheckError::DuplicateActionId { id: w[0], depth }),
        None => Ok(hash_of(&ids)),
    }
}

/// An empty text says nothing about the state, so it counts as no text.
fn fingerprint<S: Sim>(state: &S, depth: usize) -> Result<Fingerprint, CheckError> {
    Ok(Fingerprint {
        enabled: ids_hash::<S>(&state.enabled(), depth)?,
        text: state
            .state_text()
            .filter(|t| !t.is_empty())
            .map(|t| hash_of(&t)),
    })
}

/// Rebuilds the state at `nodes[at]` by replaying its path, to describe it in an error.
fn describe_first<S: Sim>(root: &S, nodes: &[Node], at: usize) -> String {
    let mut state = root.clone();
    for id in path_to(nodes, at, None) {
        match state.enabled().into_iter().find(|a| S::action_id(a) == id) {
            Some(a) => state = state.apply(a),
            None => break,
        }
    }
    describe(&state, nodes[at].depth)
}

fn describe<S: Sim>(state: &S, depth: usize) -> String {
    match state.state_text().filter(|t| !t.is_empty()) {
        Some(t) => format!("{} (reached in {depth} steps)", bounded(&t)),
        None => format!("a state reached in {depth} steps (no state text)"),
    }
}

pub fn check<S: Sim>(root: &S, limits: &Limits) -> Result<CheckResult, CheckError> {
    if limits.max_states == 0 {
        return Err(CheckError::NoStateBudget);
    }
    let root_key = root.state_key().ok_or(CheckError::NoStateKey)?;
    let mut transitions = 0u64;
    let mut text_checked = true;
    let mut nodes = vec![Node {
        parent: None,
        action: 0,
        depth: 0,
    }];
    let finish = |verdict, nodes: &[Node], transitions, text_checked| CheckResult {
        verdict,
        states: nodes.len(),
        depth: nodes.iter().map(|n| n.depth).max().unwrap_or(0),
        transitions,
        text_checked,
    };
    if root.violated() {
        return Ok(finish(
            Verdict::Violation { path: Vec::new() },
            &nodes,
            transitions,
            text_checked,
        ));
    }
    let root_print = fingerprint(root, 0)?;
    text_checked &= root_print.text.is_some();
    let mut seen: HashMap<Vec<u8>, (usize, Fingerprint)> =
        HashMap::from([(root_key, (0, root_print))]);
    // Texts seen so far, by hash, with the node that had them. A text met again for a different key means the text
    // does not tell those states apart, so it cannot be used to check the key.
    let mut texts: HashMap<u64, usize> = HashMap::new();
    if let Some(t) = root_print.text {
        texts.insert(t, 0);
    }
    let mut queue: VecDeque<(usize, S, u64)> =
        VecDeque::from([(0, root.clone(), root_print.enabled)]);
    let mut depth_cut = false;
    while let Some((index, state, stored_enabled)) = queue.pop_front() {
        let depth = nodes[index].depth;
        // One call to `enabled` serves the check and the expansion; it must agree with the call made when the state
        // was found, or the model is not deterministic and an action could be dropped without a word.
        let actions = state.enabled();
        if ids_hash::<S>(&actions, depth)? != stored_enabled {
            return Err(CheckError::UnstableEnabled { depth });
        }
        for action in actions {
            let next = state.apply(action);
            transitions += 1;
            let id = S::action_id(&action);
            // A violation is reported before the key is looked at, so a violating successor of an expanded state is
            // never skipped because its key was seen. A violation reachable only through a state that was merged
            // away by an inexact key can still be missed; the fingerprint check below is what catches such a key.
            if next.violated() {
                let path = path_to(&nodes, index, Some(id));
                nodes.push(Node {
                    parent: Some(index),
                    action: id,
                    depth: depth + 1,
                });
                return Ok(finish(
                    Verdict::Violation { path },
                    &nodes,
                    transitions,
                    text_checked,
                ));
            }
            let key = next.state_key().ok_or(CheckError::NoStateKey)?;
            let print = fingerprint(&next, depth + 1)?;
            if let Some(&(first, first_print)) = seen.get(&key) {
                if print.text.is_none() {
                    text_checked = false;
                }
                let differs = if first_print.enabled != print.enabled {
                    Some("enabled actions")
                } else if first_print.text.is_some()
                    && print.text.is_some()
                    && first_print.text != print.text
                {
                    Some("state text")
                } else {
                    None
                };
                if let Some(differs) = differs {
                    return Err(CheckError::InexactKey {
                        differs,
                        first: describe_first(root, &nodes, first),
                        second: describe(&next, depth + 1),
                    });
                }
                continue;
            }
            if depth >= limits.max_depth {
                depth_cut = true;
                continue;
            }
            if nodes.len() >= limits.max_states {
                return Ok(finish(
                    Verdict::StateLimit,
                    &nodes,
                    transitions,
                    text_checked,
                ));
            }
            match print.text {
                Some(t) => {
                    if texts.insert(t, nodes.len()).is_some() {
                        text_checked = false;
                    }
                }
                None => text_checked = false,
            }
            seen.insert(key, (nodes.len(), print));
            queue.push_back((nodes.len(), next, print.enabled));
            nodes.push(Node {
                parent: Some(index),
                action: id,
                depth: depth + 1,
            });
        }
    }
    let verdict = if depth_cut {
        Verdict::DepthLimit
    } else {
        Verdict::NoViolation
    };
    Ok(finish(verdict, &nodes, transitions, text_checked))
}
