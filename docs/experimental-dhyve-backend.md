# The dhyve backend

## Experimental, not covered by the support matrix, no results published

This backend is off by default. A normal build and every release binary leave it out, and nothing in a default build
mentions it. It makes no statement about any language or program, and `docs/support-matrix.md` does not cover it.

What exists today is a machine check and the smallest shape of a test run: one prepare and then one restore for each
trial. It reports no capability, and nothing it does can back a claim.

### Building it

```bash
cargo build -p hairspring-cli --features dhyve
```

### Checking a machine

```bash
hairspring doctor --backend dhyve
```

This reads a few facts about the machine and prints one line for each prerequisite, then says what is missing and how to
fix it. It reads files and asks `kldstat` and `sysctl` questions with a five second limit each. It never loads or
unloads a kernel module, never starts a virtual machine and never changes a setting.

- On a machine that is not FreeBSD on x86-64 it runs no command, prints that the machine is not supported, and exits 4.
- On FreeBSD on x86-64 it checks the CPU's virtualisation features, that a `vmm` kernel module is loaded, that the two
  programs named by `HAIRSPRING_DHYVE_BHYVE` and `HAIRSPRING_DHYVE_BHYVECTL` exist (with their SHA-256), that no
  virtual machine from an earlier run is left, and the `machdep.panic_on_nmi` setting.
- Exit 0 means the prerequisites it can read are met. It does not show that the backend works.

A build without the feature answers `unknown backend` for this name, as for any other name it does not have.

### The run path

The run path starts virtual machines. Everything here was written against a stand-in for the VM programs and has not been
run on FreeBSD as part of this change.

- **One prepare.** The guest is booted once, up to its first stop. A checkpoint is taken there, the VM is shut down, and
  the files, the values a restore must be given and the instruction pointer the guest resumes at are recorded.
