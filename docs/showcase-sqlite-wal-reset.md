# Showcase plan: reproduce the SQLite WAL-reset bug

## How to repeat the result

The numbers below come from the scripts in [experiments/sqlite-wal](../experiments/sqlite-wal), which are an experiment
log, not a product feature. They were run on one machine (Intel Xeon E5-1410 v2, Ubuntu 24.04) and the scripts carry
that machine's paths. What follows uses only commands that are already in that directory; it was not run again when this
section was written, and what you get on another machine is not covered by anything here.

You need Linux on x86-64 with hardware performance counters (see [quickstart.md](quickstart.md#what-you-need)), Hermit
installed with `bash scripts/install-hermit.sh install`, `gcc`, `python3` and `curl`. The original runs used
`rrnewton/hermit` at commit `25781c5c48d47c316324fd912b7dcafa394c339a`. The pinned build the installer makes is the same
commit from a fork plus a replay patch, so it is not the identical build.

1. Fetch and check the two SQLite amalgamations (3.51.2 affected, 3.51.3 fixed) and build the unmodified workload:
   `cd experiments/sqlite-wal && ./setup.sh`. The unmodified build is the case with 0 violations in the numbers below.
2. The assisted case needs SQLite 3.51.2 patched with a delay at the checkpoint's header check:
   `python3 patches/patch_jdelay.py sqlite-amalgamation-3510200/sqlite3.c <patched sqlite3.c>`, then compile
   `src/walwork8.c` against the patched file the way `setup.sh` compiles `src/walwork9.c`, and name the program
   `walwork8-jdelay-3510200`. Do the same with `sqlite-amalgamation-3510300` for 3.51.3. No script does this step.
3. Run one assisted case under Hermit: `scripts/pilot6_worker.sh jc100d 3510200 3 r1` (kind, SQLite version, seed, a tag).
   The script sets `H` (the Hermit binary) and `D` (the directory holding the programs and the results file) at its top:
   change them to your paths, and make `/dev/shm/hs2`. It appends one line to `$D/pilot6.results`. Use `jc100` instead
   of `jc100d` for the skid-margin-25 runs and `3510300` for the fixed version.
4. The 28-seed arms and the other phases are driven by `scripts/pilot6_run.sh`, which also hard-codes paths. The native
   comparison is `scripts/native3.sh VER SECONDS DIR "ARGS" LOGFILE`. It runs `walwork7-VER` unless you set
   `BIN=walwork8-jdelay` (the patched program from step 2, with `-VER` added to its name), and the patch reads
   `HS_DELAY_BASE_US` and `HS_DELAY_SPREAD_US` from the environment (the Hermit runs set them to 100 and 300).

The results files from the original runs that are in the repository are `pilot.results` to `pilot7.results` and
`sweep.results` to `sweep6.results`, in `experiments/sqlite-wal/logs`. The README there also names `native_mode4*.log` and
`spike*.log`; those files are not in the repository, so the native figures cannot be checked from it.
Nothing here finds the bug without the patch; see the status below.

**Status: assisted reproduction achieved; unassisted finding not achieved.** Under Hermit (`--chaos --max-timeslice=1000000`,
seed 3) a targeted, single-process workload on SQLite 3.51.2 built with a `nanosleep` inserted at the WAL checkpoint's header
check loses exactly one committed transaction (`committed=300 counter=299 rows=299`) in 6 of 6 runs (4 at the default skid
margin, 2 at skid margin 25) and shows 0 violations in 29 runs on 3.51.3 under the same flags (including seed 3 twice);
1 of 28 seeds hits. The sleep's length did not matter in the range that hit; its effect is inferred to be turning the check
into a scheduling point. Natively the same jittered patch hits 186 of 1641 runs on 3.51.2 and 0 of 2363 on 3.51.3. On the
unmodified 3.51.2 build there were 0 violations in 11,611 dangerous-window executions across 56 distinct schedules (95% upper
bound 3/N, which is uninformative). `--verify` passes at skid margins 100, 50 and 25. Not claimed: finding the bug without the
patch, any rate comparison with other tools, a generic workload, or cross-process behaviour. Details, logs and method notes:
[experiments/sqlite-wal](../experiments/sqlite-wal).

## The bug

From SQLite's WAL documentation: a data race that can corrupt a database or lose committed writes.

- Affected: SQLite 3.7.0 (2010) through 3.51.2 (2026-01-09). Fixed in 3.51.3; backports exist for 3.44.6 and 3.50.7.
- Needs: WAL mode, **two or more connections** to the same database (threads or processes), and tight timing.
- Sequence (as documented): a checkpoint completes; a second checkpoint starts shortly after; while it starts,
  another connection commits a transaction that resets the WAL; due to a data race the second checkpoint does not
  notice the reset and leaves a wrong field in the WAL-index header; later transactions grow the WAL past the
  first checkpoint's threshold; a third checkpoint then skips part of a transaction, so committed data never
  reaches the database file.
- Antithesis reported finding it in about 15 minutes with a generic workload (concurrent writers and checkpoints
  plus integrity checks).

## Why it is a good fit

It is exactly the problem Hairspring's Linux backend exists for: a rare interleaving of real, unmodified C code that
needs controlled scheduling, found by a generic workload plus a strong property. On the Ubuntu 24.04 machine we used, Python's SQLite library reports 3.45.1, inside the affected
range. A distribution may have backported the fix without changing the version string (check
`apt changelog libsqlite3-0`), so the plan below builds 3.51.2 and 3.51.3 from source for a reliable comparison.

## Plan

1. **Workload** (a small C program, run under Hermit): N writer connections doing short write transactions with
   unique, checkable rows, and one or two connections issuing `PRAGMA wal_checkpoint(...)` in a loop, all on one
   WAL-mode database file (in a directory outside `/tmp` and the home directory, which Hermit replaces/restricts).
2. **Property**: after the workload, reopen the database; every committed transaction's rows must be present and
   `PRAGMA integrity_check` must return `ok`. Print `HAIRSPRING_VIOLATION: <what is missing>` otherwise.
3. **Targets**: `sqlite-3.51.2` (affected) and `sqlite-3.51.3` (fixed), same workload, built from the amalgamation.
4. **Exploration**: `kind = "process"` under Hermit with random scheduling (and `--chaos`), 100s of seeds.
5. **Success**: a failing seed on 3.51.2 that reproduces 3/3, and the same number of seeds passing on 3.51.3.

## Risks (why this may not work first time)

- **The race window is tiny.** Hermit preempts guest threads by counting retired branches; whether it can land a
  preemption inside the specific window depends on its timeslice granularity and scheduler heuristics. This is
  the main uncertainty and the reason the first step is a feasibility spike, not the full harness.
- **Threads versus processes.** The documented bug applies to both; the WAL index lives in a shared-memory file
  mapped by every connection. How Hermit schedules multiple processes sharing an `mmap`ed file is untested.
- **Speed.** Hermit runs are roughly an order of magnitude slower than native, which limits seeds per hour.
- **File locking** (`fcntl`) and `mmap` semantics under Hermit's sandbox are unverified for this workload.

## First spike (about an afternoon)

On the Linux bare-metal box: build the workload with the system SQLite, run 50 seeds under Hermit with
`--sched-heuristic=random`, and see whether (a) it runs at all, (b) results vary by seed, (c) any seed violates
the property. If (a) and (b) hold, scale up; if not, adjust the preemption settings before investing further.
