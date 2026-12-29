# Python asyncio exploration

**This is experimental. It is not covered by the [support matrix](support-matrix.md), and we have published no results for
it.** Python's status in that matrix is unchanged: not supported on that build (the probe program did not complete under
Hermit).

Some `asyncio` bugs only appear when two things finish in an unlucky order, or when a task is cancelled at the wrong
moment. `hairspring.explore` runs a small `asyncio` program many times on an event loop it controls, and tries different
timings and cancellation points. When a run fails, it saves a file that replays the same steps.

You need CPython 3.12 or newer, on Linux or macOS, and nothing outside the standard library. You don't need Hermit, a
virtual machine or the `hairspring` command. The code is part of the [Python SDK](python-sdk.md), in `sdks/python`.

Before you rely on it, you should know that:

* **It covers one event loop in one process.** It doesn't explore threads, other processes, sockets or real time, and it
  stops with an error if your program uses them. "What is refused, and what is pinned" has the full list.
* **It's separate from the rest of Hairspring.** `hairspring test` doesn't run it, and its results don't appear in the web
  UI or the results store. It saves failures in a format of its own (`hairspring-asyncio-failure/1`), not as bundles.
* **A pass doesn't show that your program is correct.** It only means that the schedules and cancellation points it tried
  didn't fail.
* **A failure is a lead until you've checked it.** The loop is a controlled version of the standard `asyncio` loop, so see
  "Checking a failure against the stock event loop". With `--order free` it can report orders that can't really happen.

## Try it

Run these from the root of a copy of this repository. The first and third commands are meant to find a bug and exit with
code 1. The last one replays the failure, so it exits with code 1 too:

```bash
export PYTHONPATH=sdks/python/src
EX=sdks/python/examples/explore

# A wake-up is lost when the releasing task is cancelled: cancel the task named "holder" at each suspension point
python3 -m hairspring.explore $EX/lost_wakeup.py:buggy --cancel holder
python3 -m hairspring.explore $EX/lost_wakeup.py:fixed --cancel holder

# A worker removes a map entry that is no longer its own: 50 seeded schedules
python3 -m hairspring.explore $EX/map_entry.py:buggy --seeds 50
python3 -m hairspring.explore --replay .hairspring/asyncio/<the file it printed>.json
```

| Example (`sdks/python/examples/explore/`) | The bug | Found by | The failure |
|---|---|---|---|
| `lost_wakeup.py` | `release` awaits before it wakes the next waiter; cancelled there, nobody is woken | `--cancel holder` | deadlock |
| `closed_connection.py` | a pool drops a closed connection on release and never wakes the waiter; the server's reply and its dropping the connection can arrive in either order (`external`) | `--seeds 50` | deadlock |
| `cache_poison.py` | a cancelled load leaves its key "in flight" for ever | `--cancel first` | deadlock |
| `map_entry.py` | a finishing worker deletes whatever is stored under its key | `--seeds 50` | failed `always` |

Each file has a `buggy` and a `fixed` version. Our tests run the same search on both, and it finds the bug in the first and
reports nothing for the second. We wrote these examples for this project.

## Writing a scenario

A scenario is an `async def` with no arguments, in a module you can import (`pkg.mod:name`) or a file
(`path/to/file.py:name`).

* **Build all state inside the function.** State kept at module level survives from one run to the next, and the
  determinism check will report the runs as different.
* Check properties with the SDK's `hairspring.always(cond, id, msg)` (and `unreachable`). During a run the SDK's
  recorder is swapped for the explorer's, so nothing is written to the guest event stream. `sometimes` and `reachable`
  have no trial-level failure and are ignored.
* Give the task you want cancelled a name: `asyncio.create_task(coro, name="holder")`. The first task created with that
  name is the target.
* The scenario ends when its own coroutine returns. Tasks still running are then cancelled (as `asyncio.run` does) and
  given a bounded number of steps to finish. A bug that only shows after the scenario returns is not seen: wait for the
  work you care about.
* In cancel mode, catch the cancellation of the target (for example `asyncio.gather(task, return_exceptions=True)`). A
  `CancelledError` that escapes the scenario is reported as an error, not a finding.

## What the loop does