- **One restore for each trial.** The checkpoint is restored under a new VM name, given its own input files (one of them
  holds the trial's seed), resumed through a control socket this process listens on, and read until the guest reports how
  its program ended on the serial log.
- **The program that runs** is the one built into the guest image. The target's `command` is not passed to the guest yet.
- **Faults of the host or the tooling are never findings.** A trial that meets one ends the run with an error and is
  never counted as a finding. The faults are: another run holds the host; a program could not be started; no `vmm` module
  is loaded, or the loaded one is not the one seen at the start; a program or a library does not match its pin; the VM did
  not connect to the control socket or reach its first stop; the control connection ended unexpectedly; the resume
  command was not taken; the VM stopped again after it was resumed; log size bound reached; not enough free space; the
  serial log is missing or empty; the VM ended without reporting an exit status; the VM program did not exit; the input
  files were not as written; the checkpoint could not be made or read, or was not made by the expected module; and a
  second prepare was refused. A line the VM logged is never put in an error text.
- **One VM at a time on a host.** A lock on a file in the state directory is held for the whole of a prepare and of each
  trial. A second run waits, and is then told that another run holds the host. Every VM name has the fixed form
  `vmvx_<stamp>_XB_rNN`. The stamp is the one in the settings, or else one taken from a counter file under the lock, so
  that no name is used twice. The prepare is `r01`, and the restores are `r02` and on.
- **The module is checked before every start.** A VM start may load a kernel module by itself when none is loaded, so
  `kldstat` is asked, under the lock, just before each start. The start is refused unless the module is loaded and is the
  one seen at the prepare.
- **Every wait has a deadline.** A VM that is still there after it is destroyed is asked to end through its process group,
  then killed, and a VM that will not go is an error, not a wait. A VM, its starting process and its control socket are
  ended on every path, a panic included.
- **Bounded logs.** The size of the VM's log and of the serial log is looked at while a trial runs. A trial that passes a
  bound is ended. Until a write rate has been measured on a host the bounds are 256 MiB and 16 MiB, a trial is cut off
  after 100 seconds at most, and at least 2 GiB must be free under the state directory. The last megabyte of a log is
  kept after an error or a finding; a session that keeps everything keeps every log and input file in full.
- **A VM that stops again after it was resumed** is reported as that, and the kind of the stop is recorded. A branch limit
  of 4,000,000,000 applies to every trial; this page does not say that a limit is what stopped a VM.

The backend never loads or unloads a kernel module; an operator does that. It runs unprivileged. The three commands that
need root (start a VM, destroy a VM, checkpoint a VM) run as `sudo -n env -i LD_LIBRARY_PATH=<lib> <program> ...` with the
pinned program and library directory, and the host's `sudoers` must allow exactly those. The only other programs it runs
are the read-only questions of the machine check, `kldstat` and `df -Pk <state directory>`. A start runs under
`cpuset -l <core>` (core 1 unless the settings say 2 or 3). Anything else is refused before it is started: a name of
another stamp, a checkpoint anywhere but the session's checkpoint directory, an option the start does not use, a value
of any option other than the one the builder gives it (a network backend, a disk, a device or a path outside the run's own
directory, for example), and a
program called `kldload` or `kldunload` by name. The two VM programs must be regular files, not links, and may be pinned
by SHA-256 together with the library directory, whose files must all be regular files (a link in it is refused).

A chained session (library, and the session driver with `--chain`, below) keeps a second checkpoint in
`<state>/ckpt-c2` (`<state>/ckpt-c2/<stamp>` with several stamps), beside the first and never inside it. It is opt-in:
without it the checkpoint command has the one target above. With it, exactly two checkpoint commands are approved in
the whole session, one into each directory and never into the directory being restored; a second command into either
directory, or a third, is refused. The second may be asked for only by a restore of the session's own first checkpoint
directory, and in a chained session a command is refused whenever any of its target's three files already exists, so a driver
that is started again over a finished session cannot overwrite a checkpoint (the budget of two is in memory; the files are
the record). The prepare and the slice look first and end before any VM starts. A session that is not chained is not
asked, and behaves as it always did. A command is also refused if the directory, a directory above it inside the state
directory, or any of the three checkpoint files is a link when the command is approved. The command runs a moment
later, so this is not a guarantee against someone who can write to the state directory in between; keep it writable
only by the backend's user. A plain restore approves no checkpoint command at all.

Every capability flag is `false`, including replay. Sweeps, replay, branching, bundles that can be replayed, workers and
`hairspring gc` do not use this backend, and a config that names `backend = "dhyve"` is not accepted yet, so the run path
is reached only through the session driver below or through the Rust API. Runs on this backend are never used to back a
claim.

### Settings

| Variable | Meaning |
|---|---|
| `HAIRSPRING_DHYVE_BHYVE`, `HAIRSPRING_DHYVE_BHYVECTL` | The two VM programs, by absolute path. |
| `HAIRSPRING_DHYVE_SUDO` | The program that gives them root. Fixed at `/usr/local/bin/sudo` except in a build with the stand-in programs. |
| `HAIRSPRING_DHYVE_STAMP` | The session's stamp, for example `20261201T0540Z`. With none, a stamp is taken from the counter. |
| `HAIRSPRING_DHYVE_CORE` | The host core a VM is pinned to: 1, 2 or 3. Defaults to 1. |
| `HAIRSPRING_DHYVE_PIN_BHYVE`, `HAIRSPRING_DHYVE_PIN_BHYVECTL`, `HAIRSPRING_DHYVE_PIN_LIB` | SHA-256 of each program, and of the library directory's manifest (one `<sha256>  <name>` line for each file, sorted by name). |
| `HAIRSPRING_DHYVE_LIB` | The directory they load their libraries from. |
| `HAIRSPRING_DHYVE_STATE` | The directory for the lock, the stamp counter, checkpoints and each VM's files. |
| `HAIRSPRING_DHYVE_KERNEL`, `HAIRSPRING_DHYVE_INITRD` | The guest's kernel and initial RAM disk. |

### The session driver

```bash
cargo build -p hairspring-dhyve --features driver --bin dhyve-session-driver
dhyve-session-driver --control 10 --other 5 --seed 1007 --deadline-secs 1410
```

It runs the machine check, then one prepare, then 10 restores given the checkpointed run's own input files (group C) and 5
given another seed file (group S, the seed one past the first), in the order `CCSCCSCCSCCSCCS`, each cut off after 70
seconds. Every run's `job` input is 1. A restore starts only if it can end before the deadline (and so does the prepare,
with a longer worst case). The session ends early, with a code in its summary and its steps log, when:

- the machine check fails (`END:PROBE`);
- the prepare's standard error holds the warning that the CPU cannot trap the random-number instruction, unless
  `--rdrand-accepted` was given (`END:RDRAND`);
- a restore refuses a command (`END:ARGV-REFUSED`), finds its input files not as written (`END:FWCFG-MISMATCH`) or finds
  the checkpoint changed (`END:CKPT-CHANGED`);
- the `vmm` module is gone or is not the one the session started with, before the prepare or before a restore
  (`END:VMM-CHANGED`): nothing more is started, and the module is left alone for the person running the session to look at;
- the first restore is not counted (`END:FIRST-NOT-OK`), or a second prepare is asked for (`END:REPREPARE`), or no run can
  end before the deadline (`END:WCAP`).

A restore is counted when it passed, its resume was seen, the guest reported its exit as the last line of its serial log and
printed, after the stop, the seed its group gives, its name has the session's form and no log passed its bound.

