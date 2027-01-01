# What we measured about determinism

For anyone who wants the evidence behind Hairspring's determinism claims, not a how-to. Start with the table of levels; the
later sections give the detail of each measurement.

Everything here was measured on real machines during development; the numbers come from the programs in
[`experiments/`](../experiments) and from the integration tests. Where something is unverified, it says so.

## The levels

| Level | Meaning | Result |
|---|---|---|
| 1. Simulation | Code written against our runtime gives the same result for the same seed | Verified on macOS arm64 and Linux x86-64: identical trace hashes and identical exploration statistics |
| 2. WASM | A guest program using the host-provided `choose/rand/fail` imports | Verified: the golden trace hash recorded on macOS arm64 is identical on Linux x86-64 |
| 3. System | An unmodified Linux program, scheduled deterministically | Verified on Intel bare metal with Hermit (below). Not possible on macOS |

## System-level: record/replay and forced determinism (Linux)

Host: Scaleway Elastic Metal, Intel Xeon E5-1410 v2 (Ivy Bridge), Ubuntu 24.04, kernel 6.8.

| Test (a 4-thread racy C program) | Result |
|---|---|
| Native, 100 runs | essentially every run different |
| `rr record`, 100 runs | 99 identical, 1 different: record is mostly stable but not guaranteed |
| `rr record` then `rr replay`, 30 pairs | 30/30 exact |
| Hermit (maintained fork), 100 runs | **100/100 identical** |
| Hermit, 20 seeds with `--sched-heuristic=random` | 8 distinct interleavings; each seed reproduced 5/5 |

Conclusions: `rr` gives exact replay of one captured failure but cannot steer or branch, so it is a debugger,
not an exploration engine. Hermit's seeded scheduler is both: seeds explore, and a failing seed replays exactly.

Real programs under Hermit (via the Hairspring backend):

- A check-then-act threading race in a C program was found at sched-seed 2, reproduced 3/3, and the fixed
  program passed all 60 seeds.
- A simulated Dapr sidecar with an unmodified Python consumer (`examples/dapr-orders`): the buggy consumer
  failed (`order 1 was applied 2 times`) at sched-seed 1 and reproduced 3/3; the fixed consumer passed 12/12 seeds.

### Which Hermit

Two repositories exist. The original (`facebookexperimental/hermit`) failed to start on our machine
(`failed to initialize ptrace for tracee`, even for `/bin/true`). The maintained fork (`rrnewton/hermit`)
worked on the same machine and kernel. Build only the CLI (`cargo build --release --manifest-path hermit-cli/Cargo.toml`);
the full workspace build also compiles optional backends that need extra C headers. It needs `libunwind-dev`
and `liblzma-dev`, and, for the original repo, a link flag. It is a small, fast-moving project: review it first.

### Hidden inputs: the host is part of the program

Hermit's own documentation says the host filesystem is visible to the guest and results depend on the
*contents* of those files. We found this the hard way. The first Hermit run after any native Python run
differed, in virtual time (`busy_ms` 65 vs 70) and by one memory mapping, then stayed stable. Reproduced on demand:

| Condition | Result |
|---|---|
| Default Python under Hermit, after a native Python run | the first run differs, then returns to normal |
| With `PYTHONDONTWRITEBYTECODE=1` and an empty `PYTHONPYCACHEPREFIX` | identical after native runs; 50/50 identical |