The default mode explores **only schedules the stock CPython loop could produce, under a timing model** (how long
each step takes, when an outside event completes: see "What the seed varies" below), not every timing a real machine could
have. The loop is the stock
`BaseEventLoop` with its own `_run_once` (so each Python version's own code, not a copy), a virtual clock and a selector
that never blocks. So by default:

* **The ready queue is first in, first out**, as documented for `call_soon`. Due timers are appended to it at the start of
  an iteration, and only the callbacks that were ready at the start of an iteration run in it. Timers with one deadline
  keep the stock loop's order (the stock loop's own heap), and a timer never fires early. Two tasks created one after
  the other start in that order; `gather` of three coroutines runs them in order.
* **Virtual time.** `loop.time()` starts at 1000.0. Nothing sleeps for real: when nothing is ready the clock jumps to the
  next timer's deadline, and with no timer that is a deadlock. `time.monotonic()` and `time.perf_counter()` return
  `loop.time()` exactly, as on the stock loop; `time.time()`, `process_time`, `thread_time`, `clock_gettime` and the
  no-argument `gmtime`, `localtime`, `ctime`, `asctime` and `strftime` follow the same clock (see "What is refused").
* **What the seed varies** is what really varies on a real loop. (1) *How long each step takes.* After every callback
  the run draws a duration: usually none, otherwise 0.001 s, 0.1 s, or "until the next timer is due" when that timer is at most 1 s away (`MAX_STEP_SECONDS`).
  No step lasts longer than that, so a 600 s timeout is never fired by one long step. Seeds in three
  groups (seed modulo 3) draw a duration never, rarely or often, so some seeds give the stock loop's own timing exactly.
  A timer that falls due during a long step runs in the next iteration, after what is already queued, so timers land at
  different places among ready work. (2) *Outside events*, below.
* Every choice is recorded as a small integer, 0 being the plain option (no time, the shortest outside wait). Shrinking
  moves towards all zeros.

### Modelling I/O: `external`

```python
from hairspring.explore import external

reply = await external("server reply", result=b"ok")
```

`external(name)` waits for an outside event whose completion time is unknown (a network reply, a disk write, another
service). It completes after a delay the seed chooses (0, 0.01, 0.1 or 1 virtual second), so two events started
together can complete in either order. It is the way to model I/O: use it where the real program would wait on the
outside world, because real sockets are refused. It raises `RuntimeError` outside this tool.

### `--order free`: opt in, may report the impossible

`--order free` instead shuffles the ready queue: any ready callback may run next, except that what one source scheduled
with `call_soon` keeps its order. It explores orders **no real loop produces** (a task created second can start first), so
it reports bugs in correct programs: `gather(w(0), w(1), w(2))` can finish in order 2, 0, 1 there. Every finding and
replay made with it prints a note saying so. Use it to look for code that depends on an unspecified order, never as
evidence of a bug on its own. (The earlier `--order source` is removed: it was a weaker shuffle with no stock-loop
justification.)

### What is a failure, and caps

A **failure** is any of: an exception that leaves the scenario (exception groups included); a failed `always` or a reached
`unreachable`; a **deadlock** (nothing runnable and no timer pending while the scenario has not finished; the message
lists the tasks still waiting; but if another thread is running, or a Python signal handler was installed before the run,
either could end the wait, so that run is **inconclusive**, not a deadlock); a task that raised and was never awaited; an exception inside a callback. `SystemExit` ends the program rather than failing it, so a scenario that raises it is an
**error**, never a pass. Other `BaseException`s are findings.

A run stops after `--max-steps` callbacks (default 100000), `--max-time` virtual seconds (default 3600) or `--max-wall`
real seconds (default 10). Hitting any of them is **inconclusive**, never a pass.

