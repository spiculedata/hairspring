# Mixing your test commands

## Experimental, not covered by the support matrix, no results published

A pipeline runs a system's test commands in one order, the same every day. Many bugs need another order, or two commands at once. `hs-run` runs the
commands you already have in an order, at moments and side by side as the trial's seed decides, so a sweep tries a different mix with every seed.
`hs-choose` lets a script pick its inputs from the same seed.

Both are small static programs for x86-64 Linux. No release has them yet. Build them in a container, then put them beside your program:

```bash
docker run --rm --platform linux/amd64 -v "$PWD:/src" alpine:3.21 \
  sh -c 'apk add gcc musl-dev && sh /src/guest/commands/build.sh --cc gcc --out /src/out'
```

## Naming the commands

```bash
hs-run --first "./shop new" --parallel "./shop sell" --parallel "./shop cancel" --anytime "./shop ping" --finally "./shop check"
```

Each command is a line for `/bin/sh`. Without any, `hs-run` takes the executable files of `/hairspring/test` (or of `--dir DIR`) that are named
`<kind>_<anything>`, such as `parallel_sell.sh`. Other files there are left alone.

| Kind | When it runs | What runs beside it |
|---|---|---|
| `first` | once, all of them, in the order given (files: by name) | nothing |
| `parallel` | again and again, up to `--width` at once | other `parallel` commands and `anytime` |
| `serial` | again and again | `anytime` only |
| `anytime` | at moments the seed picks. What it checks must always hold | everything in the middle part |
| `eventually` | at the end: running commands are killed, then it is asked again until it succeeds or `--wait` is over; a try that still runs then is killed, and that is a failure | nothing |
| `finally` | at the end: running commands finish, then it is asked once | nothing |

- **A command that ends with anything but 0 ends the test**, and `hs-run` exits 1. A command that `hs-run` stopped itself doesn't count.
- If there are several checks for the end, the seed picks one, because one check may use up what the next one needs. When yours only look, say `--every-check yes`:
  then the seed picks the kind, `eventually` or `finally`, and every check of that kind is asked, one after the other, until one fails.
- Each seed also leaves some of the `parallel` and `serial` commands out. A mix of everything, every time, hides what only a few commands do together.
- Most rounds run `--width` commands side by side, about one in six runs fewer, and one in six is a `serial` command alone.
- The middle part lasts `--for` (default `5s`), then nothing new is started. `--width` is 1 to 16 (default 4), `--wait` is `5s`. Times are like `500ms`, `5s` or `2m`.
- **Only an `eventually` check has a time limit of its own**, `--wait`. A `first` command or a `finally` check that never ends is not stopped, and neither is a
  command of the middle part before a `finally` check: the trial then ends at its own time limit, without an answer. Give such a command a limit yourself, such as
  `timeout 10 ./shop check`. Choose `--wait` longer than one `eventually` check can take.
- **A process that a command leaves in the background is not watched.** If it crashes after its command has ended, the test doesn't see it. Wait for it in the
  command, or have a check at the end find out whether it did its work.
- At most 64 commands. A mistake in the call exits 2.

- If the machine has the file `/dev/hs/faults`, faults may be active in the middle part. A `parallel` or `serial` command that fails then is printed as `hint, faults are on` and
  doesn't end the test, so `hs-run` can still say `all went well`. `first`, `anytime`, `eventually` and `finally` commands count as ever; the faults are stopped before the checks
  at the end.

Two settings are for suites that exist already, so that their files need no change:

- `--no-answer 3`: a command that ends with this code could not do its work, for example because the server was away. That doesn't end the test; the last
  line says how many there were. A check at the end has to answer, so there the code counts as a failure. Don't choose a code above 128: a shell reports a command
  that a signal ended as 128 plus the signal, so with `--no-answer 139` a crash inside a shell script would count as "no answer".
- `--number-in STEP`: each start's number is also put into this variable. Without it the number is in `HAIRSPRING_START`. Use it for names that must differ
  from one start to the next.

`hs-run` prints each start and end with its number, and which command failed; when one did, the last line says which.

## Choosing inputs

```bash
n=$(hs-choose 6)                    # 0 to 5
colour=$(hs-choose red green blue)  # one of the words
```

Each started command has choices of its own, so one more choice in one command doesn't move those of another. The choice is also printed on stderr.
Without a seed the choice is random, so the script runs on a laptop as it is. With a seed the script must be started by `hs-run`; otherwise
`hs-choose` refuses, because it would make the same choice each time.

## What is the same with the same seed

The seed is `HAIRSPRING_SEED`, which Hairspring sets. If there is a file `/run/hairspring/seed`, the seed is the one in there, and `hs-run` reads it again before
each command: a machine that goes on from a saved moment may get another seed, and from then on the plan follows that one. What was running goes on to its end.
With neither, `hs-run` takes a random seed and prints it. With the same build of `hs-run`, the same seed and the same list of commands always
give the same rounds, the same pauses and the same choices; another version may plan differently. **When** things happen, and how many rounds fit into the time, depends on
the computer, unless a backend makes time and threads repeatable too. So in plain Docker the same seed can end differently the next time.

## Where it works

- **In plain Docker or on any Linux computer**: tried, with the tests in `guest/commands/tests`.
- **As the command of a Hermit target or of a `dhyve` target**: `hs-run` is an ordinary program there. No results are published.
- **`sim` and `wasm` targets**: no. Nothing starts commands there. Use Hermit or `dhyve`.
