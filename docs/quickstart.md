# Quick start: the `process` backend

This page takes a developer from nothing to running an unmodified Linux program under Hermit with Hairspring,
confirming what it finds, and replaying it. It also covers `hairspring gc`. The `sim` and `wasm` backends need none of
the Hermit steps: see the [README](../README.md). The web UI is described in [web-ui.md](web-ui.md); to run Hairspring
in CI see [ci.md](ci.md); the HTTP API is in [api.md](api.md).

Everything here describes what the scripts and commands do. It makes no claim about how often a bug is found or how
fast a run is: both depend on your machine and your program. What was measured, and where, is in
[determinism.md](determinism.md).

## What you need

| Need | Why | How to check |
|---|---|---|
| Linux on x86-64, bare metal or a VM that passes the CPU's performance counters through | Hermit counts hardware events to schedule threads deterministically. Apple silicon and macOS cannot run it. Ordinary cloud VMs and containers were not tested here and often do not expose the counters | `bash scripts/install-hermit.sh check` |
| `kernel.perf_event_paranoid` low enough for your user (or run as root) | Opening a hardware counter | same |
| `kernel.yama.ptrace_scope` of 0 or 1 (or run as root; 2 needs root, 3 disables tracing) | Hermit traces the program | same |
| Linux 6.9 or newer (recommended) | Older kernels take a slower ptrace path. Schedules are not affected, timeouts may be | same (reported as a note) |
| To build Hermit: `git`, a C compiler, `pkg-config`, `libunwind` and `liblzma` development files, and [rustup](https://rustup.rs) | Hermit is built from source from a pinned fork and commit; there is no binary download | `bash scripts/install-hermit.sh install --dry-run` |
| To build the `hairspring` CLI from source: a stable Rust toolchain, 1.96 or newer (`rustup` keeps it current; built and tested on current stable; the wasmtime 48 crates declare `rust-version = "1.95.0"`), and a C compiler and linker (`build-essential` on Debian/Ubuntu, the Xcode command line tools on macOS). With `--with-ui`, also Node.js 20.19 or newer (or 22.12 or newer) with npm, which the web UI's build tools (Vite and rolldown) require. The first build compiles a few hundred crates and can take several minutes. Or download a release binary | | `bash scripts/install.sh --dry-run` |

The scripts never use `sudo`, never change a kernel setting and never install system packages. When a setting is in
the way they name it and leave the decision to you; lowering a security setting is a trade-off for the owner of the
machine.

The measurements behind this project ran Hermit as root. Running it as an unprivileged user was not tested.

Only one CPU was tested: the one Intel Xeon host named in the [support matrix](support-matrix.md). Other Intel parts,
newer or older, and AMD parts are untested. `hairspring doctor --process-backend` can say that the prerequisites are
met on such a machine; it does not say that machine has been tested.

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

# Or, instead of 3 and once a release has been published, download its binary. The sha256 is checked against the
# release's SHA256SUMS before anything is installed.
bash scripts/install.sh --version v0.1-RC2

# 4. Tell Hairspring which Hermit to use, and check the whole picture in one place.
export HAIRSPRING_HERMIT="$HOME/.local/share/hairspring/hermit/bin/hermit"
hairspring doctor --process-backend
```

To check a binary you downloaded by hand instead, fetch it and `SHA256SUMS` from the release page and check the one
file you have. `sha256sum -c SHA256SUMS` on its own fails when you did not download both binaries, so pick out your
line:

```bash
grep hairspring-linux-x86_64 SHA256SUMS | sha256sum -c      # Linux
grep hairspring-macos-arm64 SHA256SUMS | shasum -a 256 -c   # macOS
```

`hairspring --version` (or `-V`) prints one line: the crate version, then the commit the binary was built from and that
commit's date, for example `hairspring 0.1.0 (f819c1a 2026-10-24)`. Two builds with the same crate version can differ,
so quote the whole line in a bug report. The commit comes from git at build time, or from `HAIRSPRING_BUILD_COMMIT` and
`HAIRSPRING_BUILD_DATE` when they are set (the release workflow sets them; the Dockerfile takes them as
`--build-arg`, since the image build does not see `.git`). When neither is available, for example a build from a
source archive, the line is `hairspring 0.1.0 (unknown)`. The
date is the commit's date, not the time of the build, so building the same commit again prints the same line. Scripts
that need only the version can take the second word.

What the Hermit installer pins and verifies (the pins are in one file, `scripts/hermit.pin`, which the installer reads and
refuses to run without):

- the fork (`github.com/spiculedata/hermit`, a fork of `rrnewton/hermit`) at one commit, checked after checkout;
- the replay patch (`examples/glibc-condlock/experiment/patches/hermit-25781c5-replay-backport.diff`) by sha256 before
  anything is cloned, and that it applies;
- the Rust toolchain `nightly-2026-07-12`, with `cargo build --release --locked`;
- the built binary: `hermit --version` runs, `--help` lists `--log`, and `hermit run --help` lists the flags the
  Hairspring backend passes.

It prints the sha256 of the binary it installed and records it, with the pins, in `hermit.provenance` next to it. A
rebuild is not expected to give the same sha256, so a recording made with one Hermit build is tied to that build:
Hairspring's bundles record the Hermit executable's hash for this reason.

`hairspring doctor --process-backend` reports, in one place, whether Hermit was found (and its version and sha256),
whether a hardware counter can be opened, the ptrace restriction, the kernel, and the C library and loader files. Its
last line is either `result: ok: ...` or `result: CANNOT RUN the process backend on this machine:` followed by the
reasons, and the exit code is 0 or 4 respectively (4 is distinct from 1, which means a property was violated). `ok`
means the prerequisites are met; it does not mean a program has been run under Hermit here.

`hairspring doctor --backend NAME` runs the machine check of the backend with that id, with no target involved, and
prints what it found in the same shape: one line per prerequisite, then the result, and for each prerequisite that is
not met, which one and how to fix it. The exit code is 0 when nothing is missing and 4 when something is. The ids are
`sim`, `hermit` and `wasm`; any other name is an error that lists them. `--backend hermit` prints exactly what
`--process-backend` prints, and the two flags cannot be given together. Only `hermit` checks anything today: `sim` and
`wasm` report that no prerequisites of theirs are checked on this machine, which says nothing about whether a target
will run. This check supports no language and no backend beyond the ones in [the support matrix](support-matrix.md).

Hermit's replay behaviour depends on the machine it runs on (CPU, kernel, loader). If you move from one machine to
another, expect to record again.

## Run a C example

The language fixtures in [`examples/language-fixtures`](../examples/language-fixtures/README.md) are small programs
with a planted lost-update race, instrumented with the [C SDK](c-sdk.md). `at-c` takes its mode as the only argument:
`buggy` (the race), `fixed` (a mutex) or `wide` (a larger window). A ready config for it,
[`examples/language-fixtures/c/hairspring.toml`](../examples/language-fixtures/c/hairspring.toml), defines the targets
`at-c-buggy` and `at-c-fixed`. Run these from the root of the repository:

```bash
make -C examples/language-fixtures/c CC=gcc          # builds build/gccO2/at-c
hairspring --config examples/language-fixtures/c/hairspring.toml test at-c-buggy --seed 1
```

The config names the program by a path relative to the repository root, because a relative `command` is looked up from
the directory `hairspring` runs in (or from the target's `cwd`, which is itself relative to that directory), not from the
directory of the config file. Run the command from somewhere else and you get `program ... not found or not executable`;
put an absolute path in `command` to run from anywhere. The target in the file is:

```toml
[target.at-c-buggy]
kind = "process"
description = "C lost-update race: four threads, no lock"
command = ["examples/language-fixtures/c/build/gccO2/at-c", "buggy"]
trial_timeout_secs = 120

[target.at-c-buggy.budget]
max_trials = 20
```

Each trial runs the program under Hermit with a different scheduler seed. The program always exits 0; the verdict comes
from the property it reports through the SDK (`c.counter_exact`, which says the final counter equals 4,000). A trial
that does not finish within `trial_timeout_secs` gave no answer: it is counted as inconclusive, never as a pass, and a
sweep with such a seed and no failure says `INCONCLUSIVE` and exits 3.

To use your own program instead, run `hairspring init` for a starter `hairspring.toml` and add a target of your own.

## Read the output

- The command exits 0 when every target passed, 1 when a property was violated, 2 on an error, and 3 when there was no
  failure but the run is not a pass: a seed or trial gave no answer, or a sweep over a range you named ended before its
  last seed (an error beats a violation, which beats 3). With a violation it
  prints the target, the scheduler seed, and where the bundle was written (`.hairspring/bundles/`). A sweep writes one
  bundle for the lowest failing seed and one for each later seed at which a different property failed for the first
  time.
- Ctrl-C stops the command, kills the Hermit processes it started, leaves the run `cancelled` with the trials already
  judged, and exits 130, also when Ctrl-C comes just after the last run finished (that run's result stands as stored). `hairspring confirm` does the same.
- `--format json`, `junit` or `sarif` write the same result for tools.
- `hairspring results` lists stored runs; `hairspring show <run id>` shows one, including the properties it checked.
- A small budget may or may not hit the race. Whether it does depends on the machine and the budget, so a pass with a
  small budget says only that those seeds did not fail. Raise `max_trials`, or run the `fixed` mode for comparison
  (the same program with a mutex).

## Confirm a failure

A violation from `hairspring test` is a candidate until it has been checked. `hairspring confirm` runs recorded checks
on a failing seed: same-seed reruns (3 by default, 1 to 10 with `--reruns`) and a replay of the bundle with its
environment check. It can also run the fixed build at the same seed (`--control`) and Hermit's strict determinism
verify (`--strict-verify`). The checks and what each one passes on are in
[determinism.md](determinism.md#confirming-a-failure). `hairspring test` does not print the run id. `hairspring results` lists runs newest first, with the id in the first
column:

```bash
hairspring results
hairspring --config examples/language-fixtures/c/hairspring.toml confirm <run id>
hairspring --config examples/language-fixtures/c/hairspring.toml confirm <run id> --control at-c-fixed
```

`hairspring show <run id>` shows the stored checks afterwards. A search stops at its first failure. To count failures
and confirm each one the sweep stored, run a sweep with `--confirm`. `--confirm` needs `--sweep`, and `--trials N` also
needs `--sweep`:

```bash
hairspring --config examples/language-fixtures/c/hairspring.toml test at-c-buggy --sweep --trials 100 --seed 1 --budget-secs 600 --confirm
```

The default wall-clock budget is 60 seconds, so a sweep of 100 trials may be cut short. `--budget-secs` raises it, up to
86,400 (one day) for a run on your own machine with `hairspring test`, and the sweep ends when that time is used,
whatever trials are left. A sweep that ends that way says so on its last lines, in the text and, for `--format json`, on
standard error: how many seeds ran of those asked for, why it stopped, and the seed to go on from (`--seeds NEXT..END`).
The JSON outcome carries the same in a `coverage` object (its fields are in [the architecture notes](architecture.md)). When you named the range
(`--seeds`, or `--trials`) and the sweep ended before its last seed with no failure, the command exits 3, the text says
`INCONCLUSIVE` and the JSON `status` is `inconclusive`, so it cannot be taken for a pass of that range (a failure found
still exits 1). A seed whose trial was cut short by what was left of the run's time or steps did not run, and the line says so. Separately, a run (a sweep, or a plain search without `--sweep`) in which no seed failed but one or more seeds gave no answer (a trial that reached its own limit, output that could not be used, a failure in the host) is `INCONCLUSIVE` and exits 3 whether or not you named a range; the text says how many seeds gave no answer and why. If such a trial had printed a violation marker before time ran out, the text says it is UNPROVEN (it is not counted as a violation) and suggests a longer `trial_timeout_secs`; `hairspring show RUN` prints the same status and line for a stored run. When you named no range and the time or steps decided how many seeds fit, it is still `PASSED` and exits
0, with the same line. The server, the web page and the MCP server keep their 600-second maximum. The sweep's own exit status is kept (1 when
any trial was a violation), except that it is 2 if the confirmation could not be carried out (the sweep itself stays
stored). Read the confirmation lines it prints, not the exit status, to see whether the failures held. `hairspring confirm` exits:

| Exit | Meaning |
|---|---|
| 1 | confirmed or verified: the failure repeats |
| 0 | not reproducible: it did not repeat on the environment it was recorded in |
| 2 | error, including a request over the limits |
| 3 | inconclusive: only the reruns repeated it, a check could not run, the environment differs from the recording (including a bundle recorded on another backend, which is not run), or the control failed. None of these shows the bug is fixed |

Only `process` targets can be confirmed. For a simulation target the command stops with exit 2. The confirm and sweep
commands above need Hermit on Linux x86-64: they were not run on macOS when this page was written, and their output is
not shown here.

## Replay a bundle

```bash
hairspring replay .hairspring/bundles/<bundle>.hairspring
```

If the target is not in the default `hairspring.toml`, add `--config` before the command, as the C example does:
`hairspring --config examples/language-fixtures/c/hairspring.toml replay .hairspring/bundles/<bundle>.hairspring`. The
`replay with ...` hint that `hairspring test` prints does not include `--config`; add it yourself, or replay stops with
`unknown target` and exit 2.

Replay re-runs the recorded seed under Hermit and compares the host with the environment written into the bundle (kernel,
CPU flags, loader files, Hermit executable hash, the target program's hash). The exit code says what happened:

| Exit | Meaning |
|---|---|
| 0 | not reproduced, on the environment it was recorded in |
| 1 | reproduced: the property is still violated |
| 2 | error, including a replay refused because the dynamic loader changed (`--allow-environment-change` overrides the refusal and still prints the differences) |
| 3 | not reproduced on a changed environment, or not run because the bundle was recorded on another backend: inconclusive, not evidence the bug is fixed |

A bundle records the backend that produced it. Replaying one against a target that runs on a different backend (for
example a bundle from a `wasm` target against a `process` target) runs nothing, prints which backends are involved
and exits 3. `hairspring confirm` does the same: it stores one inconclusive bundle replay check and exits 3.

See [Recorded environment](determinism.md#recorded-environment) for the fields and what they mean.

## Remove old runs: `hairspring gc`

Stored runs accumulate. `hairspring gc` reports what could be removed and removes nothing unless you ask:

```bash
hairspring gc --older-than 30d
```

The report lists the runs (by state), failures, stored check results, trials, events, jobs, trial trees, stored blobs
with their size, and the bundle files in `.hairspring/bundles` that it would delete. It also says what it is leaving
alone and why. Nothing has changed after this command. Its last line gives the arguments that remove exactly what it
showed, for example:

```text
nothing was removed. To remove exactly these 2 runs, run again with --apply --cutoff 1791256734719 --expect-runs 2 --expect-digest 5def881df86a09f0.
```

Repeat the command with those arguments:

```bash
hairspring gc --older-than 30d --apply --cutoff 1791256734719 --expect-runs 2 --expect-digest 5def881df86a09f0
```

`--cutoff` is the report's cutoff (milliseconds since 1970, UTC), so the same runs count as old; `--expect-runs` and
`--expect-digest` are the number of runs and a digest of their ids. If any of the three is missing, or the runs found are
not the runs the report showed, nothing is removed and the exit status is 2. If a run stops qualifying while it is
being removed (a job was queued for it, say), it is kept, the output says why under "kept when removing", and the exit
status is 2. Other options:

| Option | Meaning |
|---|---|
| `--older-than 30d` | Required. A whole number and `h`, `d` or `w`. Measured from when the run finished (from its creation, if it never did), by this computer's clock |
| `--cutoff T` | Use the cutoff a report printed instead of taking the time again. It may not be later than `--older-than` allows |
| `--state passed,error,cancelled` | The states to remove (`inconclusive` is also accepted). The default leaves failed runs alone, because they hold the evidence, and inconclusive runs alone, because one may hold the only record of an UNPROVEN trial; add `failed` or `inconclusive` to include them. A named range that ended early is stored as `passed`, so the default still removes it although `show` calls it INCONCLUSIVE |
| `--bundle-dir DIR` | Where bundle files are looked for (default `.hairspring/bundles`, as for `hairspring test`) |
| `--json` | One JSON document instead of text |

Queued and running runs, and runs with a queued or running job, are never removed. A trial tree is removed whole or kept
whole. The command works the same on SQLite and PostgreSQL (`HAIRSPRING_DATABASE_URL`).

What it does not do: the database file does not shrink (SQLite reuses the space; run `VACUUM` to give it back), files
outside the bundle directory are never touched, and a symbolic link is never followed. Run `--apply` when no worker is
running jobs: a failure found while `gc` runs, whose bundle text is identical to one being removed, can be left
without its stored bundle. The report takes no lock that a server or worker waits for: its counts are an estimate as of
the moment it read them, and `--apply` checks everything again. An apply holds its locks in short batches, but each
batch reads the whole trials table, so on a large store run it off-peak. Only one `gc` runs against a database at a
time: a second one says "another hairspring gc is running against this database", changes nothing and exits with
status 2. After a removal, the web UI and API answer 404 for that run, and the UI says "This run does not exist
here. It may have been removed."; it does not yet say that retention removed it. See
[Retention](architecture.md#retention-hairspring-gc) for the rules and the failure cases.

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
Hermit build) and was not tested elsewhere. The [support matrix](support-matrix.md) has the details and the exact
configuration; the results apply only to that configuration. Java is supported only on its own configuration:
`skid_margin = 35` (the other languages: 25), the JVM flags `-Xint -XX:+UseSerialGC -XX:ActiveProcessorCount=1
-XX:-UsePerfData -Xshare:auto`, Temurin 21.0.12.1, and a reduced fixture (50 iterations per worker instead of 1,000). A
Java replay matched only from the same paths as the recording (JDK install, program jar and working directory); see [Replay and paths](../sdks/java/README.md#replay-and-paths).

A program does not need an SDK to be run: the backend runs any Linux command and treats a non-zero exit as a failure.
An SDK adds named properties (`always`, `sometimes`, `reachable`) that are tracked across trials.

## Platform requirements and known limits

- **Linux x86-64 only** for the `process` backend, on hardware that exposes performance counters. macOS and Apple
  silicon cannot run it. Only bare metal was tested; ordinary cloud VMs and containers were not, and often do not
  expose counters. The CLI itself, and the `sim` and `wasm` backends, run on macOS and Linux.
- **One CPU tested.** The results in the [support matrix](support-matrix.md) come from one Intel Xeon host. Other
  Intel and AMD CPUs are untested. Languages the matrix does not list were not tested.
- **Hermit is a third-party project** that Hairspring does not control, and a young one. The installer builds a pinned
  fork at a pinned commit with a small backport patch. Read what it builds before running it on anything important.
- **The guest sees the host.** Files, environment and timestamps are inputs. The backend starts the program from a
  minimal pinned environment (with `--base-env=minimal` or `empty` in `hermit_args` it names each variable with `--env=NAME`, and
  `pass_env = false` on the target restores the earlier behaviour; with `--config`, `--from` or `--image` it cannot add
  them and warns) and freezes Python's
  bytecode caches, but other mutable host state can still change a schedule. A package upgrade that changes the loader can stop an old bundle replaying; replay says so.
- **Runs are slower than native**, by an amount that depends on the program and the kernel. Set `trial_timeout_secs`
  accordingly.
- **Privileges.** The recorded measurements ran Hermit as root. Unprivileged use was not tested.
- **Inconclusive is not pass.** A trial that times out, or a replay on a changed environment that does not fail, does
  not show a bug is absent.
- **Experimental.** APIs and the bundle format will change. The limits in the README apply.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| `result: CANNOT RUN ... performance counters (PMU)` | A VM or container that does not expose counters. Use bare metal or a VM that passes the PMU through |
| `perf_event_paranoid is N` | Your kernel denies counters to unprivileged users. Run as root, or change the setting if your policy allows. The scripts never do |
| `ptrace_scope is N` | Yama restricts tracing. 2 needs root; 3 disables it until reboot |
| `no hardware PMU registered: ... lowering perf_event_paranoid will not help` | The kernel lists no hardware performance monitoring unit: a virtual machine or container that does not pass the counters through, or an emulated machine. Changing `perf_event_paranoid` does not add one. Use bare metal or a VM that exposes the PMU |
| `target NAME: program PATH not found or not executable` | The target's `command[0]` is not an executable file where Hermit looks: relative to the target's `cwd` for a path, on the guest `PATH` (`/usr/local/bin:/usr/bin:/bin` unless the target sets `PATH`) for a bare name. Fix the path or build the program first. Exit 2, nothing was tested. When the message ends in `(Hermit: ...)`, Hermit itself could not find the program inside the guest. If `hermit_args` change what the guest sees (`--mount`, `--bind`, `--env`, `--base-env`, `--image` and similar), a program missing on the host only gives the warning `could not find PROGRAM on the host; Hermit's arguments change what the guest sees, so continuing`, and Hermit decides |
| `the worker token file must contain one bare token` | The file given to `hairspring worker --token-file` holds a `token:role` line or several lines, as the server's tokens file does. Put only the token itself in the worker's file |
| `Hermit was not found` | `HAIRSPRING_HERMIT` is unset and `hermit` is not on `PATH`. Export the path the installer printed |
| `Inherited descriptor cleanup failed ... close_range` | The environment (an emulated or restricted container) does not implement `close_range`. Run on a native Linux host |
| `environment mismatch` on replay | The loader changed since the bundle was recorded. See determinism.md |
| `env.guest.passed (recorded none, now hairspring-1)` on replay | The bundle was recorded before Hairspring passed its variables under `--base-env=minimal` or `empty`. Set `pass_env = false` on the target to replay it as recorded. A replay that does not fail exits 3 (inconclusive) |
| ``target `NAME`: an `env` key cannot be passed to the guest by Hermit (names must be printable ASCII without '='); rename it or set pass_env = false`` | With `--base-env=minimal` or `empty`, an `env` key is empty, contains `=` or is not printable ASCII. Rename it, or set `pass_env = false` |
| ``target `NAME`: `env` must not contain `HAIRSPRING_PROC`: Hairspring sets it for the guest`` and ``target `NAME`: `hermit_args` must not pass `HAIRSPRING_PROC` with `--env`: Hairspring sets it for the guest`` (also for `HAIRSPRING_PROC_PID` and `HAIRSPRING_EVENTS_FILE`) | Hairspring sets these for the guest and refuses a target that sets them. Remove them |
| `no stored run` or a 404 for a run you had a link to | The run may have been removed by `hairspring gc`. The UI says "This run does not exist here. It may have been removed." but not why; check with whoever runs it |
