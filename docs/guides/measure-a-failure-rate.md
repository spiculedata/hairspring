# Measure how often a failure happens (sweeps)

A normal run stops at its first confirmed failure. That finds a bug, but it can't tell you how often the bug happens. A
**sweep** keeps going past every failure until it has used the whole trial budget, and it stores every trial. That lets
the report give you a rate for the trials that ran.

The wiki page [Your first run](https://github.com/spiculedata/hairspring/wiki/Your-First-Run) shows commands for the
built-in demo targets, with their output, and they run on a Mac. The `process` examples below need Linux x86-64 with
Hermit ([quickstart](../quickstart.md)).

## Run a sweep

```bash
hairspring test checkout --sweep --trials 1000 --seed 1   # trials at seeds 1 to 1000
hairspring test checkout --sweep --seeds 5000..5500       # seeds 5000 to 5499 (END is not run)
hairspring test checkout --sweep --trials 1000 --confirm  # then confirm every failure the sweep stored
```

`--trials` can be at most 10,000, and a sweep also ends at `--budget-secs`. For a simulation target, a trial is one
exploration round, and all the rounds share `--budget-steps`. Raise it if you want more rounds, because a default
simulation sweep runs only a few. If a sweep ends before its trial budget, the report says so and gives the reason as far
as the server can tell.

## Read the report

The report gives the number of violations out of the rated trials, with a Wilson 95% interval. If there were no
violations, it gives an exact upper bound instead. It names the lowest failing seeds. It lists timeouts, trials with
unusable output and trials that failed in the host separately. They are never in the denominator and never counted as
passes.

Hairspring confirms up to the first ten violations by running their seeds again. The trial's row says how many reruns
gave the same output (`same-output reruns k/n`). It skips a confirmation, and says so in the row, when it has already
reached the limit of ten, when the sweep has run out of wall-clock budget, or when you cancelled the sweep. If different
properties first fail at different seeds, the sweep keeps a failure row and a bundle for each of those seeds.

## Exit codes

| Exit | Meaning |
|---|---|
| 0 | no trial failed and the sweep is a pass of what it ran |
| 1 | at least one trial was a violation |
| 3 | no violation, but a seed gave no answer, or a range you named did not finish |
| 130 | You pressed Ctrl-C. The run is left cancelled and its Hermit processes are killed |

## Over HTTP and MCP

To start a sweep over HTTP, send `"mode": "sweep"` to `POST /api/runs`. Over MCP, pass `mode` and `max_trials` to
`start_run`. Without a mode, a run is a search, as before.

If you send `max_trials` (inside `budget` over HTTP) and the sweep ends before its last seed with no failure, the run's state is
`inconclusive`, not `passed`, just as `hairspring test` exits 3 for a range you named. If you leave it out, the state is `passed`
for the seeds that ran. A sweep that finds a failure is `failed` either way.

A finished run's `sweep` field holds the counts and the first failing seeds, which the server counts from the stored
trials. You'll find it in `GET /api/runs/{id}` and in the MCP `get_run`. Some details:

- The field is left out for a search and for a run that is still going. It is also left out for a sweep that is marked
  incomplete and holds fewer trials than its budget, whatever the reason. Such a sweep gives counts only, never a rate.
  The per-property cells of such a report are property-level figures, not the sweep's rate.
- The server compares the trials it holds with the budget. It doesn't use the count the worker reports.
- The field is kept for a sweep that ran its whole budget, even if the server had to replace some trial digests. In that
  case the property statistics are incomplete, but the verdict counts are not.
- `sweep_partial` is true when the sweep ended in an error or you cancelled it. The counts are for whatever ran, so a
  client that states a rate must check this field and the run's state.
- REST and MCP accept a first seed near the top of the 64-bit range and wrap round to 0. The CLI refuses such a sweep.

The HTTP fields are in [api.md](../api.md).