The real-time limit uses `SIGALRM` (`signal.setitimer`), so it works on Linux and macOS in the main thread only; in
another thread, or with `--max-wall 0`, there is no limit. It raises a `KeyboardInterrupt` subclass, so a program's
`except Exception` does not swallow it; a program that catches it anyway still ends **inconclusive**, because the run
records that the limit was reached. The alarm is armed only around the program, so it cannot fire in the code that sets
up and restores the patches, which use the saved `signal` functions. Once it has fired, no further property failure is
recorded (a program's own `finally` may assert things that only hold when it finished), so the result is inconclusive
unless a property had already failed. The default `SIGALRM` action is put back afterwards; a run that ended within 50 ms
of the limit first waits 5 ms for an alarm that raced with clearing the timer. It cannot interrupt a call that is stuck inside C code that does not return to
the interpreter, and it is a real-time limit, so which runs hit it can differ between machines; the failure file does
not depend on it.

## The two searches

* `--seeds N` (default 100, from `--first-seed`, or one `--seed`): one run per seed.
* `--cancel TASK` (default 10 seeds): for each seed, a counting run finds how many times `TASK` suspends (K). Then it runs
  K more, each cancelling the task once at its 1st, 2nd, ... Kth suspension. A task that is not found is an error.

**Which cancellation points are reachable.** On the stock loop a cancel is a call to `task.cancel()` made by some other
callback (another task, a timeout, a done-callback), so it happens between two callbacks, never in the middle of a
step. The search delivers it the same way, at the k-th suspension:

* If the task is waiting on something that is still pending (a timer, a future, a lock), the cancel is a callback queued
  at the back of the ready queue. This is reachable in any program that has something able to cancel at that moment.
* If the task's next step is already queued when it suspends (after `sleep(0)`, or when the future it awaits was already
  done at that moment), the cancel runs immediately before that step, as it would if the canceller had been queued ahead of the task's wake-up. This is the
  "timeout and completion in the same iteration" case. It needs a canceller that is already queued at that point.

Not explored: a cancel before the task's first step, a cancel after it finishes, more than one cancel, a cancel that
arrives later than the next callback while the task is still waiting, and cancels the program itself does not allow.
That leaves out one common kind of bug: the task waits on a future that is still pending, the future then completes, and
the cancel arrives before the task has run again. A pool that loses a connection handed over at that moment is an
example, and `--cancel` does not find it. Nothing is injected into a task that is already being cancelled (the program cancelled it, and it is now in
its clean-up: a second cancel there needs a second canceller on a stock loop), and nothing is injected while the run is
shutting down the leftover tasks. If the program cancels the target again after the injected cancel (a timeout, a
`TaskGroup` abort, its own `cancel()`), a failure in that run is **not reported, so that run counts as a pass**, or as
inconclusive if it reached a limit: a missed bug is accepted, a false alarm is not. A found failure shows which of the two deliveries was used. Whether your system really has a canceller at that moment is
for you to judge.

## What is refused, and what is pinned

A refusal raises `RefusedError` and **the run is reported as an error even if the program catches the exception**.

| Source | Treatment |
|---|---|
| executors (`run_in_executor`, `asyncio.to_thread`, `ThreadPoolExecutor.submit`, `ProcessPoolExecutor.submit`, `asyncio.wrap_future`), `call_soon_threadsafe` | refused |
| sockets (loop-level and `socket.socket`), name lookups, pipes, `add_reader`/`add_writer` | refused |
| subprocesses (`asyncio`, `subprocess`, `os.popen`), `os.fork`, `os.system`, `os.posix_spawn`, `os.spawn*`, `multiprocessing` processes | refused |
| `threading.Thread.start`, `_thread.start_new_thread` | refused |
| temporary file names (`tempfile.mkdtemp` and the rest) | refused |
| `signal.signal`, `loop.add_signal_handler` | refused |
| `time.sleep` | refused (it would block for real) |
| `loop.set_task_factory`, `loop.set_exception_handler`, debug mode | refused |
| `os.urandom`, `os.getrandom`, `random.SystemRandom`, `secrets`, `uuid.uuid1` | refused |
| `random` (module-level, including `random.seed()` with no argument), `random.Random()` made without a seed, `uuid.uuid4` | pinned: seeded from the run's seed; `random`'s state is restored afterwards |
| `time.time`, `monotonic`, `perf_counter`, `process_time`, `thread_time` (and `_ns`), `clock_gettime`, no-argument `gmtime`, `localtime`, `ctime`, `asctime`, `strftime` | pinned to the virtual clock (`monotonic` is `loop.time()`) |
| garbage collection | switched off for the run (and restored after), so a finaliser runs when a reference count drops, not at an allocation-dependent moment; cyclic garbage waits until after the run |
| task hashes | sequential in creation order, so a set of tasks (a `TaskGroup` aborting its children) iterates in a fixed order. On the stock loop that order follows memory addresses, so any order can occur there; this is one of them |
| string hash randomisation | pinned by the runner: it restarts itself with `PYTHONHASHSEED=0` unless that is already a number. Library callers must set it themselves; the failure file records it |

