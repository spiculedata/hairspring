# Run an unmodified Linux program (the `process` backend)

This page is for a Linux x86-64 machine with hardware performance counters. It takes you from nothing to running an
unmodified Linux program under Hermit with Hairspring, confirming what it finds and replaying it. It also covers
`hairspring gc`. If you're on a Mac, or you only want to try Hairspring, start with the
[README](../README.md#which-route-is-yours), because the `sim` and `wasm` backends don't need any of the Hermit steps. If
you have a bare-metal Intel machine running FreeBSD 15.2, there's an experimental route that doesn't use Hermit:
[packaging/dhyve/README.md](../packaging/dhyve/README.md). [web-ui.md](web-ui.md) describes the web UI,
[ci.md](ci.md) explains how to run Hairspring in CI, and [api.md](api.md) covers the HTTP API.

These guides cover this route: [is my machine suitable?](guides/is-my-machine-suitable.md), [building what a `process` target
runs](guides/build-a-linux-executable.md), [testing a service](guides/testing-a-service.md) and [measuring a failure
rate](guides/measure-a-failure-rate.md).

Hermit is an open-source tool from Meta that controls how a Linux program's threads are scheduled. Hairspring builds its own fork,
`spiculedata/hermit`, forked from `rrnewton/hermit` and pinned in `scripts/hermit.pin`.

This page describes what the scripts and commands do. It doesn't say how often a bug is found or how fast a run is,
because both depend on your machine and your program. [determinism.md](determinism.md) says what we measured, and where.

## What you need

| Need | Why | How to check |
|---|---|---|
| Linux on x86-64, bare metal or a VM that passes the CPU's performance counters through | Hermit counts hardware events to schedule threads deterministically. Apple silicon and macOS cannot run it. We haven't tried ordinary cloud VMs and containers, and they often don't expose the counters | `bash scripts/install-hermit.sh check` |
| `kernel.perf_event_paranoid` low enough for your user (or run as root) | Opening a hardware counter | same |
| `kernel.yama.ptrace_scope` of 0 or 1 (or run as root; 2 needs root, 3 disables tracing) | Hermit traces the program | same |
| Linux 6.9 or newer (recommended) | Older kernels take a slower ptrace path. That doesn't affect schedules, but it may affect timeouts | same (reported as a note) |
| To build Hermit: `git`, a C compiler, `pkg-config`, `libunwind` and `liblzma` development files, and [rustup](https://rustup.rs) | You build Hermit from source, from a pinned fork and commit. There is no binary download | `bash scripts/install-hermit.sh install --dry-run` |
| To build the `hairspring` CLI from source: a stable Rust toolchain, 1.96 or newer (`rustup` keeps it current), and a C compiler and linker (`build-essential` on Debian/Ubuntu, the Xcode command line tools on macOS). With `--with-ui`, also Node.js 20.19 or newer (or 22.12 or newer) with npm, which the web UI's build tools (Vite and rolldown) require. The first build compiles a few hundred crates and can take several minutes. Or download a release binary | | `bash scripts/install.sh --dry-run` |

The scripts never use `sudo`, never change a kernel setting and never install system packages. When a setting is in
the way, they name it and leave the decision to you. Lowering a security setting is a trade-off, and it's for whoever owns
the machine to make.

The measurements behind this project ran Hermit as root. We haven't tested running it as an unprivileged user.

We've tested only one CPU, the Intel Xeon host named in the [support matrix](support-matrix.md). We haven't tried other
Intel parts, newer or older, or any AMD parts. On such a machine, `hairspring doctor --process-backend` can tell you that
the prerequisites are met, but that doesn't mean we've tested the machine.

## Install

From a checkout of this repository:

```bash
# 1. Can this machine run Hermit at all? Read-only; exit 0 = yes, 1 = no, with the reasons listed.
bash scripts/install-hermit.sh check

# 2. Build the pinned Hermit from source and install it (default prefix ~/.local/share/hairspring/hermit).
#    --install-toolchain lets the script run 'rustup toolchain install nightly-2026-07-12' for you; without it a missing
#    toolchain is an error that prints the command.
bash scripts/install-hermit.sh install --install-toolchain

# 3. Build the hairspring CLI from this checkout (cargo build --release --locked) and install it to ~/.local/bin.
bash scripts/install.sh

# Or, instead of 3, download a release binary. The sha256 is checked against the release's SHA256SUMS before anything
# is installed.
bash scripts/install.sh --version v0.1-RC3

# 4. Tell Hairspring which Hermit to use, and check the whole picture in one place.
export HAIRSPRING_HERMIT="$HOME/.local/share/hairspring/hermit/bin/hermit"
hairspring doctor --process-backend
```

If you downloaded a binary by hand, fetch it and `SHA256SUMS` from the release page and check the one file you have.
`sha256sum -c SHA256SUMS` on its own fails if you didn't download both binaries, so pick out your line:

```bash
grep hairspring-linux-x86_64 SHA256SUMS | sha256sum -c      # Linux
grep hairspring-macos-arm64 SHA256SUMS | shasum -a 256 -c   # macOS
```

`hairspring --version` (or `-V`) prints one line. It has the crate version, then the commit the binary was built from and
that commit's date, for example `hairspring 0.1.0 (f819c1a 2026-10-24)`. Two builds with the same crate version can
differ, so quote the whole line in a bug report. [Versions, upgrades and uninstalling](upgrading.md#which-build-do-i-have) explains where the commit comes from. If a script needs only the version, it can take the second word.

The Hermit installer pins and verifies the following. The pins are all in one file, `scripts/hermit.pin`, which the
installer reads and refuses to run without:

- the project's fork (`github.com/spiculedata/hermit`, forked from `rrnewton/hermit`) at one commit, checked after checkout;
- the replay patch (`examples/glibc-condlock/experiment/patches/hermit-25781c5-replay-backport.diff`) by sha256 before
  anything is cloned, and that it applies;
- the Rust toolchain `nightly-2026-07-12`, with `cargo build --release --locked`;
- the built binary: `hermit --version` runs, `--help` lists `--log`, and `hermit run --help` lists the flags the
  Hairspring backend passes.

It prints the sha256 of the binary it installed and records it, with the pins, in `hermit.provenance` next to it. A
rebuild isn't expected to give the same sha256, so a recording made with one Hermit build is tied to that build. This is
why Hairspring's bundles record the Hermit executable's hash.

`hairspring doctor --process-backend` reports in one place whether it found Hermit (with its version and sha256), whether
it can open a hardware counter, the ptrace restriction, the kernel, and the C library and loader files. Its last line is
either `result: ok: ...` or `result: CANNOT RUN the process backend on this machine:` followed by the reasons. The exit
code is 0 or 4 respectively. Exit code 4 is distinct from 1, which means a property was violated. `ok` means the
prerequisites are met. It doesn't mean anyone has run a program under Hermit on this machine.

`hairspring doctor --backend NAME` runs the machine check for the backend with that id, with no target
involved. It prints what it finds in the same shape: one line per prerequisite, then the result. For each prerequisite
that isn't met, it says which one and how to fix it. The exit code is 0 when nothing is missing and 4 when something is.
The ids are `sim`, `hermit` and `wasm`. A build made with the experimental `dhyve` cargo feature, which is off by default, adds `dhyve`, so the Linux and macOS release binaries don't have it; the FreeBSD one, from v0.1-RC3 on, does (on a machine that isn't FreeBSD 15 on x86-64 it says it cannot run and exits 4). Any other name is an error that lists the ids your build has. `--backend hermit` prints exactly
what `--process-backend` prints, and you can't give both flags together. Only `hermit` checks anything today. `sim` and
`wasm` report that they check no prerequisites on this machine, which tells you nothing about whether a target will run.
This check doesn't add support for any language or backend beyond the ones in [the support matrix](support-matrix.md).

Hermit's replay behaviour depends on the machine it runs on (CPU, kernel and loader). If you move to another machine,
expect to record again.

## Run a C example

The language fixtures in [`examples/language-fixtures`](../examples/language-fixtures/README.md) are small programs
with a planted lost-update race, and they use the [C SDK](c-sdk.md). `at-c` takes its mode as the only argument:
`buggy` (the race), `fixed` (a mutex) or `wide` (a larger window). A ready-made config,
[`examples/language-fixtures/c/hairspring.toml`](../examples/language-fixtures/c/hairspring.toml), defines the targets
`at-c-buggy` and `at-c-fixed`. Run these commands from the root of the repository:

```bash
make -C examples/language-fixtures/c CC=gcc          # builds build/gccO2/at-c
hairspring --config examples/language-fixtures/c/hairspring.toml test at-c-buggy --seed 1
```

The config names the program by a path relative to the repository root. That's because Hairspring looks for a relative
`command` from the directory it runs in (or from the target's `cwd`, which is itself relative to that directory), not from
the directory of the config file. If you run the command from somewhere else, you'll get
`program ... not found or not executable`. Put an absolute path in `command` if you want to run it from anywhere. The
target in the file is:

```toml
[target.at-c-buggy]
kind = "process"
description = "C lost-update race: four threads, no lock"
command = ["examples/language-fixtures/c/build/gccO2/at-c", "buggy"]
trial_timeout_secs = 120

[target.at-c-buggy.budget]
max_trials = 20
```

Each trial runs the program under Hermit with a different scheduler seed. The program always exits 0. The verdict comes
from the property it reports through the SDK (`c.counter_exact`, which says the final counter equals 4,000). If a trial
doesn't finish within `trial_timeout_secs`, it gave no answer. Hairspring counts it as inconclusive, never as a pass, and a
sweep with such a seed and no failure says `INCONCLUSIVE` and exits 3.

To use your own program instead, run `hairspring init` for a starter `hairspring.toml` and add a target of your own.

## Read the output

- The command exits 0 when every target passed, 1 when a property was violated, and 2 on an error. It exits 3 when there
  was no failure but the run isn't a pass, either because a seed or trial gave no answer or because a sweep over a range
  you named ended before its last seed. An error beats a violation, which beats 3. When there's a violation, the command prints the target, the scheduler seed, and where it wrote
  the bundle (`.hairspring/bundles/`). A sweep writes one bundle for the lowest failing seed. It writes one more for each
  later seed at which a different property failed for the first time.
- Ctrl-C stops the command and kills the Hermit processes it started. It leaves the run `cancelled`, with the trials
  already judged, and exits 130. That also holds if you press Ctrl-C just after the last run finished, and that run's
  result stays as stored. `hairspring confirm` does the same.
- `--format json`, `junit` or `sarif` writes the same result for other tools.
- `hairspring results` lists stored runs. `hairspring show <run id>` shows one, including the properties it checked.
- `hairspring search-output <run id> <text>` finds a text in what the trials of a run wrote, and counts the failed and passed trials that have
  it. Trials that kept no output are counted apart. It exits 3 when no line has the text but not everything could be read. `--help` has the filters.
- `hairspring trials <run id>` lists a run's trials; `--verdict`, `--fails`, `--seed` and others narrow it. `hairspring output <run id> --trial N` (or `--seed S`) prints what
  one trial wrote, if it was kept. `hairspring failures` lists stored failures of all runs, narrowed by `--run`, `--property` or `--status`.
- A small budget may or may not hit the race, depending on your machine and the budget. A pass with a small budget only
  tells you that those seeds didn't fail. You can raise `max_trials`, or run the `fixed` mode for comparison (the same
  program with a mutex).

## Confirm a failure

A violation from `hairspring test` is only a candidate until you've checked it. `hairspring confirm` runs recorded checks
on a failing seed. It reruns the same seed (3 times by default, or 1 to 10 with `--reruns`) and replays the bundle with
its environment check. It can also run the fixed build at the same seed (`--control`) and Hermit's strict determinism
verify (`--strict-verify`). [determinism.md](determinism.md#confirming-a-failure) lists the checks and what each one
passes on. `hairspring test` doesn't print the run id, but `hairspring results` lists runs newest first, with the id in
the first column:

```bash
hairspring results
hairspring --config examples/language-fixtures/c/hairspring.toml confirm <run id>
hairspring --config examples/language-fixtures/c/hairspring.toml confirm <run id> --control at-c-fixed
```

`hairspring show <run id>` shows the stored checks afterwards. A search stops at its first failure. To count failures
and confirm each one the sweep stored, run a sweep with `--confirm`. Both `--confirm` and `--trials N` need `--sweep`:

```bash
hairspring --config examples/language-fixtures/c/hairspring.toml test at-c-buggy --sweep --trials 100 --seed 1 --budget-secs 600 --confirm
```

The default wall-clock budget is 60 seconds, so a sweep of 100 trials may be cut short. `--budget-secs` raises it, up to
86,400 (one day) for a run on your own machine with `hairspring test`. The sweep ends when that time is used up, whatever
trials are left. The server, the web page and the MCP server hold a run to 600 seconds, unless
the server was started with another `--max-run-secs`.

A sweep that ends that way says so on its last lines, in the text and, for `--format json`, on standard error. It says how
many of the seeds you asked for ran, why it stopped, and which seed to continue from (`--seeds NEXT..END`). The JSON
outcome carries the same information in a `coverage` object, and [the architecture notes](architecture.md) describe its
fields. If a seed's trial was cut short by the time or steps left in the run, that seed didn't run, and the line says so.

When is a sweep or search `INCONCLUSIVE` (exit 3, JSON `status` `inconclusive`)?

- You named the range (`--seeds`, or `--trials`), the sweep ended before its last seed, and no seed failed. You can't
  treat this as a pass of that range. If a failure turns up, the exit code is still 1.
- No seed failed, but one or more gave no answer, whether or not you named a range. A seed can give no answer when a trial
  reached its own limit, when its output couldn't be used, or when the host failed. The text says how many seeds gave no
  answer and why. If such a trial had printed a violation marker before time ran out, the text calls it UNPROVEN. Hairspring
  doesn't count it as a violation, and the text suggests a longer `trial_timeout_secs`. `hairspring show RUN` prints the
  same status and line for a stored run.
- You named no range, and the time or steps decided how many seeds fit. This is still `PASSED` and exits 0, with the same
  line.

With `--confirm`, the sweep keeps its own exit status (1 when any trial was a violation). The exception is exit 2, which
means the confirmation couldn't be carried out, though the sweep itself stays stored. To see whether the failures held,
read the confirmation lines it prints, not the exit status. `hairspring confirm` exits:

| Exit | Meaning |
|---|---|
| 1 | confirmed or verified: the failure repeats |
| 0 | not reproducible: it did not repeat on the environment it was recorded in |
| 2 | error, including a request over the limits |
| 3 | inconclusive: only the reruns repeated it, a check could not run, the environment differs from the recording (including a bundle recorded on another backend, which is not run), or the control failed. None of these shows the bug is fixed |

Only `process` and `compose` targets can be confirmed. For a simulation target the command stops with exit 2. The confirm and sweep
commands above need Hermit on Linux x86-64. We didn't run them on macOS when we wrote this page, so it doesn't show their
output.

## Replay a bundle

```bash
hairspring replay .hairspring/bundles/<bundle>.hairspring
```

If the target isn't in the default `hairspring.toml`, add `--config` before the command, as the C example does:
`hairspring --config examples/language-fixtures/c/hairspring.toml replay .hairspring/bundles/<bundle>.hairspring`. The
`replay with ...` hint that `hairspring test` prints doesn't include `--config`. Add it yourself, or replay stops with
`unknown target` and exit 2.

Replay runs the recorded seed again under Hermit and compares the host with the environment written into the bundle
(kernel, CPU flags, loader files, Hermit executable hash and the target program's hash). The exit code says what happened:

| Exit | Meaning |
|---|---|
| 0 | not reproduced, on the environment it was recorded in |
| 1 | reproduced: the property is still violated |
| 2 | error, including a replay refused because the dynamic loader changed (`--allow-environment-change` overrides the refusal and still prints the differences) |
| 3 | not reproduced on a changed environment, or not run because the bundle was recorded on another backend: inconclusive, not evidence the bug is fixed |

A bundle records the backend that produced it. If you replay one against a target that runs on a different backend, for
example a bundle from a `wasm` target against a `process` target, nothing runs. Hairspring prints which backends are
involved and exits 3. `hairspring confirm` does the same: it stores one inconclusive bundle replay
check and exits 3.

See [Recorded environment](determinism.md#recorded-environment) for the fields and what they mean.

## Remove old runs

`hairspring gc` reports what it could remove from old runs and removes nothing unless you ask. [Operate a server](deploy.md#retention-hairspring-gc) has the full description.

## What is supported

| Language | SDK | Fixture | Status under Hermit |
|---|---|---|---|
| C | [`sdks/c`](../sdks/c), [c-sdk.md](c-sdk.md) | `examples/language-fixtures/c` | Supported on one tested configuration; see the [support matrix](support-matrix.md) |
| C++ (clang++ and g++) | the C SDK (see c-sdk.md) | `examples/language-fixtures/cpp` | Supported on one tested configuration; see the [support matrix](support-matrix.md) |
| Go | [`sdks/go`](../sdks/go) | `examples/language-fixtures/go`, `examples/go-sql-cancel` | Supported on one tested configuration; see the [support matrix](support-matrix.md) |
| Rust | [`sdks/rust`](../sdks/rust), [rust-sdk.md](rust-sdk.md) | `sdks/rust/fixtures` | Supported on one tested configuration; see the [support matrix](support-matrix.md) |
| Python | [`sdks/python`](../sdks/python), [python-sdk.md](python-sdk.md) | `examples/language-fixtures/python` | Not supported on this build: the probe program did not complete under Hermit |
| Java | [`sdks/java`](../sdks/java), [java-sdk.md](java-sdk.md) | `examples/language-fixtures/java` | Supported on a Java-specific configuration; see the [support matrix](support-matrix.md) |
| .NET | [`sdks/dotnet`](../sdks/dotnet), [dotnet-sdk.md](dotnet-sdk.md) | `examples/language-fixtures/dotnet` | SDK and fixture available. Not supported on this build: the probe program did not complete under Hermit |

"Supported" means the language passed our acceptance test on one configuration (Ubuntu 24.04, one Xeon host, pinned
Hermit build), and we haven't tested it elsewhere. The [support matrix](support-matrix.md) has the details and the exact
configuration, and the results apply only to that configuration. Java is supported only on its own configuration:
`skid_margin = 35` (the other languages use 25), the JVM flags `-Xint -XX:+UseSerialGC -XX:ActiveProcessorCount=1
-XX:-UsePerfData -Xshare:auto`, Temurin 21.0.12.1, and a reduced fixture (50 iterations per worker instead of 1,000). A
Java replay matched only when run from the same paths as the recording (JDK install, program jar and working directory).
See [Replay and paths](../sdks/java/README.md#replay-and-paths).

A program doesn't need an SDK. The backend runs any Linux command and treats a non-zero exit as a failure. An SDK adds
named properties (`always`, `sometimes` and `reachable`) that Hairspring tracks across trials.

## Platform requirements and known limits

- **Linux x86-64 only** for the `process` backend (apart from the experimental FreeBSD route above), on hardware that
  exposes performance counters. macOS and Apple silicon can't run it. We've tested only bare metal. We haven't tried
  ordinary cloud VMs and containers, and they often don't expose counters. The CLI itself, and the `sim` and `wasm`
  backends, run on macOS and Linux.
- **One CPU tested.** The results in the [support matrix](support-matrix.md) come from one Intel Xeon host. We haven't
  tested other Intel or AMD CPUs, or any language the matrix doesn't list.
- **Hermit is a third-party project** that Hairspring doesn't control, and a young one. The installer builds the project's
  pinned fork at a pinned commit, with a small backport patch. Read what it builds before you run it on anything
  important.
- **The guest sees the host.** Files, environment and timestamps are inputs. The backend starts the program from a
  minimal pinned environment. With `--base-env=minimal` or `empty` in `hermit_args`, it names each variable with
  `--env=NAME`, and `pass_env = false` on the target restores the earlier behaviour. With `--config`, `--from` or
  `--image`, it can't add them and warns. It also freezes Python's bytecode caches, but other mutable host state can still
  change a schedule. A package upgrade that changes the loader can stop an old bundle replaying, and replay tells you when
  that happens.
- **Runs are slower than native**, by an amount that depends on the program and the kernel. Set `trial_timeout_secs` to
  allow for that.
- **Privileges.** The recorded measurements ran Hermit as root, and we haven't tested unprivileged use.
- **Inconclusive is not a pass.** If a trial times out, or a replay on a changed environment doesn't fail, that doesn't
  show the bug is absent.
- **Experimental.** APIs and the bundle format will change. The limits in the README apply.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| `result: CANNOT RUN ... performance counters (PMU)` | A VM or container that does not expose counters. Use bare metal or a VM that passes the PMU through |
| `perf_event_paranoid is N` | Your kernel denies counters to unprivileged users. Run as root, or change the setting if your policy allows. The scripts never do |
| `ptrace_scope is N` | Yama restricts tracing. 2 needs root; 3 disables it until reboot |
| `no hardware PMU registered: ... lowering perf_event_paranoid will not help` | The kernel lists no hardware performance monitoring unit, which usually means a virtual machine, a container or an emulated machine. Use bare metal or a VM that exposes the PMU. See the wiki's [Troubleshooting](https://github.com/spiculedata/hairspring/wiki/Troubleshooting) page. |
| `target NAME: program PATH not found or not executable` | The target's `command[0]` isn't an executable file where Hermit looks. Fix the path or build the program first. Exit 2, nothing was tested. See the wiki's [Troubleshooting](https://github.com/spiculedata/hairspring/wiki/Troubleshooting) page. |
| `the worker token file must contain one bare token` | The file given to `hairspring worker --token-file` holds a `token:role` line or several lines, as the server's tokens file does. Put only the token itself in the worker's file |
| `Hermit was not found` | `HAIRSPRING_HERMIT` is unset and `hermit` is not on `PATH`. Export the path the installer printed |
| `Inherited descriptor cleanup failed ... close_range` | The environment (an emulated or restricted container) does not implement `close_range`. Run on a native Linux host |
| `environment mismatch` on replay | The loader changed since the bundle was recorded. See determinism.md |
| `env.guest.passed (recorded none, now hairspring-1)` on replay | The bundle was recorded before Hairspring passed its variables under `--base-env=minimal` or `empty`. Set `pass_env = false` on the target to replay it as recorded. See the wiki's [Troubleshooting](https://github.com/spiculedata/hairspring/wiki/Troubleshooting) page. |
| ``target `NAME`: an `env` key cannot be passed to the guest by Hermit (names must be printable ASCII without '='); rename it or set pass_env = false`` | With `--base-env=minimal` or `empty`, an `env` key is empty, contains `=` or isn't printable ASCII. Rename it, or set `pass_env = false`. |
| ``target `NAME`: `env` must not contain `HAIRSPRING_PROC`: Hairspring sets it for the guest`` and ``target `NAME`: `hermit_args` must not pass `HAIRSPRING_PROC` with `--env`: Hairspring sets it for the guest`` (also for `HAIRSPRING_PROC_PID` and `HAIRSPRING_EVENTS_FILE`) | Hairspring sets these for the guest and refuses a target that sets them. Remove them. |
| `no stored run` or a 404 for a run you had a link to | The run may have been removed by `hairspring gc`. The UI says "This run does not exist here. It may have been removed." but not why; check with whoever runs it |
