//! `Engine::check` on the built-in targets and on targets of a user's own: results, the bundle it writes, and the
//! refusal of a target that gives no state key.
use hairspring_core::bundle::Bundle;
use hairspring_core::check::Limits;
use hairspring_core::demo::LockLease;
use hairspring_core::{ActionId, Sim};
use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::erased::Registry;
use hairspring_engine::sim_check::CheckStatus;
use hairspring_engine::EngineError;
use hairspring_pubsub::{Mode, Order, PubSub};
use std::collections::BTreeMap;
use std::sync::Arc;

const BIG: Limits = Limits {
    max_states: 1_000_000,
    max_depth: 10_000,
};

fn engine_with(registry: Registry) -> Engine {
    let registry = Arc::new(registry);
    let config = Config::from_registry(&registry);
    Engine::new(registry, config)
}

fn engine() -> Engine {
    engine_with(default_registry())
}

/// A naive enumeration, written without the checker's queue or parent links: grow the set to a fixed point by
/// applying every enabled action to every known state, keeping each state's smallest distance. A violating state is
/// not expanded.
fn naive<S: Sim>(root: &S) -> (usize, usize, Option<usize>) {
    let mut known: BTreeMap<Vec<u8>, (S, usize)> = BTreeMap::new();
    known.insert(root.state_key().unwrap(), (root.clone(), 0));
    loop {
        let mut changed = false;
        let now: Vec<(S, usize)> = known.values().cloned().collect();
        for (s, d) in now {
            if s.violated() {
                continue;
            }
            for a in s.enabled() {
                let n = s.apply(a);
                let key = n.state_key().unwrap();
                if known.get(&key).is_none_or(|(_, old)| *old > d + 1) {
                    known.insert(key, (n, d + 1));
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let deepest = known.values().map(|(_, d)| *d).max().unwrap();
    let bad = known
        .values()
        .filter(|(s, _)| s.violated())
        .map(|(_, d)| *d)
        .min();
    (known.len(), deepest, bad)
}

#[test]
fn the_fixed_pubsub_closes_with_the_state_count_a_naive_enumeration_gets() {
    let (states, deepest, bad) = naive(&PubSub::new(Mode::Atomic, Order::Sorted));
    assert_eq!(bad, None);
    let r = engine().check("pubsub-atomic", BIG).unwrap();
    assert_eq!(r.status, CheckStatus::NoViolation);
    assert_eq!((r.states, r.depth), (states, deepest));
    // Pinned as measured (and equal to the naive count above), not as a target.
    assert_eq!((r.states, r.depth), (27_764, 17));
    assert!(r.failure.is_none());
    assert!(r.summary.contains("within these limits"), "{}", r.summary);
    assert!(r.summary.contains("not the real program"), "{}", r.summary);
}

#[test]
fn the_buggy_pubsub_finds_a_shortest_violation_the_naive_enumeration_agrees_with() {
    let (_, _, bad) = naive(&PubSub::new(Mode::Buggy, Order::Sorted));
    let r = engine().check("pubsub-buggy", BIG).unwrap();
    assert_eq!(r.status, CheckStatus::Violation);
    let f = r.failure.as_ref().unwrap();
    assert_eq!(Some(f.steps.len()), bad);
    assert_eq!(r.depth, f.steps.len());
}

#[test]
fn the_lock_lease_demo_finds_a_shortest_violation_the_naive_enumeration_agrees_with() {
    let (_, _, bad) = naive(&LockLease::new());
    let r = engine().check("lock-lease", BIG).unwrap();
    assert_eq!(r.status, CheckStatus::Violation);
    assert_eq!(Some(r.failure.as_ref().unwrap().steps.len()), bad);
}

#[test]
fn the_bundle_of_a_found_violation_replays_and_still_fails() {
    let e = engine();
    for target in ["lock-lease", "pubsub-buggy"] {
        let r = e.check(target, BIG).unwrap();
        let bundle = Bundle::decode(&r.failure.unwrap().bundle).unwrap();
        assert_eq!(
            (bundle.target.as_str(), bundle.backend.as_str()),
            (target, "sim")
        );
        assert!(e.replay(&bundle).unwrap().reproduced, "{target}");
    }
}

#[test]
fn a_limit_is_a_result_that_concludes_nothing() {
    let e = engine();
    let r = e
        .check(
            "pubsub-atomic",
            Limits {
                max_states: 10,
                max_depth: 10_000,
            },
        )
        .unwrap();
    assert_eq!(r.status, CheckStatus::StateLimit);
    assert!(r.failure.is_none());
    assert!(r.summary.contains("NOTHING CONCLUDED"), "{}", r.summary);
    let r = e
        .check(
            "pubsub-atomic",
            Limits {
                max_states: 1_000_000,
                max_depth: 3,
            },
        )
        .unwrap();
    assert_eq!(r.status, CheckStatus::DepthLimit);
    assert!(r.summary.contains("NOTHING CONCLUDED"), "{}", r.summary);
}

#[test]
fn the_report_prints_both_limits_the_count_and_the_depth() {
    let r = engine().check("pubsub-atomic", BIG).unwrap();
    let text = r.to_text();
    for want in [
        "max states 1000000",
        "max depth 10000",
        &format!("{} states", r.states),
        &format!("deepest level {}", r.depth),
    ] {
        assert!(text.contains(want), "missing `{want}` in {text}");
    }
}

#[test]
fn the_same_check_gives_the_same_report() {
    let e = engine();
    assert_eq!(
        e.check("pubsub-buggy", BIG).unwrap(),
        e.check("pubsub-buggy", BIG).unwrap()
    );
}

/// A model that gives no state key.
#[derive(Clone, Debug)]
struct Keyless;
impl Sim for Keyless {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        vec![]
    }
    fn action_id(_: &()) -> ActionId {
        0
    }
    fn apply(&self, _: ()) -> Self {
        Keyless
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
}

#[test]
fn a_target_without_a_state_key_is_refused_with_a_clear_message() {
    let e = engine_with(Registry::new_with("keyless", "no key", || Keyless));
    let err = e.check("keyless", BIG).unwrap_err();
    assert!(matches!(err, EngineError::InvalidRequest(_)), "{err:?}");
    assert!(err.to_string().contains("state_key"), "{err}");
}

#[test]
fn an_unknown_target_is_an_error() {
    assert!(matches!(
        engine().check("nope", BIG),
        Err(EngineError::UnknownTarget(_))
    ));
}

// ---- duplicate ids, key and text agreement, panics ----
/// Two enabled actions share an id; the safe one is first, the violating one second.
#[derive(Clone, Debug)]
struct DupIds(u8);
impl Sim for DupIds {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        if self.0 == 0 {
            vec![1, 2]
        } else {
            vec![]
        }
    }
    fn action_id(_: &u8) -> ActionId {
        9
    }
    fn apply(&self, a: u8) -> Self {
        DupIds(a)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        self.0 == 2
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0])
    }
}

#[test]
fn two_enabled_actions_with_one_id_are_refused_not_passed_through_erased() {
    let e = engine_with(Registry::new_with("dup", "d", || DupIds(0)));
    let err = e.check("dup", BIG).unwrap_err();
    assert!(matches!(err, EngineError::InvalidRequest(_)), "{err:?}");
    assert!(err.to_string().contains("share the action id"), "{err}");
}

/// Every reachable state (violating states are not expanded): the key and the derived Debug text must be in
/// one-to-one correspondence. A key that drops a field makes two different texts share a key.
fn key_and_text_agree<S: Sim + std::fmt::Debug>(root: &S) {
    let mut by_key: BTreeMap<Vec<u8>, String> = BTreeMap::new();
    let mut by_text: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut todo = vec![root.clone()];
    while let Some(s) = todo.pop() {
        let (key, text) = (s.state_key().unwrap(), format!("{s:?}"));
        if let Some(old) = by_key.get(&key) {
            assert_eq!(old, &text, "one key, two states");
            continue;
        }
        if let Some(old) = by_text.get(&text) {
            assert_eq!(old, &key, "one state, two keys");
        }
        by_key.insert(key.clone(), text.clone());
        by_text.insert(text, key);
        if !s.violated() {
            todo.extend(s.enabled().into_iter().map(|a| s.apply(a)));
        }
    }
    assert!(by_key.len() > 100);
}

#[test]
fn the_built_in_keys_agree_with_the_debug_text_of_every_reachable_state() {
    key_and_text_agree(&LockLease::new());
    key_and_text_agree(&PubSub::new(Mode::Buggy, Order::Sorted));
    key_and_text_agree(&PubSub::new(Mode::Atomic, Order::Sorted));
}

#[test]
fn the_built_in_targets_are_fully_checked_with_text() {
    let e = engine();
    for t in ["lock-lease", "pubsub-buggy", "pubsub-atomic"] {
        assert!(e.check(t, BIG).unwrap().key_checked_with_text, "{t}");
    }
}

/// Panics when applied past the second step.
#[derive(Clone, Debug)]
struct Panics(u8);
impl Sim for Panics {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        vec![()]
    }
    fn action_id(_: &()) -> ActionId {
        1
    }
    fn apply(&self, _: ()) -> Self {
        assert!(self.0 < 2, "model bug");
        Panics(self.0 + 1)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0])
    }
}