Not covered: a name bound before the run (`from time import monotonic` at import time keeps the real clock),
`datetime.datetime.now()` and `date.today()` (they read the system clock in C code and cannot be pinned), the time zone,
C extensions that read the clock or system randomness themselves, third-party code, files, environment variables, and dict or set ordering
of objects whose hash is their address.

## Failure file and replay

A failure writes one JSON file (default `.hairspring/asyncio/<scenario>.seed<N>[.cancel-<task>-<k>].json`) holding the
seed, the cancel target and point, the order (`stock` or `free`), the limits, the list of choices, the trace (virtual time and callback for every step), the
Python version and implementation, `PYTHONHASHSEED`, the scenario, the SHA-256 of the scenario module's source and the
SHA-256 of each local module it imported.

`--replay FILE` re-runs from the recorded choices (the seed is not used to choose, so a different Python's generator
cannot change the schedule) and compares every step with the recorded trace.

| Replay exit | Meaning |
|---|---|
| 0 | not reproduced, same program and Python |
| 1 | reproduced |
| 2 | error: the file is unreadable, the scenario or source hash or Python version or hash seed differ (refused, with each difference named), or the run left the recorded steps (the first differing step is printed) |
| 3 | inconclusive: a cap was hit, or `--allow-change` was given, the environment differs and the failure did not reproduce |

Before anything is imported, replay finds the scenario's source file the way the import system would (a package
directory before a module file, `sys.path` order, without running any package code) and checks it (and the Python
version, implementation and hash seed) against the file; a difference is refused. Only then is the module imported, and
the local modules it imported when the failure was recorded (listed in the file as `modules`, with their SHA-256) are
checked too: a changed or missing one is refused, and with `--allow-change` the replay can only be reproduced (exit 1) or
inconclusive (exit 3), never "not reproduced" with exit 0. "Local" means imported modules that are not in the standard
library, not installed packages and not this SDK; installed packages are not hashed, so pin their versions yourself.
The scenario must be an `async def` function. **Replaying a file runs the named local program**: importing the module
runs its top-level code, so replay only failure files you trust, as you would only run a script you trust.

Search exit codes follow the CLI: 0 nothing found, 1 a violation was found, 2 an error (cannot import, a refusal, a
missing task, a scenario that is not deterministic), 3 inconclusive (a cap was hit and nothing else was found).

Before it reports, the runner runs the failure again from its choices; if that does not give the same steps and the
same failure, it exits 2 and says where they first differ. `--check-determinism` runs each seed (and each cancel point)
twice and compares traces without searching.

**Shrinking.** Done, and simple: the tail of the choice list is replaced by the default (index 0) as far as the failure
survives, then each remaining non-default choice is reset if it can be. A candidate counts only if it fails the same way
(same kind and property id or exception type). It makes the file easier to read; it does not find a minimal schedule.
`--no-shrink` writes the failure as found.

## Checking a failure against the stock event loop

In the default mode the schedule is one the stock loop's scheduling code can produce, so false alarms from reordering
are not expected; the remaining differences are the model of timing and cancellation above, and the properties you wrote.
Still treat a finding as a lead until you have triggered it on the stock loop:

1. Read the trace in the file: the steps, the virtual time of each, and where a cancel was delivered.
2. For a **cancellation** finding, make a task cancel the target from outside at that point, on a plain `asyncio.run`: a
   canceller task that does `await asyncio.sleep(0)` the right number of times and then `target.cancel()`, or a
   `call_later(delay, target.cancel)`.
3. For an **ordering** finding that came from step durations or `external` events, force the same order with plain
   `asyncio.sleep` delays (reply after 0.2 s, drop after 0.1 s) and run it on the stock loop.
