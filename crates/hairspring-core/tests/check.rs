//! The exhaustive check: small models whose answers are worked out by hand, an independent naive enumeration, and
//! the limit results.
use hairspring_core::check::{check, CheckError, Limits, Verdict};
use hairspring_core::demo::LockLease;
use hairspring_core::replay::replay;
use hairspring_core::{stable_id, ActionId, Sim};
use std::collections::BTreeMap;

const BIG: Limits = Limits {
    max_states: 1_000_000,
    max_depth: 10_000,
};

/// A counter that wraps at `n`; one action. Exactly `n` states, the deepest at level `n - 1`.
#[derive(Clone)]
struct Ring {
    at: u32,
    n: u32,
    bad: Option<u32>,
}
impl Sim for Ring {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        vec![()]
    }
    fn action_id(_: &()) -> ActionId {
        stable_id(&[1])
    }
    fn apply(&self, _: ()) -> Self {
        Ring {
            at: (self.at + 1) % self.n,
            ..self.clone()
        }
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        Some(self.at) == self.bad
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(self.at.to_le_bytes().to_vec())
    }
}
fn ring(n: u32, bad: Option<u32>) -> Ring {
    Ring { at: 0, n, bad }
}

/// Two independent bits, flipped by two actions: 4 states, deepest level 2. The signature is constant, so a
/// check that merged states on it would see one state.
#[derive(Clone)]
struct Bits(u8, bool);
impl Sim for Bits {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        vec![0, 1]
    }
    fn action_id(a: &u8) -> ActionId {
        stable_id(&[2, *a as u64])
    }
    fn apply(&self, a: u8) -> Self {
        Bits(self.0 ^ (1 << a), self.1)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        self.1 && self.0 == 3
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0])
    }
}

/// A grid walked right and up: (w + 1) * (h + 1) states, deepest level w + h.
#[derive(Clone)]
struct Grid {
    x: u8,
    y: u8,
    w: u8,
    h: u8,
}
impl Sim for Grid {
    type Action = bool;
    fn enabled(&self) -> Vec<bool> {
        let mut a = Vec::new();
        if self.x < self.w {
            a.push(true);
        }
        if self.y < self.h {
            a.push(false);
        }
        a
    }
    fn action_id(a: &bool) -> ActionId {
        stable_id(&[3, *a as u64])
    }
    fn apply(&self, right: bool) -> Self {
        let mut n = self.clone();
        if right {
            n.x += 1
        } else {
            n.y += 1
        }
        n
    }
    fn signature(&self) -> u64 {
        (self.x + self.y) as u64
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.x, self.y])
    }
}

/// Never closes: the counter only goes up.
#[derive(Clone)]
struct Unbounded(u64);
impl Sim for Unbounded {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        vec![()]
    }
    fn action_id(_: &()) -> ActionId {
        stable_id(&[4])
    }
    fn apply(&self, _: ()) -> Self {
        Unbounded(self.0 + 1)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(self.0.to_le_bytes().to_vec())
    }
}

/// A model that gives no key.
#[derive(Clone)]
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

/// Two routes to the bug: a long one (`Slow` steps) and a short one (`Jump`).
#[derive(Clone)]
struct TwoRoutes(u32);
impl Sim for TwoRoutes {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        match self.0 {
            0..=8 => vec![0, 1],
            _ => vec![],
        }
    }
    fn action_id(a: &u8) -> ActionId {
        stable_id(&[5, *a as u64])
    }
    fn apply(&self, a: u8) -> Self {
        TwoRoutes(if a == 0 { self.0 + 1 } else { self.0 + 5 })
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        self.0 == 10
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(self.0.to_le_bytes().to_vec())
    }
}

fn limits(max_states: usize, max_depth: usize) -> Limits {
    Limits {
        max_states,
        max_depth,
    }
}

// ---- hand-counted models ----
#[test]
fn a_ring_of_n_states_closes_with_n_states_and_depth_n_minus_1() {
    for n in [1u32, 2, 5, 17] {
        let r = check(&ring(n, None), &BIG).unwrap();
        assert_eq!(r.verdict, Verdict::NoViolation, "n={n}");
        assert_eq!((r.states, r.depth), (n as usize, n as usize - 1), "n={n}");
        assert_eq!(r.transitions, n as u64);
    }
}

