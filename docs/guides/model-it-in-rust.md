# Model your system in Rust (`sim`)

This guide shows you how to test your own logic on any machine by writing it as a state machine in Rust. You register the
machine in your own binary, and that gives you the whole `hairspring` command line, server, web UI and MCP for it. This is the Rust
route in the README's [route table](../../README.md#which-route-is-yours). The other route that works on any machine is
[WebAssembly](test-logic-with-wasm.md).

You need Rust 1.96 or newer ([rustup](https://rustup.rs)) and a clone of this repository. The crates aren't on
crates.io, so your project depends on the clone by path. The example is complete. Two workers each add 1 to a shared
counter by reading it and writing back the value plus 1, and the property fails when an update is lost.

```toml
# Cargo.toml
[package]
name = "my-system"
version = "0.1.0"
edition = "2021"

[dependencies]
hairspring-core = { path = "../hairspring/crates/hairspring-core" }
hairspring-engine = { path = "../hairspring/crates/hairspring-engine" }
hairspring-cli = { path = "../hairspring/crates/hairspring-cli" }
```

```rust
// src/main.rs
use hairspring_core::{stable_id, ActionId, Sim};
use hairspring_engine::erased::Registry;

#[derive(Clone, Debug)]
struct Counter {
    shared: u8,
    read: [Option<u8>; 2],
    done: [bool; 2],
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Read(usize),
    Write(usize),
}

impl Counter {
    fn new() -> Self {
        Counter { shared: 0, read: [None; 2], done: [false; 2] }
    }
}

impl Sim for Counter {
    type Action = Action;

    fn enabled(&self) -> Vec<Action> {
        let mut actions = Vec::new();
        for worker in 0..2 {
            if self.done[worker] {
                continue;
            }
            actions.push(if self.read[worker].is_none() { Action::Read(worker) } else { Action::Write(worker) });
        }
        actions
    }

    fn action_id(action: &Action) -> ActionId {
        match *action {
            Action::Read(w) => stable_id(&[0, w as u64]),
            Action::Write(w) => stable_id(&[1, w as u64]),
        }
    }

    fn apply(&self, action: Action) -> Self {
        let mut next = self.clone();
        match action {
            Action::Read(w) => next.read[w] = Some(self.shared),
            Action::Write(w) => {
                next.shared = self.read[w].unwrap_or(0) + 1;
                next.done[w] = true;
            }
        }
        next
    }

    fn signature(&self) -> u64 {
        stable_id(&[self.shared as u64, self.done[0] as u64, self.done[1] as u64])
    }

    fn violated(&self) -> bool {
        self.done == [true, true] && self.shared != 2
    }
}

fn main() -> std::process::ExitCode {
    let registry = Registry::new().with("counter", "two workers add 1 to a shared counter", Counter::new);
    hairspring_cli::main_with(registry)
}
```

Each method has one job:

- `enabled` lists what could happen next, in a deterministic order.
- `action_id` gives each action a stable id. Never use a list index.
- `apply` is pure and returns the next state.
- `signature` returns a number that stands for the state in an abstract way. Hairspring uses it as a measure of how much of
  the state space the exploration has covered, so two states that matter in the same way can share a value.
- `violated` is the property. It returns true when the state is bad.

The system type must be `Clone + Debug + Send + Sync + 'static`, and the action type must be `Copy + Debug`. `Registry::with` takes three things: a name, a description and a function that makes a new model. In the example that
function is `Counter::new`.

Clone this repository next to your project, in a folder called `hairspring`, because the paths in `Cargo.toml` are
`../hairspring/crates/...` (`git clone https://github.com/spiculedata/hairspring ../hairspring`). Then run
`cargo run -- test counter --seed 1`.
It prints `FAILED counter (sim)` with a four-step trace (read, read, write, write), writes a bundle, and exits 1. Your
binary has only the targets you register, so the built-in demos aren't in it. The model in
[`crates/hairspring-pubsub`](../../crates/hairspring-pubsub) is a larger example.

## Going further

`hairspring check` visits every state your model can reach (not in v0.1-RC2). It needs your model to implement `Sim::state_key`,
and it refuses a target that doesn't. See [check.md](../check.md).
