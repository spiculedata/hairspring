# Seeing each way of failing once

## Experimental, not covered by the support matrix, no results published

A sweep with 40 failing seeds rarely has 40 bugs. `hairspring bugs` puts the failing trials of a stored run together by what failed. It reads
what the run stored and changes nothing: no verdict, no exit status of `hairspring test`, no stored failure.

```bash
hairspring results              # the run ids
hairspring bugs run_0123456789abcdef
hairspring bugs run_0123456789abcdef --json
```

The MCP tool `get_bugs` gives an agent the same groups. When they do not fit in its 64 KiB it leaves out those with the fewest trials and says how many.

For the demo `lock-lease`, swept with `hairspring test lock-lease --sweep --trials 5 --seed 7 --budget-steps 50000000`, it prints

```text
run run_0123456789abcdef of lock-lease (failed)
  1 way of failing in 5 failing trials (5 trials looked at)
  output read of 0 of 5 failing trials (5 not kept)
  output read of 0 of 0 passing trials
  no output of a passing trial could be read, so no line is called new, and trials that only ended with the same exit code are not told apart

1. 5 trials, seeds 7, 8, 9, 10, 11
   invariant violated after # steps
   for example: invariant violated after 418 steps
   run the first again: hairspring test lock-lease --sweep --seeds 7..8

A group failed in the same way. That is not proof of one bug.
```

Over HTTP the same answer is `GET /api/runs/{id}/bugs` (role `read`). The server answers
four requests that read kept output at once, this one and searches of output together, two of them for one caller, and refuses more with 429.
The command exits 0 whether or not anything failed, and 2 on an error.

The command for the first seed has the run's own options about faults, if it had any (see [experimental-compose.md](experimental-compose.md)). If the
target's faults were changed since in a way that no option gives back, or the run went on from a point of another trial, it says so and shows no command.

A run that stored no trials can't be put together: a search on a `sim` target, for example, stores only its failure. The answer then says so
and points to `hairspring show`.

## What makes two failures the same

The first of these that applies decides:

1. **The property that failed.** A trial in which two properties failed is in both groups. If two properties failed in exactly the same trials,
   they are one group. A trial that failed a property and also crashed is only under the property, so look at its output too.
2. **The reason, without what changes from trial to trial**: numbers, times, addresses and ids. `order 17 was paid twice` and `order 4 was paid twice` are
   the same.
3. **For a trial that only ended with an exit code or a signal**, a line that reads like an error and that was in none of the passing outputs read. If it
   printed several, the one that most of the failing trials share decides, so the order of the lines doesn't matter. If it printed none, the exit code decides.

A trial that only ended with an exit code and whose output is missing is in a group of its own, marked `cannot be told apart`. If no passing output
can be compared with, rule 3 isn't used at all, and all trials with the same exit code are one group.

**A group is not proof of one bug.** Two bugs can fail in the same way, and one bug can fail in two ways. An error line that every crash prints, such as
`ERROR shutting down`, puts all of them in one group. Look at the counts beside the lines: a line that only some of a group's trials printed may
point to a second bug.

### What is taken out of a line

Numbers, times in any unit, addresses, signs, the length of a list of numbers, UUIDs, hexadecimal ids, random names under `/tmp` that start
with `tmp`, and long ids of mixed letters and digits all become `#`. What stays, because it says what failed or where:

- numbers after `exit`, `code`, `status`, `response`, `signal`, `errno` and `line`, and an HTTP status after `HTTP/1.1` or `HTTP`;
- `os error 28`, `ORA-00060`, `E11000`, SQLSTATE codes, and `ERROR 1213 (40001)` or `Error 1213:`;
- the line in a source file, such as `stock.rs:12`.

In an id with dashes or underlines the words stay: `OrderPaid-2026-12-30` becomes `OrderPaid-#`.

Known to go wrong: a base64 id with a `/` in it, an id with no digits, and a random name that doesn't begin with `tmp` make two failures
look different. An error number that the list above doesn't have, such as `Msg 2627` or `[1213]`, is taken out, so two errors look the same.

## Lines that were in no passing output

If the run has passing trials that kept their output, each group lists up to five lines that were in none of the passing outputs read, the most
shared first, each with the first trial and the place where it was printed. Treat them as **hints**. A harmless line that is printed rarely looks new as well.