#[test]
fn a_grid_has_the_hand_counted_number_of_states() {
    let g = Grid {
        x: 0,
        y: 0,
        w: 3,
        h: 4,
    };
    let r = check(&g, &BIG).unwrap();
    assert_eq!(r.verdict, Verdict::NoViolation);
    assert_eq!((r.states, r.depth), (4 * 5, 7));
}

#[test]
fn two_states_with_the_same_signature_are_both_visited() {
    // signature() is 0 everywhere; the key tells the four states apart.
    let r = check(&Bits(0, false), &BIG).unwrap();
    assert_eq!((r.states, r.depth), (4, 2));
}

#[test]
fn a_bug_hidden_behind_an_equal_signature_is_still_found() {
    // The violating state (3) has the same signature as the root; a search that dedupes on signature never reaches it.
    let r = check(&Bits(0, true), &BIG).unwrap();
    let Verdict::Violation { path } = r.verdict else {
        panic!("expected a violation, got {:?}", r.verdict)
    };
    assert_eq!(path.len(), 2);
}

#[test]
fn the_root_can_be_the_violation() {
    let r = check(&ring(3, Some(0)), &BIG).unwrap();
    assert_eq!(r.verdict, Verdict::Violation { path: vec![] });
    assert_eq!((r.states, r.depth), (1, 0));
}

// ---- planted bugs and shortest traces ----
#[test]
fn a_bug_planted_at_depth_k_is_found_with_a_trace_of_exactly_k_steps() {
    for k in [1u32, 2, 6, 11] {
        let r = check(&ring(12, Some(k)), &BIG).unwrap();
        let Verdict::Violation { path } = r.verdict else {
            panic!("k={k}: {:?}", r.verdict)
        };
        assert_eq!(path.len(), k as usize, "k={k}");
        assert_eq!(r.depth, k as usize);
    }
}

#[test]
fn the_first_violation_is_a_shortest_one() {
    // 10 = two jumps of 5; the other route needs ten single steps.
    let r = check(&TwoRoutes(0), &BIG).unwrap();
    let Verdict::Violation { path } = r.verdict else {
        panic!("{:?}", r.verdict)
    };
    assert_eq!(path, vec![stable_id(&[5, 1]); 2]);
}

#[test]
fn a_found_path_replays_to_the_violation() {
    let root = LockLease::new();
    let r = check(&root, &BIG).unwrap();
    let Verdict::Violation { path } = r.verdict else {
        panic!("{:?}", r.verdict)
    };
    let replayed = replay(&root, &path).unwrap();
    assert!(replayed.state.violated());
    assert_eq!(replayed.applied, path.len());
}

#[test]
fn a_result_is_the_same_every_time() {
    let a = check(&LockLease::new(), &BIG).unwrap();
    let b = check(&LockLease::new(), &BIG).unwrap();
    assert_eq!(a, b);
}

// ---- refusals ----
#[test]
fn a_model_without_a_state_key_is_refused() {
    assert_eq!(check(&Keyless, &BIG), Err(CheckError::NoStateKey));
}

#[test]
fn a_zero_state_limit_is_refused() {
    assert_eq!(
        check(&ring(2, None), &limits(0, 5)),
        Err(CheckError::NoStateBudget)
    );
}

// ---- limits ----
#[test]
fn a_model_that_never_closes_reports_the_state_limit() {
    let r = check(&Unbounded(0), &limits(50, 10_000)).unwrap();
    assert_eq!(r.verdict, Verdict::StateLimit);
    assert_eq!(r.states, 50);
}

#[test]
fn a_model_that_never_closes_reports_the_depth_limit() {
    let r = check(&Unbounded(0), &limits(10_000, 20)).unwrap();
    assert_eq!(r.verdict, Verdict::DepthLimit);
    assert_eq!((r.states, r.depth), (21, 20));
}

#[test]
fn exactly_as_many_states_as_the_limit_still_closes() {
    assert_eq!(
        check(&ring(5, None), &limits(5, 100)).unwrap().verdict,
        Verdict::NoViolation
    );
    assert_eq!(
        check(&ring(5, None), &limits(4, 100)).unwrap().verdict,
        Verdict::StateLimit
    );
}

#[test]
fn a_depth_limit_that_drops_a_state_concludes_nothing() {
    let g = Grid {
        x: 0,
        y: 0,
        w: 3,
        h: 4,
    };
    assert_eq!(
        check(&g, &limits(1000, 6)).unwrap().verdict,
        Verdict::DepthLimit
    );
    assert_eq!(
        check(&g, &limits(1000, 7)).unwrap().verdict,
        Verdict::NoViolation
    );
}