Cause (verified from Hermit's debug log): Hermit virtualises file timestamps, so Python considers its cached
`.pyc` files stale after a native run rewrote them with real timestamps, recompiles, and rewrites them. The
Hermit backend therefore starts guests from a minimal pinned environment and freezes bytecode caches. Idle
time, CPU load and drop-caches did not matter (110/110 runs identical across gaps up to 90 s).

### Hermit's temporary files and a trial timeout

Hermit makes temporary entries in the host temporary directory (`$TMPDIR`, else `/tmp`) and removes them when it exits:
the private directory it mounts as the guest's `/tmp` (when it is not given `--tmp`), a private copy of the host
`/etc/group`, an empty directory over the nscd socket directory (when `/var/run/nscd` exists), and, for a strict
verify, its two run logs. A trial that runs past `trial_timeout_secs` is stopped with `SIGKILL`, which skips that
clean-up, so they were left behind.

Each Hermit trial now gets a private directory (mode 0700) that the engine removes itself after the trial, however it
ended. It is made under `trial_dir` in the Hermit backend settings, which defaults to `/tmp`, the place Hermit made
its files (it is started with a cleared environment, so the engine's own `TMPDIR` never applied). It is not under
`summary_dir`: `/dev/shm` is small in some containers and mounted `noexec`, and the guest's `/tmp` has to stay where it
was. If the directory cannot be made the trial fails as a Hermit start-up fault,
and nothing is run with a different `/tmp`.

Hermit is pointed at that directory with two environment variables. No `--tmp` is passed (the events file still uses it,
as before), so Hermit keeps making the guest's `/tmp` itself and the guest's view of `/tmp` is the one it always had.

| Base environment | Set for Hermit | Left behind by a timeout |
|---|---|---|
| `--base-env=minimal` or `empty` | `TMPDIR` and `HERMIT_VERIFY_TMPDIR` | nothing in the host temporary directory |
| default (`host`) | `HERMIT_VERIFY_TMPDIR` only | Hermit's private guest `/tmp`, its `/etc/group` copy and, when `/var/run/nscd` exists, its empty nscd directory (all named `.tmpXXXXXX`) |

`TMPDIR` is withheld under the default base environment because Hermit hands its own environment to the guest there: the
guest would see a host path that changes from trial to trial. `HERMIT_VERIFY_TMPDIR` is Hermit's own setting, removed
from the guest's environment under `host` and never passed on by `minimal` or `empty` (checked in the Hermit source at
the pinned revision `25781c5c`, by reading, not by running). Either variable is left alone when the target sets it,
passes it through with `--env`, or names a Hermit `--config` file.

Why the default base environment is not fixed by the engine alone. Two engine-only changes were considered and
rejected, from reading the Hermit source at the pinned revision (not by running it):

- Always passing `--tmp=<engine directory>`. Hermit then no longer makes its private guest `/tmp`, but it also skips
  the step that records that private directory in the guest's `/proc/self/mountinfo` ("user-supplied `--tmp` paths
  deliberately do not call" it), so the guest's mount table could differ. This is from reading the source and has not
  been run on a live Hermit; applying it to every trial could change what every guest can observe. It also would not
  remove the `/etc/group` copy or the nscd directory, which Hermit makes with the host temporary directory.
- Setting `TMPDIR` for Hermit. Hermit reads it for the `/etc/group` copy, the nscd directory and the private `/tmp`,
  but under `host` it also becomes part of the guest's environment, and there is no way to remove a single variable
  from that environment with the engine's command line.

So the fix needs a Hermit change (a temporary-directory variable that Hermit strips the way it strips
`HERMIT_VERIFY_TMPDIR`), or a way to name Hermit's files exactly at the moment of the timeout. Until then the
recommendation is `--base-env=minimal` wherever leftovers matter, as the examples that pass it do. (Under `minimal` the
program still receives the target's `env`, the seed and the other variables: see [the guest's environment under
`--base-env=minimal` and `empty`](#the-guests-environment-under---base-envminimal-and-empty).) A test pins the current
behaviour: in both modes the trial directory appears in neither Hermit's arguments nor the guest's environment.

What this changes for a guest: nothing it can see. The guest's environment, `/tmp` and `/proc/self/mountinfo` are as
before, and the scheduler flags, schedules, hashes and verdicts are unchanged. What it does change is Hermit's own
process environment (two variables, both with a fixed meaning and a per-trial path), the host paths Hermit's temporary
files have, and the engine's clean-up. `hairspring confirm` records the Hermit command without these two variables,
as it does for `HAIRSPRING_SEED` and the other variables the engine sets outside the command line; they belong to the
engine and are not part of what a replay needs. A result pinned to an engine version is tied to the version that
made it, so a newer engine needs re-checking before a claim names it.

A failed strict verify used to leave Hermit's two run logs in `/tmp`, and Hermit prints where they are. They are now
inside the trial's directory, which the engine removes after the trial, so those printed paths no longer exist. The
verify's verdict is read from its result file, which is unaffected.

A strict verify (Hermit's `--verify`, which `hairspring confirm --strict-verify` runs) also stages a file named
`.hermit-verify-summary-XXXXXX` (a random suffix) in the directory Hermit runs in. That is the target's working
directory: its `cwd` setting, or the directory `hairspring` was started from when none is set. If the working directory
sits inside a git work tree whose top-level `.gitignore` has an `ignored/` line (the nearest enclosing work tree is
used), Hermit puts the file in that tree's `ignored/` directory instead of the working directory. Hermit removes the
file when it exits normally. If Hermit is killed by the engine, for example when the verify runs past its time limit,
the engine removes the staging files that appeared in the working directory during that verify (regular files with that
name that were not there before it started; other files are left alone). If one cannot be removed, the check's detail
names it. If Hermit crashes or is stopped by a signal of its own accord, the engine does not clean up, and its file
stays too. A staging file Hermit put in `ignored/` of the enclosing work tree is not found and stays, and so does one
left when the engine itself is killed before it can clean up: it is safe to delete once no `hermit` is running. Another
`hermit` verify running in the same directory at the same time can lose its staging file to the clean-up, which makes
that verify inconclusive. Run `hairspring confirm` from a working directory that is not shared and does not hold
evidence, and look for `.hermit-verify-summary-*` (in `ignored/` of the enclosing work tree, if there is one) after a
verify that was killed. The failed-verify logs are separate: they now live in the engine's per-trial directory and are
deleted with it.

A directory the trial could not be cleaned of (for example on a filesystem that refuses the mode change) is reported on
the engine's standard error and never changes the trial's verdict.

A directory the engine makes for a trial is not removed if the engine itself is killed with `SIGKILL`. It is empty then
except for what a running trial held, and is named `hairspring-trials-<uid>-<pid>-<hex>`.

### The guest's environment under `--base-env=minimal` and `empty`

Hairspring starts Hermit with the guest's variables set on Hermit's own process: the pinned `PATH`, `LANG`, `LC_ALL`
and `TZ`, the target's `env`, `HAIRSPRING_SEED`, `HAIRSPRING_PROC`, and `HAIRSPRING_EVENTS_FILE` when the events file is
on. Under Hermit's default base environment (`host`) the guest inherits all of that. Under `--base-env=minimal` Hermit
builds the guest's environment from `HOSTNAME`, `PATH` and `HOME` of its own, and under `empty` from nothing, and then
adds only what `--env` names. Before this change none were named, so under those two modes the target's `env`, the
seed, the process tag and the events file path did not reach the program: `env` entries silently did nothing, and an
SDK that was meant to write to the events file fell back to standard error.

Hairspring now adds one `--env=NAME` for each of these variables when it can:

| Added | When |
|---|---|
| `PATH`, `LANG`, `LC_ALL`, `TZ`, `HAIRSPRING_SEED`, `HAIRSPRING_PROC` | always |
| `PYTHONDONTWRITEBYTECODE`, `PYTHONPYCACHEPREFIX`, `PYTHONHASHSEED` | the command is a `python` program |
| `HAIRSPRING_EVENTS_FILE` | the events file is on |
| every key of the target's `env` | always |

- **Names only.** The entry is `--env=NAME`, not `--env=NAME=VALUE`. Hermit copies the value from its own environment, where
  Hairspring already put it. No value appears on a command line, in a process list or in a stored confirm command.
- **Order.** The entries are sorted by byte, one per name, and placed just before the target's own `hermit_args`.
- **Your own `--env` wins.** A name the target already passes in `hermit_args` (`--env`, `-e`, joined or separate) is
  not added, so the value you gave stays.
- **Never passed.** `HAIRSPRING_PROC_PID` (the root process always has the tag `p1`), the per-trial `TMPDIR` and
  `HERMIT_VERIFY_TMPDIR` the engine gives Hermit, and variables that only the Hermit process is given. A target that
  sets `TMPDIR` in its own `env` gets that fixed value.
- **Refused names.** A target `env` key, or an `--env` in `hermit_args`, that names `HAIRSPRING_PROC`,
  `HAIRSPRING_PROC_PID` or `HAIRSPRING_EVENTS_FILE` is a configuration error: Hairspring sets those. Under
  `minimal`/`empty`, an `env` key that is not printable ASCII, is empty or contains `=` is refused too, because Hermit
  cannot pass such a name (Hairspring also refuses control characters, which Hermit would accept); rename it or set
  `pass_env = false`.
- **`--env=HAIRSPRING_SEED=N` in `hermit_args` still overrides the seed** in every mode, as it did before: the name is
  skipped like any other name the target passes itself. The `-e` spellings Hermit reads are recognised, including `-e` in a
  cluster with `-u` (`-ueNAME=VALUE`).
- **`--base-env` is read case-insensitively**, as Hermit reads it (`--base-env=Minimal` is `minimal`).
- **Not added** under `host` or no `--base-env` flag (the guest already has everything), under an unknown mode, or when
  `hermit_args` contain `--config`, `--from` or `--image`. A run config file replaces an `--env` list given on the
  command line, and an image brings its own environment. For those three, with `pass_env` on, the run prints one
  warning per target: the program gets the variables only if the file or image passes them.
- **Hermit still forces** `ASAN_OPTIONS` and `LSAN_OPTIONS` (`detect_leaks=0`) in every mode.

The target key `pass_env` (a boolean on `kind = "process"` targets, default `true`) controls this. `pass_env = false`
gives the command line and the guest environment that earlier versions produced, in every mode. It is refused on
`sim` and `wasm` targets.

What it changes for results. The launch environment is an input to a schedule (see above), so a target that uses
`--base-env=minimal` or `empty` now starts its program from a different environment and can follow different
schedules for the same seeds. Every added value is fixed for a given target and seed, so the same input is expected
to keep giving the same schedule; that has not been measured. A result, rate or bundle obtained under
the earlier behaviour is for that configuration, which is `pass_env = false`. A change to the variable list in a
future version raises the version number recorded below, so bundles from either side report a change.

A bundle records the setting as `env.guest.passed` (below). Replaying an older `minimal` or `empty` bundle with the
default reports a changed environment, and a replay that does not fail exits `3` (inconclusive), never "fixed". To replay
it as recorded, set `pass_env = false` on the target. Replay a bundle with the engine that recorded it, or a newer one: an
older engine ignores the field and would replay a `hairspring-1` bundle without the variables, with no warning. The
bundle format version is unchanged.

Not run on a live Hermit by the change that introduced this: it was checked against a stand-in that models how the
pinned Hermit source (revision `25781c5c`) builds the guest's environment, not against a real Linux x86-64 Hermit.

### Recorded environment

The measurements above mean a recorded schedule depends on more than the seed and the Hermit flags. Two cases
seen in practice: a package install regenerated `/etc/ld.so.cache`, and the same seed then ran a different number
of loader branches before opening libc, so old recordings stopped replaying; and with a host-derived environment the
launch environment changed the schedule. Without a record, a bundle that fails to reproduce looks like
nondeterminism.

A Hermit bundle therefore records these fields (as `param.<name>` lines, which makes it a v3 bundle):

| Field | What it is | Safe to publish |
|---|---|---|
| `host.kernel_release` | `uname -r` | yes |
| `host.cpu_model` | first `model name` in `/proc/cpuinfo` | yes |
| `host.cpu_flags.sha256` | hash of the sorted CPU feature list | yes |
| `host.loader.ld_so_cache.sha256`, `host.loader.libc.sha256`, `host.loader.ld_so.sha256` | hashes of the loader cache, libc and the dynamic loader (glibc and musl, x86-64 and aarch64 locations) | yes |
| `host.loader.ld_so_preload.sha256` | hash of `/etc/ld.so.preload`, or `absent` | yes |
| `host.container` | `docker`, `podman` or `none`, from the usual marker files | yes |
| `hermit.path.sha256`, `hermit.version` | hash of the Hermit executable and the first line of `hermit --version` (left out if it does not finish within a second; asked again after an upgrade in place, because the answer is kept per executable hash) | yes |
| `env.base_env` | the `--base-env` mode in the target's `hermit_args`: `minimal`, `host` or `empty` (read case-insensitively, as Hermit reads it); `default` when the flag is absent (Hermit's own default applies); `unknown` when the value is not one of those | yes |
| `env.guest.passed` | whether Hairspring named its variables for the guest with `--env=NAME`: `hairspring-1` (version 1 of the list above) or `none`. A bundle recorded before the field existed reads as `none` | yes |
| `env.guest.names` | the sorted names of the variables the guest and the Hermit process are given; replaced by `env.guest.names.sha256` (a hash of the same list) when the list is too long to record | names can reveal what a deployment uses; check them before publishing a bundle |
| `env.guest.allowlisted.sha256` | hash of `NAME=value` lines for an allowlist of non-secret variables only (`PATH`, `LANG`, `LANGUAGE`, `TZ`, `LC_*`, `PYTHONDONTWRITEBYTECODE`, `PYTHONHASHSEED`) | yes. Values of every other variable are not recorded or hashed, since a hash of a short secret can be guessed offline |
| `target.exe.sha256` | hash of the program the command starts, only if it is a regular file (not of its arguments or input files) | yes |
| `target.command.sha256` | hash of the command line: the program as resolved (a path as given, joined to the working directory when relative; a bare name looked up on the guest's `PATH`) followed by every argument exactly as configured, each separated so `a b` and `a`, `b` differ. Paths are not canonicalised, because the text of a path is what a program can react to. | the arguments and path text themselves are never stored, but a hash is not a disguise for guessable text: anyone holding the bundle can hash candidate argument lists or program paths offline and compare. A short argument list, or a path such as `/home/<name>/project`, can be found that way. Treat it as public only if you are content for those guesses to succeed |
| `target.cwd.sha256` | hash of the directory the program starts in: the target's `cwd`, or, when it is unset, the directory the engine itself runs from (which the program inherits) | the path is hashed, never stored, but it can be guessed offline: anyone holding the bundle can hash candidate directories (for example `/home/<name>/project`) and compare, which can reveal a user name. Check before publishing a bundle from a directory whose name is sensitive |

Only these names exist. Each is declared in a registry in `hairspring-core` (`environment/registry.rs`): the engine
declares the host, guest and program fields it records for every backend, and the Hermit backend declares the
`hermit.*` and `host.loader.*` fields. A declaration gives the name, what a value looks like, and how a difference is
read: `must-match` (the environment changed, so a miss is not evidence the bug is fixed) or `informational` (recorded
for the reader, never a change). All eighteen fields above are `must-match`. A backend added later declares its own
fields in its own namespace, and no comparison code names a field. A bundle becomes v3 only when it carries one of
these names (or the list described next); a param with any other name in none of these namespaces is an ordinary replay
parameter and is not read as environment.

#### Bundles written by a newer build

A build ignores a field it does not know, so before this rule a bundle with a field added by a newer build could replay
on an older one as if the environment were unchanged, and a miss would print `NOT reproduced` and exit `0`. The header
version was not raised when fields such as `env.guest.passed` were added, so it cannot tell. Every bundle that records
an environment now also carries `param.env.fields`, the comma-separated list of the field names it recorded (a name is
prefixed with `~` when the writer reads a difference in it as informational). On replay, a build that finds a field it
does not know, either in that list or as a param in a namespace it owns (`host.`, `hermit.`, `env.` or `target.`),
says so and treats it as a change:

- `warning: environment differs: this bundle records environment fields this build does not know (<names>); it was
  may have been written by a newer build, so upgrade Hairspring to compare them`. The replay still runs. If it reproduces the
  failure, that stands (exit `1`). If it does not, the miss is a changed environment (exit `3`), never `NOT
  reproduced`. Up to eight names are listed and the rest counted.
- An unknown field is `must-match` unless the bundle's own list marks it `~` (informational), because a build cannot
  judge a field it cannot read. An unknown informational field is ignored.
- A build ignores `~` on a field it does know: it applies its own rule for that field, so a `~` in a bundle never
  makes a known field informational.
- An unknown field is never a reason to refuse the replay, including an unknown `host.loader.` field: only a changed
  hash of a loader field this build knows is refused. An unknown field only turns a miss into exit `3`.
- A list that cannot be read is reported as a malformed field and counts as changed. That covers an empty entry, an
  unsafe or over-long name (over 64 characters), a list of more than 4096 characters, a name listed twice (with or
  without `~`, in either order), and a known field that the list names but the bundle does not record (shown as
  `<name> (listed, not recorded)`). A param name that cannot be shown safely is reported as `(unreadable field name)`,
  not echoed.
- When a replay or confirmation also finds a concrete change, that line comes first and the unknown-field line after it;
  a confirmation's summary joins both.
- Known fields are compared exactly as before, so a bundle with the list and nothing unknown replays with no new
  warning.

What this cannot do. It works only in builds that contain it. A build from before this change does not read
`param.env.fields` and still ignores fields it does not know, so it can still give a false `NOT reproduced` on a bundle
from a newer build; the only protection there is to replay with a current build. A bundle written before the list
existed carries no list, so a build with the rule can catch an unknown field in it only by its namespace. The bundle
`build` value is the crate version and is not compared: it does not change between commits, so it cannot say that a
build is newer.

No path, host name or user name is stored: files are named by role, not by where they were found. A source the
host does not offer is left out rather than invented. On replay such a field is reported as `now unavailable`, and
that counts as changed: a recorded loader hash whose file is now missing refuses the replay, and a recorded
`hermit.version` that does not answer within the probe's second (or a missing `/etc/ld.so.cache`) makes a miss
exit `3`. A `--version` probe that gets no answer is not repeated for the lifetime of the backend; one that
could not be started at all is tried again by the next run or replay. Recorded values are
printable ASCII only, and the `.sha256` fields are lowercase hex (or `absent` for the preload file); a recorded value
that is not is malformed, is named in a warning, is not compared, and also counts as changed. The values are read when the run starts, before any trial or confirmation rerun, and they
are the same fields for every failure the run reports.

The command line and working directory are recorded as hashes (`target.command.sha256`, `target.cwd.sha256`), not as text. Replay always starts the program from the current configuration: it never silently takes a path from the bundle. A program whose behaviour depends on the text of its own paths can follow a different schedule when the same files run from a differently named directory (seen with a JVM, where the install path, the class path and the working directory are part of what the program reads), and the replay would then read as a mismatch even though everything else matches. So when either hash differs, replay says so (see below). Environment variable values are not recorded for this: only the allowlisted values already described are hashed, and the command line hash covers arguments, not the environment.

On replay, the recorded fields are compared with the current host. Each recorded field is checked on its own: a
malformed one is named in a warning and skipped, and the others are still compared.

- `warning: environment differs: <field> (recorded X, now Y), ...` lists the fields that changed (hashes are
  shortened to 12 characters; after eight fields the rest are counted as `and N more`). The replay still runs. If it
  does not reproduce the failure, the trace says that the environment differs, so the miss is not evidence the bug is
  fixed.
- `warning: command line or working directory differs from the recording (<fields>): replay started the program from the current configuration; a program that reads its own paths can follow a different schedule` appears when `target.command.sha256` or `target.cwd.sha256` differs, in addition to the `environment differs` line that names the field. The replay still runs. A miss then counts as a changed environment (exit `3`), and the replay's last step says `possible cause: the command line or working directory differs from the recording`. Replay cannot show the old command or directory, only that it differs, because only a hash was recorded; replay from the same absolute paths as the recording.
- A bundle from before these two fields existed, which has an environment but not `target.command.sha256` and `target.cwd.sha256`, replays as before and prints `warning: target.command.sha256 and target.cwd.sha256 were not recorded: a changed command line or working directory would not be noticed`. Nothing is compared, so that is not counted as a difference.
- If a `host.loader.*` hash changed, replay is refused, because the schedule itself is unreliable. The refusal is its
  own error kind, not an internal error: HTTP 409 on the REST API, and a tool error that starts with `environment
  mismatch` on MCP. `hairspring replay --allow-environment-change`, `"allow_environment_change": true` on
  `POST /api/replay` and the `allow_environment_change` argument of the MCP `replay_bundle` tool replay anyway and
  still return the warnings. The default is always strict.
- A bundle recorded before this existed prints `warning: no environment recorded in this bundle` and replays as
  before.
- `warning: hermit.path.sha256 was not recorded: a different Hermit build would not be noticed` appears when the
  bundle has an environment but no Hermit hash, and `... was not recorded and cannot be read now: ...` when the hash
  cannot be read on this host either. Nothing is compared in either case, so the line says so instead of staying
  silent. A hash that was recorded but cannot be read now shows as `hermit.path.sha256 (recorded X, now unavailable)`
  in the `environment differs` line.
- `warning: malformed recorded environment fields, not compared: <fields>` names recorded values that are not valid;
  they count as changed.

`hairspring replay` exit codes: `0` not reproduced on the environment it was recorded in (or one that cannot be
compared), `1` reproduced, `2` error (including a refusal), `3` not reproduced on a changed environment. `3` is
inconclusive: it does not show the bug is fixed. The API returns the same fact as `environment_changed` in the replay
result.

Recorded as plain params, outside the environment fields above: the Hermit flags a target sets (`hermit_args`, which
includes Hermit's global `--seed` when the target passes one), the scheduler flags (`scheduler`) and the virtual-time
epoch (`epoch`, which replay takes from the bundle). Replay and `hairspring confirm` refuse a bundle whose
`hermit_args` or `scheduler` differ from the target's, naming both values, so a changed global seed is refused (exit
`2`) rather than reported as a miss. When a target passes no `--seed`, Hermit's own default applies; which Hermit build
that was is covered by `hermit.path.sha256` and `hermit.version`. The Hermit flags are stored as text, so do not put a
secret in `hermit_args`.

Not recorded yet: the Hermit commit, hashes of declared input files (a target has no declared inputs today; only the
program, `target.exe.sha256`, is hashed), the `--tmp` pre-seed, and the Hairspring commit (`build` is the crate
version). The environment is compared by `hairspring confirm` (see [Confirming a failure](#confirming-a-failure)), but
not by the search's own three reruns or on bundle import. Each new field needs its name added to the fixed list in
`hairspring-core`.

Upgrade order: a server that predates v3 rejects a v3 bundle (it does not recognise the header). Upgrade the server
before the workers that send it bundles.

Rollback: a server rolled back to a version that predates v3 cannot replay the v3 bundles already stored, because it
rejects the header. Older readers ignore the extra `param.` lines, so the only change needed is the first line,
`hairspring-bundle v3` to `hairspring-bundle v2`, edited by hand. Rolling back without doing that is not supported.

The 409 body from `POST /api/replay` is `{"error": "<short text>", "code": "environment_mismatch"}`; the MCP tool
error has the same `code` in `structuredContent`.

### Confirming a failure

The search confirms a failing seed by running it again three times and comparing a behaviour hash. That is weaker than
what it takes to trust a finding, so `hairspring confirm <run-id | failure-id | bundle>` runs explicit, recorded checks.
For a run or failure id every check is stored; for a bundle file, `-` or a bundle hash it is only printed.

| Check | What it does | Passes when |
|---|---|---|
| `same_seed_rerun` | the seed run again `--reruns` times (default 3, at most 10), each with a fresh private directory, the pinned environment and stdin from `/dev/null` | every rerun fails the same way: the same kind of failure, the same property, the same behaviour hash and the same schedule fingerprint as the recording |
| `bundle_replay` | the bundle replayed, with the environment check | the failure repeats; a miss is a failure of the check only on an environment that matches the recording |
| `fixed_control` (`--control <target>`) | the same seed, scheduler flags, Hermit flags and guest environment on a second target that runs the fixed build | the fixed build is clean at the seed. A control whose flags differ is not a control and nothing is run. The working directory, the `--tmp` pre-seed and the events transport are not compared. It says "the fixed build does not fail at this seed", never "the same interleaving": a different build is a different schedule |
| `strict_verify` (`--strict-verify`) | `hermit run --verify --verify-allow=both --verify-strict --verify-json=F` (two runs) | the result file says `verified`, `bitwise_parity` and a `matched` verdict, and the verify run failed the way the recording did |

**What the strict verify requires.** Hermit's `--verify-allow` is the exit status the guest is *required* to have in both
runs: `success` (Hermit's default) requires 0, `failure` requires non-zero, `both` accepts either. The strict verify
passes `both`, so a guest that exits 0 (a target that signals its finding through output) and one that exits non-zero
can both be verified. Earlier versions passed `failure`, which made Hermit reject a guest that exits 0 after its first
run and skip the second (issue 119). With `both`, Hermit still compares the exit status of the two runs and reports a
difference as a divergence, but nothing in its result says the guest failed. So the check passes only when both of these
hold:

- Hermit's result file says `verified`, `bitwise_parity` and a `matched` verdict;
- the verify's own run failed the way the recording did: a violation of the same kind as the recording and, where the
  recording names a property, the same property. (The output hash is not compared; Hermit prints the guest's output
  once, after a match.) A recorded deadlock cannot be verified this way: in the Hermit this is pinned to, a deadlock
  during a verify is not a result: Hermit records the verify as `no_result`: `container_failed` on a backend whose scheduler runs in a container child, such as ptrace, or `run_failed` with `deadlock` on DBT. The check is `inconclusive`.
  The same holds for a target whose bug is a hang (`hang_is_violation`): the verify always reaches its time limit, so
  the check is `inconclusive`. Both are safe: neither can verify a finding.

If the runs matched but the guest did not fail the recorded way (for example it did not fail at all, because the
failure depends on how many runs came before), that is a miss and is handled as the rerun check handles one: `fail` on
an unchanged environment, `inconclusive` on a changed one, with the reason under `mismatch`. A verify run that could
not be judged is `inconclusive`. A divergence is `fail`. A strict verify that is `fail` or `inconclusive` never moves a finding below where the other checks put it;
only a `pass` lifts it to `verified`.

**What the check's detail shows when no verdict was reached.** The check is `inconclusive`, never a pass or a fail, and
the `inconclusive` detail says which of these happened:

- the verify timed out: `the verify run timed out after N s, so it says nothing`. N is the limit the run had, rounded
  up to a whole second: twice a single run's time, or what is left of the wall budget when that is less (a run is never
  given less than 1 s);
- Hermit could not run the verify (its result file has verdict `no_result`, or `infrastructure_error` with a skid
  overshoot, or the run was an infrastructure failure): `Hermit could not run the verify: <reason>`. The reason is
  Hermit's `no_result_reason` (or, for `infrastructure_error`, its `infrastructure_error`), an object tagged by `kind`,
  written as `kind(field=value, ..)` with the fields in alphabetical order and null fields left out. A rejected first run
  reads `first_run_rejected(exit_code=0, stderr_bytes=3003, stdout_bytes=128)`; others are `run_failed(detail=.., failure=..,
  run=run1)`, `container_failed(disposition=exited(code=125), run=run1)` and `skid_overshoot(count=2)`;
- the two runs differed but a host file the guest opened changed during one of them (`infrastructure_error` of kind
  `host_input_changed`): `the two runs differed, but a host file the guest opened changed during run N: <path>, so the
  difference is not counted against the guest`. Hermit found this after comparing the runs, so it is not worded as a
  verify that could not run;
- Hermit left no result file, or one that is too large, unreadable or not JSON: a message saying so.

Where Hermit printed an `Error:` line, the detail ends `; Hermit said: <line>`. That line is the first line of Hermit's
standard error that contains `Error:` (the guest's standard error is on the same stream), cut to 300 characters, and it
is left out when the detail already contains it.

Each check ends as `pass`, `fail`, `inconclusive` or `skipped`, with counts of the runs that passed, failed or could
not be judged. A rerun that cannot be judged (a timeout, a Hermit fault, an events fault) is counted apart and is never a
pass or a miss. A check that did not run because the caller cancelled, or the wall budget (`--wall-secs`, at most 600)
was used up, is stored as `skipped` and says why. The budget and the cancel reach every run, the replay and each skid
retry included: a run is given only what is left of the budget (at least one second), and a rerun, replay or control the budget cut short
is `inconclusive`, never a miss, a hang or (where a hang is the bug) a violation.

**Cancelling.** A cancelled confirmation is recorded as `skipped` for a caller that uses the progress callback (the
server and the embedded engine) and for Ctrl-C on `hairspring confirm`. Ctrl-C kills the Hermit processes still in the
guest's process group, as a timeout does (a child that calls `setsid` leaves the group and is not killed), and the check
that was running, if any, is recorded as `skipped` with the detail `cancelled`, like the checks after it, so an
interrupted confirmation never lifts or withdraws what an earlier one found. The command exits 130.

**The environment.** The host is compared with the bundle's recorded environment once, before anything runs. If a
loader field differs and `--allow-environment-change` is not given, nothing runs: the rerun and replay checks are stored as
`inconclusive: environment differs`. If another field differs, the checks run, and a miss is `inconclusive: environment
differs`, never a failure and never "nondeterministic". `hairspring confirm` exits 3 for it.

**Another backend.** A bundle records the backend that produced it. Confirming one against a target that runs on a
different backend runs nothing: the confirmation stores one inconclusive `bundle_replay` check whose detail says
`ran: false` and `environment_changed: true`, and `hairspring confirm` exits 3. `hairspring replay` does the same. A
confirmation that ran nothing is stored, but it is not read when the failure's finding is derived: it cannot confirm,
withdraw or lift a finding, and the finding stays as the earlier confirmations left it. A bundle written before bundles
named their backend reads as `sim`, so the message for a bundle from `sim` says it may be one that records no backend.

**Skid overshoot.** With `skid_margin` set, Hermit panics when a preemption lands late. That run is infrastructure, not a
verdict. A confirmation retries it once at the same flags, then once at double the margin (up to Hermit's limit). A run at
a higher margin is a different schedule: it cannot count toward the reruns (the check is then `inconclusive`, with a
`caveat` and `skid_margin_doubled: true`), but it can count for the control, with the same caveat recorded.

**No logging.** A target whose `hermit_args` carry `--log`, `--log=...`, `-v...` or `--verbose`, or whose Hermit
environment carries `HERMIT_LOG`, cannot be confirmed (a clear error, nothing run): enabling logging changed a guest's
path.

**The finding.** Its state is derived from the stored checks alone, and from ONE confirmation: the newest that
finished (nothing skipped), or, when none finished with an answer, the newest that got one before it was cut, with its
skipped checks counting for nothing. A confirmation in which a check is `inconclusive` is passed over when its other checks show nothing
against the finding so far and nothing beyond it. A rerun or a replay that missed, or a control that failed, always counts
against a finding on the ladder. After `not_reproducible` only a rerun or a replay that shows the failure counts, or
one that saw the seed fail in another way (the dhyve backend tells the two apart; the finding is then `candidate`). After
`control_failed` only a miss or a control that passed counts. A seed that fails in another way does not lower a stronger finding. A confirmation that is passed over is stored and listed;
`hairspring confirm` then says that it changed nothing and shows its checks. The exit code comes from the checks of the
confirmation just made and from nothing before it: 1 when they confirm or verify the failure, 0 when they say
`not_reproducible`, else 3. It is also 3 when one of them gave no answer or did not run, for example a strict verify that
was asked for and could not run, whatever the finding is. Checks
taken at different times are never mixed, so an old strict verify does not lift a newer confirmation to `verified`, a
newer cancelled confirmation does not revert a finished one, and "under the recorded environment" needs the reruns
and the replay of that same confirmation (the same identity, unchanged).

| State | When |
|---|---|
| `candidate` | no check has repeated the failure (also while the only results are inconclusive or skipped, or the seed failed in another way) |
| `rerun_repeated` | the reruns repeat it; no replay of the bundle has yet. This is not "reproduced", and the claim wording never says so |
| `confirmed` | and the replay does too |
| `verified` | and the strict verify agrees |
| `not_reproducible` | a rerun check or the replay failed on an unchanged environment |
| `control_failed` | reruns repeat it but the fixed build still fails at the seed |

Only `confirmed` and `verified` reach the claim wording: a generated sentence says "Reproduced (confirmed|verified)" for
them, names the environment ("under the recorded environment", or "environment not pinned by a recorded identity" when
the bundle recorded none or the host differs), and uses no other state. For a claim the state is derived from the
confirmations of trusted runners only: a stored check from a runner that is not trusted never opens a claim, and cannot
lift or complete what a trusted runner found. The word "found" is never generated.

Stored checks are served by `GET /api/failures/{id}/checks` and the `get_failure_checks` tool; the command and notes
a runner reported are under `guest`, and the runner's own id is stored but never served. The answer names the
`confirmation_id` the finding is derived from, and `latest_without_answer` is the id of the newest confirmation when it changed nothing because of inconclusive checks (else `null`). The tool's answer is cut to fit one reply (the oldest checks first,
never the ones the finding comes from, with `truncated` and `checks_omitted` saying so); the REST endpoint serves all of
them. `hairspring show` summarises the findings of a run. `hairspring confirm --json` prints one JSON document: an
object for a failure id or a bundle, an array with an entry per failure for a run id. The lines `hairspring confirm`
prints are those of the confirmation the finding comes from, and it says when the one just stored did not finish. When that one was passed over, its own lines come first.

The web UI's failure page shows the same facts under "Confirmation" and "Checks". It starts nothing: it reads
`GET /api/failures/{id}/checks` and shows the finding with its four rungs (`candidate`, `rerun_repeated`, `confirmed`,
`verified`, the current one marked) and the two ends that are not rungs (`not_reproducible`, `control_failed`). The
table lists every stored check with its result, its counts as recorded, what the runner said about the environment
("Environment differs from the recording" for an `environment differs` note or `environment_changed` of `true`), whether
the runner was trusted, and whether the check belongs to the confirmation the finding comes from. A finding word the page
does not know is shown as sent with a neutral "Unknown" badge. Above the table it says what Pass and Fail mean (for the
rerun and replay, Pass is that the failure repeated; for the strict verify, Pass is that the result file says verified
with bitwise parity and a matched verdict and the verify run failed the way the recording did, and Fail is that the verify
did not agree with the recording; for the fixed control, Pass is that the fixed build is clean), and below it
says so when a check counted towards the finding came from a runner that is not trusted. A failure with no stored checks
shows "No checks recorded. This failure has not been confirmed." with the `hairspring confirm <failure id>` command to
run, and says it needs Hermit, which runs on Linux on x86-64.

**What a stored `command` is.** A record of the invocation, not a line to paste and run. It names the program by file
name, leaves out the per-run plumbing (summary file, events directory) and shows the strict verify's result file as
`verify.json`. A real run clears the guest's environment and rebuilds it, sets `HAIRSPRING_SEED`, the backend's
`extra_env` and the events variables outside the command line, and runs in a private directory, so pasting it into a
shell does not reproduce the check. It includes the target's full command and `hermit_args`, and every reader of the
check (REST, MCP, the web UI, `hairspring show`) sees it: **do not put credentials in a target's arguments**, they are
stored and served as written. Secret-looking values are not redacted, because a partial redaction would give false
comfort.

**Storage and retries.** A confirmation is stored under an id derived from its content (the failure, the runner and
every check), so a retry of the same report stores nothing twice; a new confirmation differs at least in its times.
Checks list by time and then by the order they were written. A failure holds at most 200 checks: a confirmation that
would pass that drops the oldest whole confirmations to make room, so the newest checks are kept; untrusted confirmations go before trusted ones. A report the cap already dropped can be sent again and is stored as the newest. (No remote reporting path exists yet, so neither is reachable today.) Text is cut by
bytes (after JSON escaping) to fit the 16 KiB column, so a long or wide-character value is shortened and never refuses a
confirmation.

**Known limitation: simulation targets.** A failing seed from a simulation (`sim`) target, in a sweep or a search, cannot be confirmed: `hairspring confirm` stops with ``error: no backend available for target kind ``confirm` is not supported by the sim backend` `` (the stray backticks are in the message) and nothing is stored. Only `process` and `compose` targets can be confirmed.

**Sweep failures: one row for each property's first failing seed.** A sweep stores a failure row (with its trace and
replayable bundle) for the lowest failing seed and for every later seed at which a property failed for the first time.
Two properties that first fail at the same seed share one row, and a property that fails again at a later seed gets no
further row, so a sweep in which only one property fails has one row, as before. The exception: if the lowest failing
seed is a failure that names no property (a non-zero exit or a `HAIRSPRING_VIOLATION:` line), a property that fails at
a later seed still gets a row of its own, because the claim gate needs that property's first failing seed confirmed;
that run has two rows, and the property may have failed at the first seed too, unnamed.

The sweep does not run the confirmation pipeline by itself. What each row carries is the sweep's own rerun note (its
message says how many reruns of the seed matched). To confirm, run `hairspring confirm <run id>`: it confirms every
failure of the run in turn and stores the checks for each. The claim gate needs every first-failure seed confirmed that
way.

To do that as the sweep ends, add `--confirm` to `hairspring test --sweep`. After each target's sweep it confirms every
failure row the sweep stored, with the defaults of `hairspring confirm` (three same-seed reruns and a replay of the
bundle; no control and no strict verify, so use `hairspring confirm <run id>` with `--control` or `--strict-verify` for
those), stores the checks and prints each result after the sweep's report. Ctrl-C behaves as it does for
`hairspring confirm`: the checks that finished are stored, the rest are recorded as skipped, and the command exits 130.
The exit status stays the sweep's (1 when a property failed); the findings are in the printed text. A `sim` target in the sweep is swept as usual and then skipped with a printed note, because it cannot be confirmed, and later targets still run. If confirming a `process` target's failures fails (for example its bundle is missing), the error is printed, the later targets still run, and the command exits 2 once they have. `--confirm` needs
`--sweep` and `--format text`. It works on the command line only: the server does not schedule confirmations for
finished sweep runs, and remote workers do not run them, so a sweep run on a server still needs `hairspring confirm`.

A sweep stores at most 16 rows; a property whose first failing seed comes after that has no row, and the run's claim
stays withheld. The server refuses a result with further failures unless the run is a sweep with a first failure, the
seeds rise strictly after that failure's, and the bundles total at most 1.5 MiB (a result travels in one request of at
most 2 MiB). Rows are read in the order they were written, which is seed order. No stored data changes: the failures
table already held any number of rows for a run, and a sweep stored before this change has the rows it had.

**Other limits.** SQLite allows one writer at a time. A write takes the write lock when its transaction begins and waits
up to 5 seconds for another process to finish; if the file is still locked after that it fails with
`storage error: database is locked` and should be retried. The local runner label comes from the process, so it is not the same worker identity in the CLI and in the embedded
engine (or across restarts): a confirmation is attributed to the process that ran it, and the two are not treated as one
runner.

### Not measured / not possible

- **macOS**: there is no supported path to system-level determinism. Apple Silicon exposes performance
  counters only through private APIs, Docker Desktop has no `/dev/kvm`, and rr does not recognise the CPU.
  Hermit is x86-64 Linux only. macOS gets levels 1 and 2.
- **Cloud VMs**: Hermit prefers hardware performance counters (its README says it can run without them with
  fewer preemption points). We tested only bare metal. We did not test an ordinary cloud VM.
- Stock microVM snapshots (Firecracker, etc.) are not deterministic after restore (timers, interrupts,
  entropy); we did not build on them. A deterministic hypervisor (as Antithesis built) is out of scope.
- QEMU TCG record/replay was not measured.

## Honest statistics

- Branching beat restart-from-scratch by about 3.5x (median 235 vs 814 steps, mean 272 vs 1181, 300 trials) on
  a toy lock-lease target. That is one target; your system will differ.
- The in-process doctor detects ordering leaks probabilistically: with two deliverable messages a `HashMap`
  order leak shows up roughly half the time per opportunity, so check many seeds.
