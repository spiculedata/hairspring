<h1 align="center">Hairspring</h1>
<p align="center"><strong>Deterministic simulation testing you can run on your laptop and your own servers.</strong></p>
<p align="center">
  <img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue">
  <img alt="Status: experimental" src="https://img.shields.io/badge/status-experimental-orange">
  <img alt="CLI, sim and wasm backends: macOS and Linux" src="https://img.shields.io/badge/CLI%20and%20sim%2Fwasm-macOS%20%7C%20Linux-lightgrey">
  <img alt="Process backend: Linux x86-64 only" src="https://img.shields.io/badge/process%20backend-Linux%20x86--64%20only-lightgrey">
</p>

Some bugs only fail sometimes. Two threads touch the same data in an unlucky order, a message is delivered twice, or a
timer fires at the wrong moment. You run the test again and it passes.

Hairspring is an open-source tool for finding those bugs and making them happen again. It runs your system many times, each
time with a different but repeatable order of events. This is called **deterministic simulation testing**, and it's inspired
by the way FoundationDB and TigerBeetle test their databases.

Every run starts from a number called a **seed**, and as long as nothing else has changed, the same seed gives you the same run. When one fails, Hairspring
**shrinks** it to the fewest steps that still fail in the same way. It saves those steps in a small file called a **bundle**,
which you can replay whenever you like.

Hairspring is experimental. It runs on your laptop or your own servers.

Here is one of the built-in demos, a message consumer that can apply the same message twice:

```text
$ hairspring test pubsub-buggy --seed 5
hairspring: exploring pubsub-buggy (seed 5)
FAILED  pubsub-buggy (sim)
  invariant violated; shrunk from 23 to 8 steps
  steps (8):
      1. Deliver(1, 0)
      2. Tick
      3. Tick
      4. Deliver(0, 0)
      5. Step(1)
      6. Step(0)
      7. Step(1)
      8. Step(0)
  bundle:
    hairspring-bundle v2
    seed=5
    build=0.1.0
    target=pubsub-buggy
    backend=sim
    path=aa28ac6355e750e5,81d23fd7003c2305,81d23fd7003c2305,5b2a969b42d238a4,80237c8667fadf86,cf21924e7b0ff7c7,80237c8667fadf86,cf21924e7b0ff7c7
  bundle written: .hairspring/bundles/pubsub-buggy-3893b41f.hairspring  (replay with `hairspring replay .hairspring/bundles/pubsub-buggy-3893b41f.hairspring`)
$ hairspring replay .hairspring/bundles/pubsub-buggy-3893b41f.hairspring   # exits 1 while the bug exists
```

<p align="center"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ui/failure-confirmation-dark.png">
  <img src="docs/images/ui/failure-confirmation-light.png" alt="The failure page for pubsub-buggy: a minimal 8-step reproduction of a duplicate-delivery bug, with Replay, Download bundle and a Confirmation section that reads Candidate, no checks recorded" width="760">
</picture></p>

You can use Hairspring from the command line, a [web UI](docs/web-ui.md), a REST API, an MCP server for AI agents, a
[GitHub Action](docs/ci.md) or a Claude Code plugin. It keeps its results in SQLite on your own machine. Teams can use
PostgreSQL and spread the work over several machines.

## Which route is yours?

It depends on the machine you have and what you want to test.

