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

## Beside the earlier runs of the target

The **Failures** tab of a run's page and `GET /api/runs/{id}/bugs/earlier` (role `read`) set the ways a run failed beside the earlier finished runs of
the same target. Each way of `/bugs` has an id, `way`, and the answer has a mark for each:

| `seen` | On the page | Meaning |
|---|---|---|
| `new` | New | every earlier run was looked at and is complete, and none has it |
| `not_before` | Not seen before | none of the complete earlier runs has it, and there are others that are incomplete, gave no clear result or were not looked at |
| `before` | Seen before | an earlier run failed in the same way, a complete one or not |
| `part` | Seen before in part | several properties failed together, and only some of them failed before (`guest.not_before` has the others) |
| `not_known` | Not known | the earlier runs do not tell; `why` has the reason |
| `null` | no mark | the target has no earlier finished run |

Each mark says only what the stored runs carry. What "not seen before" rests on is beside it, as in "In none of 12 complete earlier runs; 1 more is incomplete", and in `earlier` as numbers: `runs`, `complete`, `in_part` and
`not_looked_at`; those in none of the last three gave no clear result. A run is complete when it has a clear result and nothing of it is missing. It is counted in `in_part` when it was cancelled or ended by an error, lost trials, had a failing
trial of an earlier attempt removed, or there was no time to read all of it.

`why` is one of

- `cannot_tell`: an earlier run ended with the same exit status, and what is stored does not tell whether for the same reason. That is so for every trial of which only
  the exit status is known, when an output is missing or cut, and when a trial of the earlier run printed the same error line but is known by another one;
- `reports_missing`: of a property, when every complete earlier run has a trial that lost its report or events of it. When only some have, those are left out of the mark's own number, `complete`;
- `runs_left`, `in_part` or `no_answer`: no earlier run is complete, because not all were looked at, something of them is missing, or none gave a clear result;
- `too_many`: more properties failed together than are compared.

`first_seen` comes with `before` and `part`: the earliest stored run that shows the way. When `whole_way` is false, that run is only known to have had a part of it, and the parts
need not have failed together before. While `earlier.not_looked_at` or `earlier.in_part` is not 0, an older run may have had it too; so may one that lost a report, when the way is a property.

One earlier run is compared in particular: the newest that passed, failed or was inconclusive. Runs that were cancelled, ended by an error, ran without
the target's faults or started from a point of a trial are passed over and counted (`passed_over`). `?with=RUN_ID`, or **Compare with** on the page,
takes another finished run of the same target that was created before this one; anything else is a 400. `in_compared` says whether that run had each way, and `not_seen` lists the
ways it had and this run did not, with their trials and seeds.

**Not seen is not fixed.** Other seeds can run into other failures, a rare failure can stay away, and a program can behave otherwise the next time. So the
answer says how many seeds each run ran, how many gave no clear result, how many of the seeds that failed there ran here as well and gave an answer (`seeds_ran_here`), and how many of those
failed here in whatever way (`seeds_failed_here`): a seed that failed otherwise can have stopped before the old failure could show. `why` says why a way is `not_known` here, as above, or `going_on` while the run has not finished.

It also says under `alike` what is the same in the two runs, each `same`, `differs` or `not_known`:

- `program` and `environment`, from the inputs that a run recorded, or else from the bundle of a failure of each. Today only runs of a `sim` target
  record their inputs, so for a Hermit or `wasm` run without a stored failure they are not known. For the `dhyve` backend (experimental) there is one id for all of it, `input`.
- `settings`, as the runs were started: backend, budget, kind of run, faults and starting point; `fields` names those that differ.
- `seeds`: whether both ran the same seeds.

`same` is said only when both runs recorded all of it. The digests themselves are not in the answer.

What it can't tell:

- A trial that only ended with an exit code is known by one error line (rule 3 above). The same exit code and the same line, which no passing trial printed, are taken as the same way; that is not
  proof of one bug. The exit code alone is never enough.
- A failure without a named property is known by the text of its reason, apart from its numbers and ids. When that text changes, the same failure looks new: for example when the
  program or its test prints another last line that the verdict quotes, or a newer version of Hairspring words it otherwise. A named property is known by its id, whatever the text says.
- A run that stored no trials, or lost some, is not taken to have been without a failure: what is missing in it is not known. `earlier.in_part` counts such runs.
- `first_seen` is the first of the runs that are still stored. `hairspring gc` removes runs.
- At most 50 ways of each run are compared, those with the most trials, and of each way the first 100 properties that failed together.

