# Exhaustive check of a simulation target

`hairspring test` samples executions. `hairspring check` does something different for a simulation (`sim`) target:
it visits every state the model can reach, within limits you state, and says one of three things.

| Result | Meaning | Exit |
| --- | --- | --- |
| `VIOLATION` | A violating state is reachable. The trace is a shortest one. A bundle file is written and `hairspring replay` on it fails. | 1 |
| `NO VIOLATION within these limits` | The search ran to the end and every reachable state was visited. None violates. | 0 |
| `NOTHING CONCLUDED within these limits` | A limit was reached first. This is not a pass. | 3 |

Exit 2 is an error and no verdict is given: an unknown target, a target with no state key, `--max-states 0`, two
enabled actions with the same `action_id`, a state key the check can show is not exact (below), or a panic in the
model's own code (it is caught and reported as an error; it is never exit 0). A violation whose bundle file cannot be
written is still printed, then the command exits 2 rather than 1, so a violation is never reported as anything softer
than an error.

```
hairspring check pubsub-atomic [--max-states N] [--max-depth N] [--format text|json] [--bundle-dir DIR]
```

Defaults: 1,000,000 states and depth 1,000. Both limits are printed in every result, with the state count, the deepest
level reached and the number of transitions.

## What it does and does not say

- It is about the model, not the real program. A model that leaves something out can pass while the program fails.
- The search is breadth-first, single-threaded and deterministic. The same target and limits give the same result.
- A depth limit that dropped any state means nothing is concluded. A state at the depth limit whose successors were
  all visited already does not count as dropped.
- States are told apart by the model's state key. The counts include the violating state when there is one, and a
  violation can lie one state or one level past a limit: it is found while expanding the last state or level the
  limits allow, and the output says so when it happens.
- The state limit counts distinct states, the start state included. Memory is bounded by it: the check keeps one key
  and one small record per state, plus copies of the states still waiting to be expanded, so memory is at most about
  the limit times the size of one state and its key. Nothing is written to disk.
- A model whose state includes an unbounded counter, such as a clock that only goes up, never closes. The check then
  stops at a limit and says nothing is concluded. It does not abstract anything away. The built-in demos close because
  their models stop time at a fixed maximum (8). That bound is part of the model.
- A violation is reported as soon as any transition leads to a state where `violated()` is true, whether or not that
  state has been seen before.
- Not in this version: symmetry reduction, partial-order reduction, parallel search, spilling to disk, or a checkable
  certificate of completeness.

## What you write for your own model

`sim` targets are models written in Rust. The demo model behind the three built-in targets is in `crates/hairspring-pubsub`,
and [guides/test-logic-with-wasm.md](guides/test-logic-with-wasm.md) shows how to test your own logic on a laptop with the
wasm backend instead. Implement `Sim::state_key`, which returns `Option<Vec<u8>>`. The default returns `None`, so existing models still
compile and `hairspring check` refuses them with a message that names `Sim::state_key`.

```rust
fn state_key(&self) -> Option<Vec<u8>> {
    let mut key = Vec::new();
    key.extend(self.time.to_le_bytes());
    key.push(self.phase as u8);
    // ... every field that affects what happens next
    Some(key)
}
```

The key is not `signature()`. `signature()` steers the random search and may leave things out (the lock-lease demo
keeps the time left on a lease, not the time). The key must hold everything the future depends on:

- two states with equal keys must have the same `enabled()` actions, the same result from `apply` for each, and the
  same `violated()`;
- include time and every counter;
- return the bytes, never a hash, because whole keys are compared and a collision must not hide a state;
- `enabled()` must be deterministic. `hairspring doctor` runs one seeded walk per seed and compares the runs; it
  samples and does not establish determinism.

The check does not trust the key. Every time a key is met again it compares a hash of the sorted enabled action ids,
and of the state's text, with the first state that had that key. A mismatch stops the check with exit 2 and names both
states (each shortened to 300 characters). A hash is enough here because a collision can only miss a warning; the keys
themselves are always compared in full. Two enabled actions with the same `action_id` are also an error, because one of
them could never be explored.

The text comes from the optional `Sim::state_text` hook; a registered target that does not provide it gets its `Debug`
output. If a model gives no text (an empty text counts as none), or its text does not tell apart states with different
keys (a constant text, for example), only the enabled actions are compared, and the result says the key was only partly
checked. If `enabled()` gives different action ids for the same state on two calls, the check
stops with exit 2. Different actions behind the same ids, or an `apply` that is not deterministic, are not detected.

This is a safety net, not a proof:

- a hand-written `Debug` that skips a field hides that field here too;
- a field that changes neither the text nor the enabled actions, but only a later `apply`, is not seen until a state
  differs there;
- text that is not deterministic, such as one printing an unordered map, can cause a false error, never a false pass.

If the key omits something that matters and none of this shows it, the check can still say "no violation within these
limits" when one exists.

## Built-in targets

Measured with the default limits (the state count is as printed by `hairspring check`).

| Target | Result | States | Deepest level |
| --- | --- | --- | --- |
| `pubsub-atomic` | no violation, closes | 27,764 | 17 |
| `pubsub-buggy` | violation, 8 steps | 2,789 when found | 8 |
| `lock-lease` | violation, 8 steps | 354 when found | 8 |

The last two stop at the first violation, so their counts are the states found by then, not the size of the whole
space.