4. A finding made with `--order free` has no such guarantee: it needs this check before anyone acts on it.

The four examples were checked this way (the tests run them on the stock loop's own scheduling code with a virtual
clock, so nothing waits; `tests/test_explore_stock_check.py`). All four buggy versions fail there with a trigger that
needs no explorer, and all four fixed versions survive it:

| Example | Trigger on the stock loop |
|---|---|
| `map_entry` | none: plain `asyncio.run` fails |
| `lost_wakeup` | a canceller task, created before the holder, that sleeps for the holder's time, yields once and cancels the holder while it is inside `release()` |
| `cache_poison` | `first.cancel()` while the load is in flight |
| `closed_connection` | the server drops the connection (0.1 s) before the reply (0.2 s); the other order passes |

These were also run once on real `asyncio.run` with the real clock (CPython 3.12.2 and 3.14.7): the three deadlocks
hang until a `wait_for` timeout and `map_entry` fails its check; the fixed versions finish. That one-off run is not part
of the test suite.

## Known gaps and unproven points

* One loop, one process. Real I/O and anything that needs a thread cannot be explored; model I/O with `external`.
* The stock-loop equivalence is tested, not proved: with no time passing in callbacks the log of a range of programs
  (ordering, timers with ties, 300 timers half cancelled, Lock, Queue, Event, Condition, Semaphore, TaskGroup, timeout and
  `wait_for` races, shield) equals the stock loop's own on each installed Python (see "Tests"). The stock `_run_once`
  also runs timers that the real clock reaches during a callback; the seeded step durations model that, but only with
  the four fixed durations and only after a callback, not inside one.
* Step durations and external delays are drawn from small fixed sets. A bug that needs a particular interleaving of
  timer and callback times outside those sets can be missed; a pass is not a proof.
* The model of what real timing allows is still an approximation: for example it does not reorder I/O completions that
  arrive in the same selector poll.
* Async generators still open when the scenario ends are closed by the real `loop.shutdown_asyncgens`, as `asyncio.run`
  does after cancelling the leftover tasks.
* Seeds are not portable between Python versions for the program's own `random` use; replay files are.
* The loop relies on `BaseEventLoop` internals (`_run_once`, `_ready`, `_scheduled`, `_selector`) that are the same in
  CPython 3.12, 3.13 and 3.14. A different minor version needs the differential test run before it is trusted.
* Not wired into `hairspring test`, the server, bundles or the store.

## Tests

`python3 -m unittest discover -s sdks/python/tests -t sdks/python` runs them with the SDK's tests (`test_explore_*.py`):

* `test_explore_stock_model.py`: the two call_soon and gather order scenarios (they pass on the stock loop, pass here by
  default over 300 seeds, and are reported by `--order free`); eleven correct programs (Queue, Lock, Semaphore, Condition,
  Event, TaskGroup, gather, wait_for, timeout, shield, `external`) that must stay quiet over 300 seeds and at every
  cancellation point; and the differential test: with no time passing in callbacks, the log of eight programs equals the
  stock loop's (a `SelectorEventLoop` with a virtual clock, `tests/stock_loop.py`).
* `test_explore_stock_check.py`: each buggy example triggered on the stock loop.
* `test_explore_review.py`, `test_explore_review2.py`: forty-nine programs written separately from the explorer (all
  correct but one with a real bug, `stream_early_exit`, which must be found and which fails the same way on the stock
  loop). The correct ones must report nothing over the seeds and at every cancellation point of each named task. By
  default each runs 60 seeds and 6 seeds per cancellation point, so the explore tests take about a minute per Python;
  `HAIRSPRING_EXPLORE_LONG=1` runs 400 seeds and 300 seeds per cancellation point.
* `test_explore_defects.py`, `test_explore_defects2.py`: one test for each defect those programs and later checks
  found; `test_explore_replay_safety.py`: replay checks and the failure-key checks.
* The rest: virtual time, deadlock, caps (including the wall-clock limit), exception groups, every refusal, pinning,
  cancellation at every point and how it is delivered, replay and its mismatches, the determinism check, the command line
  (as processes), and the four examples (buggy found, fixed quiet, replayed in a fresh process).