| You have | You want to test | Do this | Status |
|---|---|---|---|
| A Mac (Apple silicon) or a Linux x86-64 laptop | The demos, to see what Hairspring does | [Quick start](#quick-start): a download that takes about a minute | Works |
| A Mac or Linux laptop | Your own logic | Write it as a [WebAssembly module](docs/guides/test-logic-with-wasm.md) (`wasm`) or [model it in Rust](docs/guides/model-it-in-rust.md) (`sim`) | `wasm` working; `sim` stable core |
| A Mac or Linux laptop with Python 3.12 or newer | Your own `asyncio` code | [Test Python async code](docs/python-asyncio.md) with the Python SDK. You don't need the `hairspring` command | Experimental. It is outside the support matrix and we have published no results |
| A Linux x86-64 machine with hardware performance counters (bare metal, or a virtual machine that passes them through) | A real, unmodified Linux program, with [Hermit](https://github.com/facebookexperimental/hermit) | [Is my machine suitable?](docs/guides/is-my-machine-suitable.md), then the [quickstart](docs/quickstart.md) | Experimental. Languages: [support matrix](docs/support-matrix.md) |
| A bare-metal Intel x86-64 machine running FreeBSD 15.2 | A real, unmodified Linux program, in a small virtual machine (the `dhyve` backend) | [The set-up page](packaging/dhyve/README.md) | Experimental. It is outside the support matrix and we have published no results. You can't follow the page to the end yet, because no release has the files it needs |

**If you have a Mac**, you can't test an unmodified Linux program on it, even with Docker Desktop, because macOS can't run
Hermit or the `dhyve` backend. Everything else works: the command line, the web UI, `sim` and `wasm` targets,
the Python async route, and the SDKs.

We haven't tried AMD processors with Hermit or with `dhyve`, so we don't know whether they work.

Hermit is an open-source tool from Meta that controls how a Linux program's threads are scheduled. Hairspring uses its own fork,
[spiculedata/hermit](https://github.com/spiculedata/hermit), forked from
[rrnewton/hermit](https://github.com/rrnewton/hermit) and pinned in [`scripts/hermit.pin`](scripts/hermit.pin).

## Quick start

**Option A: download the release binary** (Apple silicon Mac or Linux x86-64). The current
pre-release is [v0.1-RC2](https://github.com/spiculedata/hairspring/releases/tag/v0.1-RC2). On a Mac:

```bash
curl -fsSLO https://github.com/spiculedata/hairspring/releases/download/v0.1-RC2/hairspring-macos-arm64
curl -fsSLO https://github.com/spiculedata/hairspring/releases/download/v0.1-RC2/SHA256SUMS
grep macos SHA256SUMS | shasum -a 256 -c          # must print: hairspring-macos-arm64: OK
chmod +x hairspring-macos-arm64
mkdir -p ~/.local/bin && mv hairspring-macos-arm64 ~/.local/bin/hairspring
export PATH="$HOME/.local/bin:$PATH"              # skip if ~/.local/bin is already on your PATH
hairspring --version                              # hairspring 0.1.0 (c2687b8 2026-11-05)
```

On Linux x86-64, download `hairspring-linux-x86_64` instead and check it with `grep linux SHA256SUMS | sha256sum -c`. The
checksum tells you the download isn't damaged. It doesn't prove who built the file. The web UI is included.

**Option B: build from source**, which takes several minutes. You need `git`, `make`, Rust 1.96 or newer
([rustup](https://rustup.rs) will install it), and a C compiler and linker. On a Mac those come with the Xcode command line
tools; on Debian and Ubuntu, install `build-essential`.

`make ui` builds the web UI and also needs npm with Node.js 20.19 or newer (or 22.12 or newer). It may warn you about
vulnerabilities in build tools, which doesn't stop the build. If you skip `make ui`, everything else still works, but the
server shows a placeholder page where the web UI would be.

```bash
git clone https://github.com/spiculedata/hairspring && cd hairspring
make ui
cargo build --release -p hairspring-cli
export PATH="$PWD/target/release:$PATH"
```

A source build can have features that the release doesn't. At the moment these include `hairspring check` and the
`INCONCLUSIVE` result described below. [docs/upgrading.md](docs/upgrading.md) has the full list.

**Then try the demos:**

```bash
hairspring targets                           # the built-in demos
hairspring test pubsub-buggy --seed 5        # has a bug in it: prints FAILED and exits 1
hairspring test pubsub-atomic --seed 5       # the fixed version: PASSED, exits 0
hairspring doctor                            # does each demo give the same run for the same seed?
hairspring serve                             # web UI, REST API and MCP at http://127.0.0.1:7878; Ctrl-C stops it
```

**The first test is meant to fail.** That demo has a bug in it, so `FAILED` and exit code 1 are what you should see.

`hairspring serve` keeps running until you stop it, so open a second terminal for anything else. If port 7878 is taken, add
`--addr 127.0.0.1:PORT` with another port. When you're ready for more,
[Your first run](https://github.com/spiculedata/hairspring/wiki/Your-First-Run) in the wiki goes through all this more slowly.

### Exit codes

| Exit | Meaning |
|---|---|
| 0 | Passed: none of the trials that ran failed |
| 1 | A property was violated: a failure was found |
| 2 | An error: a bad command, or nothing could be tested |
| 3 | Inconclusive: nothing failed, but the run is not a pass (not in v0.1-RC2) |
| 130 | You pressed Ctrl-C, and the run was cancelled |

`hairspring doctor --process-backend` also exits 4 when the machine cannot run the `process` backend.

`hairspring replay` and `hairspring confirm` answer a different question: does this failure come back?

| Exit | Meaning for `replay` and `confirm` |
|---|---|
| 0 | The failure did **not** come back on the machine it was recorded on |
| 1 | The failure came back |
| 2 | An error |
| 3 | Inconclusive: the failure did not come back but the environment has changed, or a check could not run. This does not mean the bug is fixed |

### What PASSED, FAILED and INCONCLUSIVE mean

- **FAILED**: Hairspring found a run that breaks one of your rules (a *property*) and saved a bundle of it.
- **PASSED**: none of the trials that ran failed. There could still be a bug that those trials didn't hit. The report tells
  you how often a failure could still be happening, and after only two trials that is as much as 77.64% of the time.
- **INCONCLUSIVE**: nothing failed, but you can't call it a pass. At least one trial gave no answer, perhaps because it timed
  out, or Hairspring didn't get through all the seeds you asked for. v0.1-RC2 prints `PASSED` in these cases, while a build
  of `main` prints `INCONCLUSIVE` and exits 3.

**What counts as a failure in your own program?** You decide, and how you say so depends on the kind of target:

- `process`: the program exits with a non-zero code, prints a line starting `HAIRSPRING_VIOLATION:`, or breaks a property you
  declared with an SDK. A timeout counts as inconclusive unless you set `hang_is_violation = true`.
- `wasm`: the module calls `fail`, returns non-zero from `run`, traps, or goes over its step budget.
- `sim`: your `violated()` method returns true.

So a program that prints an error and still exits 0 has passed, as far as Hairspring can tell.

## Test your own system

**On any machine: WebAssembly (`wasm`) or Rust (`sim`).** With `wasm`, you write the part you want
to test as a WebAssembly module, and it asks Hairspring to make every decision that could go differently from run to run.
[The WebAssembly guide](docs/guides/test-logic-with-wasm.md) has a complete example in one file, with no toolchain to install.
With `sim`, you model your system as a state machine in Rust. [The Rust guide](docs/guides/model-it-in-rust.md) has a
complete example you can copy and build.

**A real Linux program (`process`, Linux x86-64 only; or the experimental FreeBSD route above).** Describe it in `hairspring.toml`:

```toml
[target.checkout]
kind = "process"
command = ["/opt/app/bin/checkout", "--self-test"]   # fails by exit code, or prints HAIRSPRING_VIOLATION: ...
trial_timeout_secs = 120
# Optional scheduling strategy; see `hairspring init` for the options (chaos, max_timeslice_ns, skid_margin, heuristic).
[target.checkout.budget]
max_trials = 100
```

If you want a program to report on several named properties, use one of the SDKs, for [C](docs/c-sdk.md), [Go](sdks/go/README.md), [Rust](docs/rust-sdk.md), [Python](docs/python-sdk.md),
[Java](docs/java-sdk.md) or [.NET](docs/dotnet-sdk.md). They all use the same
[event protocol](docs/guest-protocol.md). The [support matrix](docs/support-matrix.md) says which languages passed our
acceptance test, and on what. These guides will help:
[building what a `process` target runs](docs/guides/build-a-linux-executable.md),
[testing a service](docs/guides/testing-a-service.md) and
[is my machine suitable?](docs/guides/is-my-machine-suitable.md).

## More you can do

- **Measure how often a failure happens.** `hairspring test checkout --sweep --trials 1000 --seed 1` runs all the trials
  instead of stopping at the first failure. See [measure a failure rate](docs/guides/measure-a-failure-rate.md).
- **Check that a failure is real.** `hairspring confirm <run-or-failure-id>` runs the seed again and replays its bundle. It
  works for `process` targets only. See [confirming a failure](docs/determinism.md#confirming-a-failure).
- **Try every state.** `hairspring check` visits every state a `sim` target can reach. It isn't in v0.1-RC2. See
  [docs/check.md](docs/check.md).
- **Use the web UI.** `hairspring serve` starts it. Until you set up tokens, only your own machine can connect. See
  [docs/web-ui.md](docs/web-ui.md).
- **Test a Dapr service.** [`hairspring-dapr`](crates/hairspring-dapr) stands in for the Dapr sidecar. It has a state store
  and publishing, and it can deliver messages more than once and inject faults. It doesn't do bindings, secrets, actors,
  workflows or gRPC. See [`examples/dapr-orders`](examples/dapr-orders).
- **Run a server for your team.** `docker compose up --build -d` starts PostgreSQL, a server and two workers. First put
  `HAIRSPRING_DB_PASSWORD`, `HAIRSPRING_ADMIN_TOKEN` and `HAIRSPRING_WORKER_TOKEN` in `.env`, as `.env.example` shows, and
  make each token at least 16 characters long. The image doesn't include Hermit, and you should put TLS in front of the
  server. See [docs/deploy.md](docs/deploy.md) and [SECURITY.md](SECURITY.md).

## For AI agents (MCP)

An AI agent can use Hairspring through MCP. For Claude Code, run `claude mcp add hairspring -- hairspring mcp`. Over HTTP, use
`POST /mcp`. There are 13 tools, including `list_targets`, `start_run`, `get_failure` and `replay_bundle`. Text that comes
from the program you're testing is cleaned up and marked as untrusted before the agent sees it. See [`integrations/claude-code`](integrations/claude-code).

## Backends: how much determinism do you get?

| Backend | You provide | Determinism | Runs on | Status |
|---|---|---|---|---|
| **`sim`** | A state machine implementing the `Sim` trait (Rust) | Total: the state is plain data | macOS, Linux | Stable core |
| **`wasm`** | A WebAssembly module using `hairspring.choose/rand/fail` imports | Total for the guest (fuel and memory limits) | macOS, Linux | Working |
| **`process`** | An unmodified Linux program, under Hermit | Exploration by scheduler seed; failures reproduce exactly | Linux x86-64 with hardware counters | Experimental |
| **`dhyve`** | An unmodified Linux program, in a small virtual machine | Designed so that the same seed gives the same run, but we have published no results | Bare-metal Intel x86-64, FreeBSD 15.2 | Experimental, off by default, outside the support matrix |

[docs/determinism.md](docs/determinism.md) says what we measured, and on which machine. The
[support matrix](docs/support-matrix.md) lists the languages that passed our acceptance test, each on one configuration.
Python and .NET are not supported on this build, and we haven't tested languages that aren't listed, such as Node.js. An
earlier run on one Intel Xeon host found a duplicate-delivery bug in an unmodified Python Dapr consumer, but that result is
not part of the support matrix.

## Limitations

- **It's experimental.** The APIs and the bundle format will change.
- **It can't control real programs on macOS**, and there is no supported way to replay one exactly there.
- **It tests one machine at a time.** It doesn't simulate several machines or the network between them, and it isn't a
  general-purpose deterministic hypervisor.
- **Hermit is a young project that we don't control.** Review the pinned fork before you run it on anything important. A
  program runs roughly ten times slower under it.
- **Your machine can affect the result.** Under Hermit, a program can read files and settings from the host, and if those
  change, so can the run. `hairspring doctor` looks for this but can miss it, so check several seeds.
- **Remote workers and the database don't encrypt their connections.** Use a private network or a TLS proxy.
- **Large files are kept in the database.** There is no S3 storage yet.

## Getting started and getting help

If you're new here, start with the [wiki](https://github.com/spiculedata/hairspring/wiki), which is the beginner's guide. The
[project page](https://spiculedata.github.io/hairspring/) gives you a short tour, and [docs/README.md](docs/README.md) lists all
the reference documents. This README and `docs/` describe the `main` branch, which can be ahead of the current pre-release,
v0.1-RC2. [docs/upgrading.md](docs/upgrading.md) explains how to tell which build you have.

If you have a question or find a bug, [open an issue](https://github.com/spiculedata/hairspring/issues/new/choose). Please
include the output of `hairspring --version` and `uname -a`, and of `hairspring doctor --process-backend` if you're using
Hermit. For a security problem, please don't open an issue. [SECURITY.md](SECURITY.md) tells you how to report it privately.

If you'd like to contribute, [CONTRIBUTING.md](CONTRIBUTING.md) explains how. We write tests first, keep commits small, and run
`make lint test` before opening a pull request.

## Acknowledgements

Inspired by FoundationDB's simulation testing, TigerBeetle's VOPR, Antithesis, and the record/replay work of
`rr` and Hermit. Hairspring is an independent open-source project and is not affiliated with any of them.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Contributions are accepted under the same licence with a
Developer Certificate of Origin sign-off; see [CONTRIBUTING.md](CONTRIBUTING.md).