#[test]
fn a_panic_in_the_model_is_an_error_never_a_verdict() {
    let e = engine_with(Registry::new_with("panics", "p", || Panics(0)));
    let err = e.check("panics", BIG).unwrap_err();
    assert!(matches!(err, EngineError::Backend(_)), "{err:?}");
    assert!(err.to_string().contains("panicked"), "{err}");
}

// ---- second review: the model's own text, a factory that panics ----
/// A key that leaves out `f`, a Debug that hides everything, and a state_text that shows `f`.
#[derive(Clone)]
struct OwnText {
    n: u8,
    f: bool,
    show: bool,
}
impl std::fmt::Debug for OwnText {
    fn fmt(&self, w: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(w, "S")
    }
}
impl Sim for OwnText {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        if self.n == 0 {
            vec![0, 1]
        } else {
            vec![]
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64 + 50
    }
    fn apply(&self, a: u8) -> Self {
        OwnText {
            n: 1,
            f: a == 1,
            ..self.clone()
        }
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.n])
    }
    fn state_text(&self) -> Option<String> {
        Some(if self.show {
            format!("n={} f={}", self.n, self.f)
        } else {
            "x".to_string()
        })
    }
}

#[test]
fn the_models_own_state_text_is_used_not_debug() {
    let e = engine_with(Registry::new_with("own", "o", || OwnText {
        n: 0,
        f: false,
        show: true,
    }));
    let err = e.check("own", BIG).unwrap_err();
    assert!(err.to_string().contains("f=true"), "{err}");
}

#[test]
fn text_that_does_not_tell_keys_apart_is_reported_as_a_partly_checked_key() {
    let e = engine_with(Registry::new_with("own", "o", || OwnText {
        n: 0,
        f: false,
        show: false,
    }));
    let r = e.check("own", BIG).unwrap();
    assert!(!r.key_checked_with_text);
    assert!(r.summary.contains("only partly checked"), "{}", r.summary);
}

#[test]
fn a_target_whose_factory_panics_is_an_error() {
    let e = engine_with(Registry::new_with("boom", "b", || -> Panics {
        panic!("factory")
    }));
    let err = e.check("boom", BIG).unwrap_err();
    assert!(err.to_string().contains("panicked"), "{err}");
}