- Hermit keeps the output of failing trials until the run has used up its room for output, and of the first 32 trials and about one passing trial in a
  hundred after that. The answer says how many outputs were read, and why the others weren't.
- The `dhyve` backend (experimental) keeps the output of failing trials and of some passing ones by the same rule; see "What is stored of a
  trial" in [its page](experimental-dhyve-backend.md). Runs stored by an earlier version have none.
- `wasm` targets keep the lines that the module wrote with `log`, by the same rule as Hermit. Of a `sim` target each failing trial keeps the steps of its walk and no
  passing trial keeps anything, so no line of it is ever called new.
- `sim` and `wasm` targets store no exit code or property counts for a trial. There the groups come from the
  reason, which names a property if one failed, and all trials that only say `exit code 1` are one group.
- A passing trial is one whose verdict is a pass, whether or not it counts towards a failure rate.
- A run made by a tool that does not write to the run store, such as the Dapr simulator, cannot be shown.
- Output with a part missing is used, but a line that was cut in half is never called new.
- Passing output whose middle was cut out counts as read. So a line that passing trials printed only in the part that was cut can be called new. The
  answer says how many outputs had a part missing.
- If a passing trial lost output before Hairspring could keep it (`incomplete` in its record), no line of the run is called new, because the lost part
  may have held it.
- In a guest with several services, the lines of a service other than the one under test start with its name, as in `db: FATAL: ...`.
- One answer reads for at most ten seconds, at most 32 MiB of output from passing trials and 32 MiB from failing ones. It shows the 50 groups with the
  most trials and counts them all. When it stopped at a limit it says which.

Trials are stored as they are judged, so the command can be used while a run goes on, and after a run that was cancelled or crashed.

A run whose first attempt found a failure and crashed is started again on most backends, and that attempt may fail no trial. The run has then failed all the same: the failure is kept,
`hairspring show` says that it comes from an earlier attempt, and `hairspring bugs` has no failing trial to show for it.

## Going on for a set time

`--for` makes a sweep go on over new seeds until the time is spent, and shows each new way of failing when it is found:

```bash
hairspring test shop --sweep --for 8h
hairspring test shop --sweep --for 30m --stop-after 3 --seed 1
```

For the demo `lock-lease`, `hairspring test lock-lease --sweep --for 5m --stop-after 1 --seed 7` prints something like

```text
hairspring: sweeping lock-lease from seed 7 for 5m
  run run_0123456789abcdef, seeds from 7
  new after 0s: seed 7: invariant violated after # steps
hairspring: enough different ways of failing were found: 433 trials in 0s
  1 way of failing in 433 failing trials
  output read of 0 of 433 failing trials (433 not kept)
  output read of 0 of 0 passing trials
  no output of a passing trial could be read, so no line is called new, and trials that only ended with the same exit code are not told apart

1. 433 trials, seeds 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 and 423 more
   invariant violated after # steps
   for example: invariant violated after 418 steps
   run the first again: hairspring test lock-lease --sweep --seeds 7..8

A group failed in the same way. That is not proof of one bug.
Bundles are in .hairspring/bundles.
```

- The time has a unit: `90s`, `30m`, `8h` or `2d`, at most `30d`. It takes one target.
- One stored run holds at most 10,000 trials, so a long search is several runs that follow each other, with no seed run twice. If a run's own time limit cuts a seed short while later ones finish, that seed is left out. Each can be
  read with `hairspring show` and `hairspring bugs`; the summary at the end covers them all.
- Every minute a line says how many trials ran, how many ways of failing there are, and how long ago the last new one was found. A search
  that finds nothing new for a long time may need another test more than it needs more time.
- `--stop-after N` ends it once N different ways of failing were found. The run it was in is then stored as cancelled.
- A finding's bundle is written to `.hairspring/bundles` when it is judged, so a search that is killed leaves it there.
- Ctrl-C ends it, keeps everything judged and prints the summary.
- Every failing trial takes about 1 KB of memory until the end. That matters only for quick trials that nearly all fail, for hours: give those `--stop-after`.
- Each run starts its target afresh, and the time a backend needs before the first trial of a run (a prepare on `dhyve`) is not cut short, so the command can take longer than the time given.
- It exits 1 if anything failed, 0 if nothing did, 3 if nothing failed and some trials gave no answer, 2 on an error and 130 on Ctrl-C or when its run was cancelled.

It takes seeds in order. It does not learn from what it sees.
