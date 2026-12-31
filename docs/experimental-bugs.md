# Seeing each way of failing once

## Experimental, not covered by the support matrix, no results published

A sweep with 40 failing seeds rarely has 40 bugs. `hairspring bugs` puts the failing trials of a stored run together by what failed. It reads
what the run stored and changes nothing: no verdict, no exit status of `hairspring test`, no stored failure.

```bash
hairspring results              # the run ids
hairspring bugs run_0123456789abcdef
hairspring bugs run_0123456789abcdef --json
```

For the demo `lock-lease`, swept with `hairspring test lock-lease --sweep --trials 5 --seed 7 --budget-steps 50000000`, it prints

```text
run run_0123456789abcdef of lock-lease (failed)
  1 way of failing in 5 failing trials (5 trials looked at)
  no passing trial kept its output, so no line can be called new

1. 5 trials, seeds 7, 8, 9, 10, 11
   invariant violated after # steps
   for example: invariant violated after 418 steps
   run the first again: hairspring test lock-lease --sweep --seeds 7..8

A group failed in the same way. That is not proof of one bug.
```

Over HTTP the same answer is `GET /api/runs/{id}/bugs` (role `read`). The command exits 0 whether or not anything failed, and 2 on an error.

## What makes two failures the same

The first of these that applies decides:

1. **The property that failed.** A trial in which two properties failed is in both groups. If two properties failed in exactly the same trials,
   they are one group.
2. **The reason, without what changes from trial to trial**: numbers, times, addresses and ids. `order 17 was paid twice` and `order 4 was paid twice` are
   the same. An exit code, a signal, an HTTP status and a line of source stay, because they say what failed or where.
3. **For a trial that only ended with an exit code or a signal**, the first line that reads like an error and that no passing trial printed. If there is
   none, all trials with that exit code are one group.

**A group is not proof of one bug.** Two bugs can fail in the same way, and one bug can fail in two ways. Look at the counts beside the lines: a line
that only some of a group's trials printed may point to a second bug.

## Lines that no passing trial printed

If the run has passing trials that kept their output, each group lists up to five lines that none of them printed, the most shared first. Treat them as
**hints**. A harmless line that is printed rarely looks new as well.

- Hermit keeps the output of every failing trial, but only of the first 32 trials and about one passing trial in a hundred after that. The answer says how many were read.
- The `dhyve` backend and `sim` and `wasm` targets store no output, exit code or property counts for a trial. There the groups come from the
  reason alone, which names a property if one failed; no line is ever called new, and all trials that only say `exit code 1` are one group.
- A run made by a tool that does not write to the run store, such as the Dapr simulator, cannot be shown.
- Output with a part missing is used, but a line that was cut in half is never called new.
- One answer reads at most 32 MiB of output from passing trials and 32 MiB from failing ones. It says so when it stopped there.

The command can be used while a run goes on, but most backends store their trials only when the run ends, so there may be nothing to see until then.