It keeps every log and input file, and writes under `<state>/records`: `steps.tsv`, with one row of seven TAB separated
fields (`UTC`, writer, kind, state, reference, result, detail) for each step and for each start, destroy and checkpoint, the
last ending in `argv=` and the command with the state directory shown as `<W>`; `prepare.json`; and one JSON record for each
run, also for a restore that returned an error. A record keeps the events and the serial lines whole (to 4,096 bytes a
line), the scan outcome as a word, the input hashes by field name, the restore keys, and the sizes of the VM's state files.
The summary on standard output is one JSON object: for each group, how many restores were resumed, counted, reported an
exit status, and each trial's outcome; for group C, whether the serial output and the event lines of the restores were `equal`
or `differed` (the guest's own seed and long-line lines left out). Nothing is compared across seeds. It exits 0 when the
prepare worked, no restore met a fault of the host or the tooling and the session ran to its end, 1 otherwise, and 2 for a
bad command line or a missing setting. It needs its stamp and all three pins set, and exits 2 without starting anything if
one is not. `--deadline-secs` is seconds from its own start, so whoever starts it hands in what is left of the session's
time. Every summary says whether the stand-in programs are built in (`fake_vmm`), a build that has them refuses to run
without `--allow-fake` and runs no machine check, and `--build-info` prints only that. It is not built by a default `cargo
build` or by any release: it needs the `driver` feature. It runs the backend's own prepare, restore and judging functions in
its own loop and not through the engine's `run`.

### The chained run (experimental)

`dhyve-session-driver --chain --control N --other M [--job J]` runs one prepare, then one restore of it (the slice) that
is resumed and left to run to the guest's second stop, is checkpointed there (c2) and is shut down, then `N` control
restores of c2 and `M` restores of c2 given another seed file, all controls first. The job value `J` (default 2) is the
same in every run, so the six input files differ between the two groups only in the seed. The VM must stop a second
time with `stop_seq` one past the restore's: any other value gets no checkpoint and no shutdown. Nothing about this has
been run on a real machine; the fake VM programs encode this reading of the source and nothing measured, so a pass
against them is consistent with that reading and says nothing about a box.

The slice has its deadlines enforced in order: 70 seconds from the start of its VM program to the second stop, then the
checkpoint command and the wait for its three files together within 120 seconds, then the held check and the shutdown,
with 200 seconds as a backstop. A chain asks for at most twelve restores of c2 (fourteen starts with the prepare and the
slice) and the job value 2 or 3; any other plan starts nothing (`END:PLAN`). A VM with no second stop at 70 seconds is closed at that
limit and ends the session (`END:CHAIN-FAIL`). A kill at the backstop ends it as `END:CHAIN-CAP`, and a kill that lands
while the checkpoint command is running is recorded as its own reason (`CHAIN-INFRA:cap reached during R6`): c2's files
may be partial, they are left where they are, no restore of them is ever started, and a second checkpoint into that
directory is refused because its `boot` file is there.

The other ends: `END:C2-CHECK` (c2's memory file is not the size of c1's, its `memsize` differs, or it was not made by the
expected module), `END:C2-CHANGED` (c2's files changed after it was taken, found before the next restore),
`END:CKPT-CHANGED` (c1's files changed), `END:REPREPARE` (a third checkpoint was asked for), `END:CHAIN-FAIL` (any other
fault of the slice) and `END:WCAP` (a run could not end by the deadline; the slice is sized at 575 seconds (its worst of 275 plus 300 of host steps before it starts), a restore
at 95). c1's files are read again before each restore of c2 by default. The sizes of c2's other two files are recorded
and gate nothing.

Readings a stage reading these records must state: a VM that was sent the shutdown and is still there at the cap is
`CHAIN-INFRA:shutdown failed`, not the cap; "during R6" covers the checkpoint command and the wait for its files; every
refusal of the slice's checkpoint command, whatever its cause, is `END:REPREPARE`; c1's change found before the slice
carries the label `CHAIN-INFRA:c1 changed`; a VM ended by status 4 and one ended by signal 13 after a stop into a closed
socket are both a missing serial log, told apart only by how the VM ended. A summary and a `chain` record are written under `<state>/records`.

### The crash-point run (experimental)

`dhyve-session-driver --crash [--seed S] [--deadline-secs D]` runs a fixed plan: one prepare, then three slices that are each a
restore of the prepare's checkpoint with its own trigger value (1, 2 and 3) in the fw_cfg input, each run to the guest's second stop and
checkpointed there, then six restores, two of each slice's checkpoint. The plan, the run numbers (1 to 10 of the session
stamp) and the number of starts (at most ten) are fixed; `--crash` accepts no other plan options. A save is approved only
into the directory of the slice that asks for it, a restore never saves, and a directory that already holds a checkpoint,
or any link, is refused. A slice record that already exists is kept as it is and makes the session not clean (exit status
1). Chain mode is unchanged.

The ends are the chain mode's, with the point carried in the label where it applies. In this mode `END:CP-CHECK` and
`END:CP-CHANGED` take the place of `END:C2-CHECK` and `END:C2-CHANGED`, for a slice checkpoint that fails its check or
changes before a restore. A destroy count is not enforced
by the crate: a refused destroy could leave a VM running, so destroys have to be counted from the archive afterwards. Nothing about this has been
run on a real machine; the fake VM programs encode this reading of the source, so a pass against them says nothing about a box.

### Testing it on any machine

`cargo test -p hairspring-dhyve` runs the run path against a fake `bhyve`, `bhyvectl` and `sudo` (one small program started
through three links) that speaks the control protocol and can be scripted to misbehave: a stale stop sequence, a dropped
socket, a name that already exists, a resume that is not taken, a stop after the resume, a VM that does not go when it
is destroyed, a `sudo` that cannot be signalled, a destroy that never answers, a module that is not loaded, a panic, a log
that grows past its bound, and more. Those tests show how this crate reacts to each scripted case. They say nothing about a real VM.
