# Documentation index

This page lists every page in `docs/`, grouped by who it is for. If you're new, read the project [README](../README.md) first,
and then the [quick start](quickstart.md). The project wiki has a beginner's guide that goes more slowly.

## Which route is yours?

Hairspring can run your tests in different ways, and which one you can use depends on your machine. Pick the line that fits.

| You have | You want to test | Do this | Status |
|---|---|---|---|
| A Mac (Apple silicon) or a Linux x86-64 laptop | The demos, to see what Hairspring does | [Quick start](../README.md#quick-start): a download that takes about a minute | Works |
| A Mac or Linux laptop | Your own logic | Write it as a [WebAssembly module](guides/test-logic-with-wasm.md) (`wasm`) or [model it in Rust](guides/model-it-in-rust.md) (`sim`) | `wasm` working; `sim` stable core |
| A Mac or Linux laptop with Python 3.12 or newer | Your own `asyncio` code | [Test Python async code](python-asyncio.md) with the Python SDK. You don't need the `hairspring` command | Experimental. It is outside the support matrix and we have published no results |
| A Linux x86-64 machine with hardware performance counters (bare metal, or a virtual machine that passes them through) | A real, unmodified Linux program, with [Hermit](https://github.com/facebookexperimental/hermit) | [Is my machine suitable?](guides/is-my-machine-suitable.md), then the [quickstart](quickstart.md) | Experimental. Languages: [support matrix](support-matrix.md) |
| A bare-metal Intel x86-64 machine running FreeBSD 15.2 (we haven't tried AMD) | A real, unmodified Linux program, in a small virtual machine (the `dhyve` backend) | [the set-up page](../packaging/dhyve/README.md) | Experimental. It is outside the support matrix and we have published no results. It needs v0.1-RC3 or later |

## Using Hairspring

- [quickstart.md](quickstart.md): installs Hermit, does a first run of a program under it, and shows you how to read the output, confirm a failure and replay it.
- [guides/is-my-machine-suitable.md](guides/is-my-machine-suitable.md): how to check whether your machine can run the `process` backend.
- [guides/model-it-in-rust.md](guides/model-it-in-rust.md): shows you how to write your own logic as a Rust model and explore it on any machine.
- [guides/measure-a-failure-rate.md](guides/measure-a-failure-rate.md): shows you how to run a sweep and read the count, from the command line, over HTTP and over MCP.
- [guides/test-logic-with-wasm.md](guides/test-logic-with-wasm.md): shows you how to test your own logic on any machine with the `wasm` backend.
- [check.md](check.md): explains the exhaustive check of a `sim` target, and what it can and can't tell you.
- [web-ui.md](web-ui.md): a tour of the web UI that `hairspring serve` starts, with a reference for each page.
- [support-matrix.md](support-matrix.md): which languages have passed the acceptance test under Hermit, and on exactly what they ran.
- [determinism.md](determinism.md): the evidence: what we measured about determinism, and what we didn't.
- [experimental-bugs.md](experimental-bugs.md): `hairspring bugs`, which shows each way a run failed once. Experimental.
- [experimental-commands.md](experimental-commands.md): `hs-run` and `hs-choose`, which mix your own test commands by the seed. Experimental.

## Bringing a real program

- [guides/build-a-linux-executable.md](guides/build-a-linux-executable.md): how to build a program so that a `process` target can run it.
- [guides/testing-a-service.md](guides/testing-a-service.md): how to test a service, not only a program that exits.
- [showcase-go-sql-cancel-race.md](showcase-go-sql-cancel-race.md): a worked experiment on a known Go bug, with counts and what they don't show.
- [showcase-glibc-lost-wakeup.md](showcase-glibc-lost-wakeup.md): a worked experiment that stopped before its counted runs. The page says why.
- [showcase-sqlite-wal-reset.md](showcase-sqlite-wal-reset.md): an assisted reproduction of a known SQLite bug, and what we didn't achieve.

## Writing programs that report to Hairspring (SDK users)

- [guest-protocol.md](guest-protocol.md): the event protocol (version 1, frozen) that every SDK uses.
- [c-sdk.md](c-sdk.md), [rust-sdk.md](rust-sdk.md), [python-sdk.md](python-sdk.md), [java-sdk.md](java-sdk.md) and
  [dotnet-sdk.md](dotnet-sdk.md): one page for each SDK.
- [../sdks/go/README.md](../sdks/go/README.md): the Go SDK, which has no page here.
- [python-asyncio.md](python-asyncio.md): experimental support for exploring `asyncio` programs. The support matrix doesn't cover it.

## Running a server for a team (operators)

- [deploy.md](deploy.md): covers the server, tokens, workers and PostgreSQL, and how to keep it running and back it up.
- [upgrading.md](upgrading.md): how to tell which build you have, what differs between the pre-release and `main`, and how to upgrade and uninstall.
- [ci.md](ci.md): how to run `hairspring test` on every push, with the GitHub Action and the JUnit and SARIF reports.
- [api.md](api.md) and [ndjson.md](ndjson.md): the HTTP API reference, and the format that lists one object per line.
- [../SECURITY.md](../SECURITY.md): the threat model, the known limits, and how to report a vulnerability.
- [supply-chain.md](supply-chain.md): what the project depends on, and what it pins.

## The experimental FreeBSD route (dhyve)

Read the first lines of each page. This route is experimental, it's off by default, and it isn't in the support matrix.

- [../packaging/dhyve/README.md](../packaging/dhyve/README.md): one ordered path from a bare machine to a first run, and then to your own program.
- [experimental-dhyve-backend.md](experimental-dhyve-backend.md): the reference for what the backend does and doesn't do.
- [dhyve-internals.md](dhyve-internals.md): for maintainers: how the backend works inside.
- [experimental-compose.md](experimental-compose.md): testing a Docker Compose project: which keys are taken, how to pack the project into one file, and how to run it on the dhyve backend.

## Contributing and maintaining

- [../CONTRIBUTING.md](../CONTRIBUTING.md): how to set up a checkout, run the checks and open a pull request.
- [testing.md](testing.md): how to run each group of tests, and what each one covers.
- [architecture.md](architecture.md): how the crates and the server fit together, with notes on the storage design.
- [risk-tiers.md](risk-tiers.md): what each kind of change needs before it can merge.
- [quality.md](quality.md): the quality dashboard, for maintainers.
- [ai-workflows.md](ai-workflows.md) and [security/SECURITY-AI.md](security/SECURITY-AI.md): what AI agents may do in this repository.
- [../AGENTS.md](../AGENTS.md) and [../CLAUDE.md](../CLAUDE.md): instructions for AI coding agents. You can ignore them.
- [design/SPEC.md](design/SPEC.md) and [design/PLAN.md](design/PLAN.md): early design papers that we've kept for history. They aren't a roadmap.