The first request looks at the stored trials of earlier runs, the newest first, and keeps a short summary of each in the results database, so that the next
request is quick. It begins with no further run after two seconds, and reads at most five seconds of one; this run and the one compared with have up to ten seconds each. Runs that are left are
counted in `earlier.not_looked_at`, and the page asks again while `earlier.goes_on` is true. A run that time ran out for is counted in `in_part`. It is looked at once more, for up to five seconds, when no other is left, and then only when it is opened or compared with, for up to ten seconds. When time runs out for the third time, it is not read again and stays incomplete. The page also stops asking when nothing of what it looked at could be kept. In a PostgreSQL database
where the server's role may not write the summaries, each request looks at the newest runs only, `goes_on` is false, and the page says so and does not ask again: see
[the tables](architecture.md#ways-of-failing-by-run). Nothing else that is stored changes, and runs of earlier versions are looked at in the same way. While a run goes on, a way that has just come up can be without a mark for up to half a minute.
The requests share the places of `/bugs` and of the output search: 429 when none is free.

## Problems: each thing that failed, over all runs

The **Failures** page and `GET /api/problems` (role `read`) list what failed in the finished runs of all targets, or of one (`?target=NAME`), each thing once for each target. One row, a *problem*, is
one property by its id, or one failure without a named property by the text of its reason apart from numbers and ids (without the seed and the count of reruns that the Hermit backend writes round it), as in [what makes two failures the same](#what-makes-two-failures-the-same). A Hermit failure's message keeps only the first 150 characters of the reason, so a longer one that no stored trial shows can get a row of its own.

**One row is not proof of one bug.** Two bugs can fail in the same way, and one bug in two ways. And unlike a way of `/bugs`, which is everything that failed together in a trial, a problem is one
thing: **a trial in which several things failed counts in the row of each**, so the trials of all rows together can be more than the trials that failed.

Each row has

- `runs` and `trials`: the runs in which it was seen, and the stored trials that show it. `runs_without_trials` counts the runs with a stored failure of it and no stored trial of it that was read; they add nothing to `trials`.
  `runs_from_branch` counts the runs that started from a point of another run's trial;
- `first_seen` and `last_seen`: the oldest and the newest stored run with it, by when they were created. `hairspring gc` removes runs, so an older one may have had it;
- `best_state`: the highest state on the [confirmation ladder](web-ui.md#5-what-the-confirmation-ladder-means) that a stored failure with it reached, or `null` when no failure of it is stored. The stored failure of a trial in which several things failed gives its state to the row of each. A failure that nobody checked is a candidate, and stands above one that was
  checked and is not reproducible or whose control failed. At most 100 checked failures of a problem are read for it, the newest; `states_cut` is true when there are more;
- `told_apart`: false when only an exit status is known. Trials that failed for different reasons can then be in the same row;
- `guest.failed`: what failed, which is text of the program under test.

The problem seen last comes first. `limit` (default 50, at most 100) and `cursor` work as on the [other lists](api.md#paging-and-filters). `GET /api/problems/{problem}?target=NAME` lists the runs that have it, the newest first, each with its number of trials, the
first trial that shows it (`first_seq`), its stored failures with their states, and the trial it started from, if any (`branch`).

What may be missing is in `looked_at`. Of the finished runs that did not pass (`runs`), it counts those nobody looked at yet (`not_looked_at`), those of which something is missing (`in_part`: trials that were lost or not stored, or too much to read in time) and those
with more problems than are kept (`with_more`: 200 of one run, those with the most trials). A run that is still going on, and a run that passed, is in none of these numbers.

Runs are looked at once, when the list is first asked for after they end: no further one is begun after two seconds, at most 500 in one request, and the page asks again while `goes_on` is true. What was seen is kept in
[tables of the results database](architecture.md#ways-of-failing-by-run). Where the server may not write them, `can_keep` is false and the list is empty whatever the runs did; the page says so. Runs of earlier versions are looked at in the same way.
Both endpoints share the places of `/bugs` and of the output search: 429 when none is free.

Every request for the list adds up all rows kept for the target, or for all targets. With 500 failed runs of 20 problems each that took about 0.1 seconds in an unoptimised build; with a hundred times as many it would take seconds, by estimate.

Every stored failure by itself, with the filters for run, property and state, is under **Stored failures** on the same page (`/failures?view=records`), and as before in `GET /api/failures`.

## The properties of a target over its runs

A target's page and `GET /api/targets/{name}/history` (role `read`) show the target's 12 newest finished runs, among its newest 50, with the status and rate of each property in
each. It comes from the property counts that a run stores when it ends. A property that a run does not list is `null` in `cells`, which is not a pass. A run with
`properties_recorded` false stored none: its program named none, or the run is from a version that kept none. At most 50 properties are listed, those that failed in one of the runs first, and all are counted in `total`.
Each run has its `state`, and `apart` is true for one without the target's faults or from a point of a trial.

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