#[test]
fn a_depth_limit_that_drops_nothing_still_closes() {
    // At depth 4 of a ring of 5 the only successor is the root, already visited.
    let r = check(&ring(5, None), &limits(100, 4)).unwrap();
    assert_eq!(r.verdict, Verdict::NoViolation);
    assert_eq!(
        check(&ring(5, None), &limits(100, 3)).unwrap().verdict,
        Verdict::DepthLimit
    );
}

#[test]
fn a_violation_inside_the_limits_is_reported_even_if_a_limit_is_tight() {
    let r = check(&ring(12, Some(3)), &limits(4, 3)).unwrap();
    assert!(matches!(r.verdict, Verdict::Violation { .. }));
}

// ---- independent oracle ----
/// Naive enumeration, written separately from `check`: grow a set of (key, state) to a fixed point, then work out
/// each state's shortest distance by repeated relaxation. No queue, no parents. A violating state is a sink.
struct Oracle {
    states: usize,
    deepest: usize,
    shortest_violation: Option<usize>,
}

fn oracle<S: Sim>(root: &S) -> Oracle {
    let mut known: BTreeMap<Vec<u8>, (S, usize)> = BTreeMap::new();
    known.insert(root.state_key().unwrap(), (root.clone(), 0));
    loop {
        let mut changed = false;
        let snapshot: Vec<(Vec<u8>, S, usize)> = known
            .iter()
            .map(|(k, (s, d))| (k.clone(), s.clone(), *d))
            .collect();
        for (_, s, d) in snapshot {
            if s.violated() {
                continue;
            }
            for a in s.enabled() {
                let n = s.apply(a);
                let key = n.state_key().unwrap();
                match known.get(&key) {
                    Some((_, old)) if *old <= d + 1 => {}
                    _ => {
                        known.insert(key, (n, d + 1));
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    Oracle {
        states: known.len(),
        deepest: known.values().map(|(_, d)| *d).max().unwrap(),
        shortest_violation: known
            .values()
            .filter(|(s, _)| s.violated())
            .map(|(_, d)| *d)
            .min(),
    }
}

#[test]
fn the_oracle_agrees_on_the_hand_counted_models() {
    let o = oracle(&ring(9, None));
    assert_eq!((o.states, o.deepest), (9, 8));
    let o = oracle(&Grid {
        x: 0,
        y: 0,
        w: 3,
        h: 4,
    });
    assert_eq!((o.states, o.deepest), (20, 7));
}

#[test]
fn the_oracle_and_the_check_agree_on_the_lock_lease_demo() {
    let root = LockLease::new();
    let o = oracle(&root);
    let r = check(&root, &BIG).unwrap();
    let Verdict::Violation { path } = r.verdict else {
        panic!("{:?}", r.verdict)
    };
    assert_eq!(Some(path.len()), o.shortest_violation);
}

#[test]
fn the_oracle_and_the_check_agree_on_the_state_count_when_nothing_violates() {
    for root in [ring(7, None), ring(1, None)] {
        let o = oracle(&root);
        let r = check(&root, &BIG).unwrap();
        assert_eq!(r.verdict, Verdict::NoViolation);
        assert_eq!((r.states, r.depth), (o.states, o.deepest));
    }
    let bits = Bits(0, false);
    let (o, r) = (oracle(&bits), check(&bits, &BIG).unwrap());
    assert_eq!((r.states, r.depth), (o.states, o.deepest));
}

// ---- duplicate action ids, inexact keys, missing keys ----
/// Two actions share an id; the first is safe, the second violates.
#[derive(Clone)]
struct DupIds(bool);
impl Sim for DupIds {
    type Action = bool;
    fn enabled(&self) -> Vec<bool> {
        if self.0 {
            vec![]
        } else {
            vec![false, true]
        }
    }
    fn action_id(_: &bool) -> ActionId {
        7
    }
    fn apply(&self, a: bool) -> Self {
        DupIds(a)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0 as u8])
    }
}

#[test]
fn two_enabled_actions_with_one_id_are_an_error_not_a_verdict() {
    assert!(matches!(
        check(&DupIds(false), &BIG),
        Err(CheckError::DuplicateActionId { id: 7, .. })
    ));
}

/// A counter `n` and a flag `f`. The key leaves `f` out (the bug under test); `text` says whether the text is given.
#[derive(Clone, Debug)]
struct LeakyKey {
    n: u8,
    f: bool,
    text: bool,
}
impl Sim for LeakyKey {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        // The flag changes what is enabled, so an omitted flag is visible to the enabled-actions comparison.
        match (self.n, self.f) {
            (0, _) => vec![0, 1],
            (1, true) => vec![2],
            _ => vec![],
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64 + 100
    }
    fn apply(&self, a: u8) -> Self {
        match a {
            0 => LeakyKey {
                n: 1,
                ..self.clone()
            },
            1 => LeakyKey {
                n: 1,
                f: true,
                ..self.clone()
            },
            _ => LeakyKey {
                n: 2,
                ..self.clone()
            },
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
        self.text.then(|| format!("{self:?}"))
    }
}

#[test]
fn a_key_that_leaves_out_a_field_is_an_error_when_the_enabled_actions_differ() {
    let e = check(
        &LeakyKey {
            n: 0,
            f: false,
            text: false,
        },
        &BIG,
    )
    .unwrap_err();
    let CheckError::InexactKey { differs, .. } = e else {
        panic!("{e:?}")
    };
    assert_eq!(differs, "enabled actions");
}

/// Same, but the omitted field changes nothing that is enabled: only the text can show it.
#[derive(Clone, Debug)]
#[allow(dead_code)] // `f` is read only through `Debug`, which is the point
struct QuietLeak {
    n: u8,
    f: bool,
    text: bool,
}
impl Sim for QuietLeak {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        if self.n == 0 {
            vec![0, 1]
        } else {
            vec![]
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64 + 200
    }
    fn apply(&self, a: u8) -> Self {
        QuietLeak {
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
        self.text.then(|| format!("{self:?}"))
    }
}

#[test]
fn a_key_that_leaves_out_a_field_is_an_error_when_only_the_text_differs() {
    let e = check(
        &QuietLeak {
            n: 0,
            f: false,
            text: true,
        },
        &BIG,
    )
    .unwrap_err();
    let CheckError::InexactKey {
        differs,
        first,
        second,
    } = e
    else {
        panic!("{e:?}")
    };
    assert_eq!(differs, "state text");
    assert!(
        first.contains("f: false") && second.contains("f: true"),
        "{first} / {second}"
    );
}

#[test]
fn without_text_the_same_leak_passes_but_the_result_says_the_key_was_only_partly_checked() {
    let r = check(
        &QuietLeak {
            n: 0,
            f: false,
            text: false,
        },
        &BIG,
    )
    .unwrap();
    assert_eq!(r.verdict, Verdict::NoViolation);
    assert!(!r.text_checked);
}

#[test]
fn a_model_with_text_and_an_exact_key_is_fully_checked() {
    #[derive(Clone, Debug)]
    struct Exact(u8);
    impl Sim for Exact {
        type Action = ();
        fn enabled(&self) -> Vec<()> {
            if self.0 < 3 {
                vec![()]
            } else {
                vec![]
            }
        }
        fn action_id(_: &()) -> ActionId {
            1
        }
        fn apply(&self, _: ()) -> Self {
            Exact(self.0 + 1)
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
        fn state_text(&self) -> Option<String> {
            Some(format!("{self:?}"))
        }
    }
    let r = check(&Exact(0), &BIG).unwrap();
    assert!(r.text_checked && r.verdict == Verdict::NoViolation && r.states == 4);
}

/// Gives no key once `n` reaches 3, so a later state is missing its key.
#[derive(Clone)]
struct LateMissing(u8);
impl Sim for LateMissing {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        if self.0 < 5 {
            vec![()]
        } else {
            vec![]
        }
    }
    fn action_id(_: &()) -> ActionId {
        1
    }
    fn apply(&self, _: ()) -> Self {
        LateMissing(self.0 + 1)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        (self.0 != 3).then(|| vec![self.0])
    }
}

#[test]
fn a_later_state_with_no_key_is_an_error() {
    assert_eq!(check(&LateMissing(0), &BIG), Err(CheckError::NoStateKey));
}

/// `Y` has the key of `X` but violates; `X` is reached first.
#[derive(Clone)]
struct Merged(u8);
impl Sim for Merged {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        if self.0 == 0 {
            vec![1, 2]
        } else {
            vec![]
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64
    }
    fn apply(&self, a: u8) -> Self {
        Merged(a)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        self.0 == 2
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![(self.0 != 0) as u8])
    }
}

#[test]
fn a_violating_state_is_reported_even_when_its_key_was_seen() {
    let r = check(&Merged(0), &BIG).unwrap();
    assert_eq!(r.verdict, Verdict::Violation { path: vec![2] });
}

// ---- second review: duplicates apart, text aggregation, unstable enabled ----
/// Three enabled actions whose ids are 5, 3, 5: the duplicates are not next to each other.
#[derive(Clone)]
struct ApartDups(bool);
impl Sim for ApartDups {
    type Action = u64;
    fn enabled(&self) -> Vec<u64> {
        if self.0 {
            vec![]
        } else {
            vec![5, 3, 5]
        }
    }
    fn action_id(a: &u64) -> ActionId {
        *a
    }
    fn apply(&self, _: u64) -> Self {
        ApartDups(true)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0 as u8])
    }
}

#[test]
fn duplicate_ids_that_are_not_adjacent_are_still_an_error() {
    assert!(matches!(
        check(&ApartDups(false), &BIG),
        Err(CheckError::DuplicateActionId { id: 5, .. })
    ));
}

/// A line of four states whose text is chosen by `mode`.
#[derive(Clone)]
struct Texts(u8, u8);
impl Sim for Texts {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        if self.0 < 3 {
            vec![()]
        } else {
            vec![]
        }
    }
    fn action_id(_: &()) -> ActionId {
        1
    }
    fn apply(&self, _: ()) -> Self {
        Texts(self.0 + 1, self.1)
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
    fn state_text(&self) -> Option<String> {
        match self.1 {
            0 => Some(format!("state {}", self.0)),
            1 => (self.0 != 2).then(|| format!("state {}", self.0)), // one state has none
            2 => Some("same".to_string()),                           // constant
            _ => Some(String::new()),                                // empty
        }
    }
}

#[test]
fn text_is_fully_checked_only_when_every_state_has_text_that_tells_keys_apart() {
    let full = check(&Texts(0, 0), &BIG).unwrap();
    assert!(full.text_checked, "distinct text for every state");
    for (mode, why) in [
        (1, "one state without text"),
        (2, "constant text"),
        (3, "empty text"),
    ] {
        let r = check(&Texts(0, mode), &BIG).unwrap();
        assert_eq!(r.verdict, Verdict::NoViolation, "{why}");
        assert!(!r.text_checked, "{why}");
    }
    // A single state with empty text: nothing else could flag it, so only "empty counts as none" does.
    let lone = check(&Texts(3, 3), &BIG).unwrap();
    assert_eq!(lone.states, 1);
    assert!(!lone.text_checked, "a lone state with empty text");
}

/// Gives an extra action the first time `enabled` is asked about the state, none after: an unstable model.
#[derive(Clone)]
struct Unstable(u8, std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl Sim for Unstable {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        let calls = self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match (self.0, calls % 2) {
            (0, 0) => vec![1, 2],
            (0, _) => vec![1],
            _ => vec![],
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64
    }
    fn apply(&self, a: u8) -> Self {
        Unstable(a, self.1.clone())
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
fn an_enabled_that_changes_between_calls_is_an_error_not_a_dropped_action() {
    let root = Unstable(0, Default::default());
    assert!(matches!(
        check(&root, &BIG),
        Err(CheckError::UnstableEnabled { .. })
    ));
}

/// Two routes to one state; only the second arrival has no text.
#[derive(Clone)]
struct LateNoText(u8, bool);
impl Sim for LateNoText {
    type Action = u8;
    fn enabled(&self) -> Vec<u8> {
        match self.0 {
            0 => vec![1, 2],
            1 | 2 => vec![3],
            _ => vec![],
        }
    }
    fn action_id(a: &u8) -> ActionId {
        *a as u64
    }
    fn apply(&self, a: u8) -> Self {
        LateNoText(a, self.0 == 2)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0.min(3)])
    }
    fn state_text(&self) -> Option<String> {
        // State 3 is reached from 1 (with text) and from 2 (flag set, no text).
        (!self.1).then(|| format!("s{}", self.0.min(3)))
    }
}

#[test]
fn a_state_met_again_without_text_clears_the_fully_checked_flag() {
    let r = check(&LateNoText(0, false), &BIG).unwrap();
    assert_eq!(r.verdict, Verdict::NoViolation);
    assert!(!r.text_checked);
}
