# Dapr orders example

A consumer that must apply each order exactly once, tested against a simulated Dapr sidecar that injects duplicate
deliveries, reordering and app crashes from a seed. It runs on a Mac or on Linux, with Python 3 and a Rust toolchain.
The wiki page [Example: Dapr orders](https://github.com/spiculedata/hairspring/wiki/Example-Dapr-orders) walks through it.

| File | Purpose |
|---|---|
| `buggy_app.py` | Deduplicates with an in-memory set: breaks when the app restarts between a delivery and its redelivery |
| `fixed_app.py` | Deduplicates with a first-write-wins marker in the state store: survives restarts |
| `scenario.toml` | Workload and fault plan for `hairspring-dapr-sim` |

## Run it

The simulator, `hairspring-dapr-sim`, is not in the release binaries. Build it once, from the root of the repository:

```bash
cargo build --release -p hairspring-dapr        # target/release/hairspring-dapr-sim
cd examples/dapr-orders
```

Run the buggy app directly (no Hermit, so faults are seeded but thread timing is not). Seed 1 fails and seed 2 passes:

```bash
../../target/release/hairspring-dapr-sim --scenario scenario.toml --seed 1 -- python3 buggy_app.py
# HAIRSPRING_VIOLATION: order 1 was applied 2 times        (exit status 1)
../../target/release/hairspring-dapr-sim --scenario scenario.toml --seed 2 -- python3 buggy_app.py
# hairspring-dapr-sim: ok (seed 2): 4 delivered, 1 redelivered, 0 crashes        (exit status 0)
```

Seed 3 also passes for the buggy app, so it is a poor first choice. Seeds 1, 4, 5, 6, 9 and 10 fail and seeds 2, 3, 7, 8,
11 and 12 pass. The fixed app passes seeds 1 to 8: swap `fixed_app.py` into the command. The same seed always gives the
same answer, because the fault plan is seeded; that does not make the app's own thread timing repeatable without Hermit.

## Under Hermit (Linux x86-64)

To let Hairspring explore seeds under Hermit, put a target in `hairspring.toml`. This was not run for this page. The
result with this example (a duplicate delivery found under Hermit, recorded in
[docs/determinism.md](../../docs/determinism.md)) was an earlier run on one machine. Python is not supported on this
build: the [support matrix](../../docs/support-matrix.md) records that its probe program did not complete under Hermit,
so this example is not covered by the matrix.

    [target.orders-buggy]
    kind = "process"
    cwd = "/path/to/examples/dapr-orders"
    command = ["/path/to/hairspring-dapr-sim", "--scenario", "scenario.toml", "--", "/usr/bin/python3", "buggy_app.py"]
    [target.orders-buggy.budget]
    max_trials = 40

Then run `hairspring test orders-buggy`. The Hermit backend sets `HAIRSPRING_SEED` to each trial seed, which the simulator
uses to draw its faults.
