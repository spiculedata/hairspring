# The dhyve backend

## Experimental, not covered by the support matrix, no results published

This backend is off by default. A normal build and every release binary leave it out, and nothing in a default build
mentions it. It makes no statement about any language or program, and `docs/support-matrix.md` does not cover it.

What exists today is a machine check and the smallest shape of a test run: one prepare and then one restore for each
trial. It reports no capability, and nothing it does can back a claim.

### Setting up a machine

`packaging/dhyve/README.md` has the steps, in order, from the release files to a first run of an example program with a planted
race, in which some seeds may fail (who does each step, what it takes and how long), and `packaging/dhyve/THIRD-PARTY.md` the credit and licence of every file in the
patch. In short, on a bare-metal Intel machine running **FreeBSD 15.2-RELEASE**: apply our patch (`patches/dhyve-port.patch`) to
the release source, build the five files (`bhyve`, `bhyvectl`, `vmm.ko` and two libraries), install them as root, write the
settings file, load the module and hand `/dev/vmmctl` and `/var/run/bhyve` to one dedicated account, and take it all out again
with the remover. The patch is **our port of dhyve, a fork of FreeBSD's bhyve by Peter Graugaard and Nicholas Kristiansen; it is
not theirs**, and they have not reviewed it.

- **Tried:** one Intel Xeon machine, FreeBSD 15.2-RELEASE. Short test runs as an account in `wheel` with `sudo` (used for the
  root steps only; the backend never calls it), and again as an account outside `wheel` with no `sudo`, with the root steps done
  from another login. One restart was done with the module loaded; after it the module was loaded again, `hairspring doctor`
  was ok, and the same failing seed and the same passing seed gave the same results as before. **Not tried:** other
  Intel models, **AMD**, any FreeBSD release other than 15.2-RELEASE, and downloading the program and the kit from a release.
- **The guest kernel and initial RAM disk come from `guest/dhyve/get_guest_image.sh`**, which downloads two Ubuntu packages after
  you agree and builds the image on your machine (see "Getting the guest image on a FreeBSD machine" below). It needs the guest
  kit, which a release job builds (the kit also holds the example program, see "Running your own program"); the kit will be
  attached to the first release that includes FreeBSD files, and there is none yet, so today the kit is built with
  `guest/dhyve/build_kit.sh`. The script has been run on one FreeBSD 15.2 machine, as an ordinary account, with its real downloads from Ubuntu's archive (our kit was given with `--kit`; downloading the kit from a release has not been tried, as no release has it yet), twice from new, and the image it built equalled the pinned hash. Short test runs with that image ran on the same machine. Nothing more has been tried.
  `HAIRSPRING_DHYVE_KERNEL` and `HAIRSPRING_DHYVE_INITRD` name the two files it makes.
- **A `hairspring` for FreeBSD is not published yet.** The release workflow has a `freebsd-x86_64` job that builds one with the
  `dhyve` feature; it will be attached to the first release that has it, and there is none yet. Until then build it with the
  `dhyve` feature (see "Building it"). Ours were cross-built from another operating system against a FreeBSD sysroot; building
  on a FreeBSD machine itself has not been tried.

### Building it

```bash
cargo build -p hairspring-cli --features dhyve
```

### Checking a machine

```bash
. ~/hs/env.sh        # the settings file (see "Settings"); load it in every shell, before doctor and before test
hairspring doctor --backend dhyve
```

The settings file is the one `dhyve-write-env.sh` wrote; without it the check cannot find the two programs.

This reads a few facts about the machine and prints one line for each prerequisite, then says what is missing and how to
fix it. It reads files and asks `kldstat` and `sysctl` questions with a five second limit each. It never loads or
unloads a kernel module, never starts a virtual machine and never changes a setting.

- On a machine that is not FreeBSD on x86-64 it runs no command, prints that the machine is not supported, and exits 4.
- On FreeBSD on x86-64 it checks the CPU's virtualisation features, that a `vmm` kernel module is loaded, that the two
  programs named by `HAIRSPRING_DHYVE_BHYVE` and `HAIRSPRING_DHYVE_BHYVECTL` exist (with their SHA-256), that no
  virtual machine from an earlier run is left, that this account may use `/dev/vmmctl` and `/var/run/bhyve` (see "Running without root"), and the `machdep.panic_on_nmi` setting.
- Exit 0 means the prerequisites it can read are met. It does not show that the backend works. With the module loaded and the
  device handed over, every prerequisite line says `ok` (the `module kind`, `space` and `nmi` lines are `note` lines) and the
  last line is `result: ok: prerequisites met; this backend is experimental and its results are unproven. No virtual machine was started, so this does not show that dhyve runs correctly here`.
  With the module not loaded it says `FAIL` on `module` and `access`, ends `CANNOT RUN the dhyve backend (experimental) on this machine:` and exits 4.

A build without the feature answers `unknown backend` for this name, as for any other name it does not have.

### The run path

The run path starts virtual machines. Most of what is described here was written and tested against a stand-in for the VM
programs. It has been run on one FreeBSD 15.2-RELEASE machine with one Intel CPU model, for short test runs only (see "Setting up
a machine"). That shows it ran there; it says nothing about any program, and no results are published.

- **One prepare.** The guest is booted once, up to its first stop. A checkpoint is taken there, the VM is shut down, and
  the files, the values a restore must be given and the instruction pointer the guest resumes at are recorded.
- **One restore for each trial.** The checkpoint is restored under a new VM name, given its own input files (one of them
  holds the trial's seed), resumed through a control socket this process listens on, and read until the guest reports how
  its program ended on the serial log.
- **The program that runs** is the one built into the guest image, unless the target has a `rootfs` (see "Running your own
  program", below).
- **Faults of the host or the tooling are never findings.** A trial that meets one ends the run with an error and is
  never counted as a finding. The faults are: another run holds the host; a program could not be started; no `vmm` module
  is loaded, or the loaded one is not the one seen at the start; a program or a library does not match its pin; the VM did
  not connect to the control socket or reach its first stop; the control connection ended unexpectedly; the resume
  command was not taken; the VM stopped again after it was resumed; log size bound reached; not enough free space; the
  serial log is missing or empty; the VM ended without reporting an exit status; the program's exit report does not match how the VM ended; the VM program did not exit; the input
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
  then killed, and destroyed once more; a VM that will not go is an error, not a wait. If Hairspring returns, errors or panics, it
  ends the VM, its starting process and its control socket first. If Hairspring itself is killed (SIGKILL, a second Ctrl-C, or the machine
  loses power) nothing can clean up, and a VM may be left running: see "Running without root" for how to find and remove it.
- **Bounded logs.** The size of the VM's log and of the serial log is looked at while a trial runs. A trial that passes a
  bound is ended. Until a write rate has been measured on a host the bounds are 256 MiB and 16 MiB, a trial is cut off
  after 100 seconds at most, and at least 2 GiB must be free under the state directory. The last megabyte of a log is
  kept after an error or a finding; a session that keeps everything keeps every log and input file in full.
- **A VM that stops again after it was resumed** is reported as that, and the kind of the stop is recorded. It is an error
  of the host and never taken for the branch limit.
- **The branch limit.** A limit of 4,000,000,000 branches applies to every trial. When a program uses it up, the VM ends by
  itself, and its log ends with the fence exit (`VMEXIT reason=DET_FENCE(29)`) and the three final state hashes. The VM then
  cannot tell its director, because the host has closed that connection, so it either writes `director event write failed`
  to its standard error (which shares the log) and ends by status 4, or dies by SIGPIPE; the source does not say which, the
  status is not recorded, and nothing here depends on it. Only that whole end, read from a log that is complete and was armed
  at that limit, is judged as a trial that used its instruction budget, which is inconclusive and not an error. It
  overrides an exit report in the console log, since a program can write one itself. A log that is cut short, that ends after
  a different exit (a guest halt, a destroyed VM), or that says more after the hashes is an error of the host (the VM ended
  without reporting an exit status); a finding in the program's output still counts first.
- **A pass needs an end that agrees with the exit report.** When a guest exits in the normal way, the
  log ends with the guest's exit call (`VMEXIT reason=VMCALL(26)`, `VMCALL_EXIT: code=<n>`) and the three hashes, and `n` is
  the reported code (128 plus the signal for a signal). An exit report on any other end, or with another status, is not
  believed and is an error of the host, unless the output holds a finding (the message is "the program's exit report does not match how the VM ended"; with no report
  at all it stays "the VM ended without reporting an exit status"). This check does not stop a program that writes a forged
  exit report and also makes the guest's exit call itself with the same status: that is judged as a pass. In the dhyve
  source the kernel module's exit handling for that call (`vmx.c`) and the VM program's handler (`vmcall.c`) read no
  privilege level, so any program in the guest can make it, not only one running as root.

The backend never loads or unloads a kernel module; an operator does that. It runs as an ordinary user and never uses
`sudo` (see "Running without root"). The three commands that drive a VM (start a VM, destroy a VM, checkpoint a VM) run as
`env -i LD_LIBRARY_PATH=<lib> <program> ...` with the pinned program and library directory. The only other programs it runs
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

Every capability flag is `false`, including replay and confirm. Replay, branching, bundles that can be replayed, workers and
`hairspring gc` do not use this backend. A sweep runs (`hairspring test --sweep`, below). A config may name `backend = "dhyve"` (below); a run is reached through
`hairspring test`, through the session driver below, or through the Rust API. Runs on this backend are never used to back
a claim.

### Running your own program

A `process` target with `backend = "dhyve"` and a `rootfs` runs a Linux program of your own in the guest:

The configuration file is `hairspring.toml` in the folder you run `hairspring` from (`--config FILE` names another one). A
relative `rootfs` is read from that same folder. Load the settings file first (see "Settings").

```toml
[target.myapp]
kind = "process"
backend = "dhyve"
command = ["/usr/bin/myapp", "--check"]   # command[0] is an absolute path inside the rootfs
rootfs = "/srv/myapp-root"                # a directory on the host that holds the whole tree the program needs
env = { MODE = "test" }
cwd = "/work"                             # optional, defaults to /
trial_timeout_secs = 30                   # at most 100
memory_mib = 512                          # optional: the guest's memory, 256 (the default) to 2048 in steps of 64
branch_limit = 4000000000                 # optional: 1,000,000,000 to 4,294,967,296 (the default is 4,000,000,000)
```

**An example you can run.** The guest kit holds `lost-update`, a small static Linux x86-64 program with a planted race (two
threads each add one to a shared counter and some updates can be lost); `lost-update.c`, its source (also
`guest/dhyve/programs/lost_update.c`); and a ready `hairspring.toml` for it. It exits 0 when no update was lost and 1 when one
was, and prints `counter=<n> expected=<m>`. `packaging/dhyve/README.md` (step 13) shows how to set it up and run it.

`memory_mib` and `branch_limit` are for this backend only: they are refused on any other backend and any other kind, and a value
out of range is refused when the file is loaded. Leave them out and the target is as it was before they existed. See "The guest's
memory" below for what `memory_mib` changes and what it costs.

Every Hermit-only key is refused for such a target, and a message never repeats the value it refused: `parallelism`
above 1, `hermit_args`, scheduler options, `pass_env`, `hang_is_violation` and a `trial_timeout_secs` above 100. `rootfs`
is refused on any other backend and on any other kind. A default build (without the `dhyve` feature) still loads a file
that has such a target and runs its other targets; running the dhyve target says the backend is not available in that
build.

**What the run builds.** Before the prepare, the run reads the tree under `rootfs` and writes one archive (newc cpio) of it
into `<state>/images/<stamp>.cpio`, appended to the base initial RAM disk, which is left as it is. The archive holds
`hs/argv`, `hs/env`, `hs/cwd`, `hs/tree` (the entry and byte totals the host counted) and the tree as `hs/root/...`; the tree is never merged into the guest's own `/`. The same
tree gives the same bytes. The image is removed when the run ends, on every path, and an image left by an earlier run is
refused and left alone. A run's bundle records the SHA-256 of the base image, the kernel and the built image.

**A seed repeats only with the same input.** The same seed gives the same execution only with the same files, the same
permissions (copying a folder can change them), the same command and environment, and the same guest image. Plainly: **a seed
repeats only with the same guest image, the same kernel, the same program and the same Hairspring build.** A seed that fails
with one image can pass with another, even when the program is the same: the guest's own programs (`hs-launch`, `hsctl3`) are
part of the image, and a different compiler gives them different code, which can change when the run is interrupted. Take seeds from a sweep made with the image you will use, and do not carry them to another image, a rebuilt kit or a
new Hairspring build. At the start of
a run, before any VM starts, the backend prints one line on standard error, `dhyve input <12 hex digits>: ...`, and every
finding's bundle records the full `input_id` with the parts it was made from: `image_sha256` (the built image, which holds
the program's files, their permissions, the command, the environment and the directory), `kernel_sha256`, `bhyve_sha256`,
`bhyvectl_sha256`, `lib_manifest_sha256` (a link in the library directory is recorded with its target and the hash of the contents it resolves to; an entry that cannot be read makes the part read `unknown: <names>; the others <hash>`),
`vmm_module_sha256`, `vm_args_sha256` (the VM program's arguments and the guest's kernel command line, with the VM's name,
the socket and run paths, the stamp and the files of the run replaced by fixed values), `vm_cpus`, `vm_memory`,
`branch_limit` and `hairspring_build` (what `hairspring --version` prints). Beside them, as information that is not in the
id: `cpu_model`, `os_release` and `checkpoint_branch_count`.

**An equal id says that those parts are equal. It does not guarantee an equal run.** It does not cover the checkpoint files
(they can differ from one prepare to the next, and are left out on purpose), the host's CPU and release (recorded, not in the
id), libraries the VM programs load from outside the VM library directory, the seed of the prepare, or the state of the machine. `vmm_module_sha256` is the hash of the file the loaded module came from, taken from the path
`kldstat -v` gives for it (`unknown` when there is no such path or the file cannot be read); the file could have been replaced after
the module was loaded. A part that
could not be read is recorded as `unknown`, and the run goes on; two `unknown` parts compare equal whatever was behind them.
`hairspring_build` is the commit and its date, or `unknown` when the build had no git information; it does not mark
uncommitted changes, so two builds of one commit with local edits have the same value.

Nothing compares a new run with an earlier finding: to check that a seed is run against the same input, compare the
`input_id` of the two bundles, and look at the parts to see which one differs. This is recorded in the bundle and printed
on standard error only; the run's JSON output has no field for it.

The tree is read without following links (a link is stored as a link, verbatim), refuses a device, FIFO or socket outside
`dev/`, keeps the setuid bits, and does not keep owners (every entry is owned by root in the guest, so a program that
refuses to run as root will not work). `proc`, `sys` and `dev` (mode 0755) and `tmp` (mode 1777) are added when the tree
lacks them, and so are `etc/hosts` (`localhost` for 127.0.0.1 and ::1), `etc/passwd` (root and nobody) and `etc/group` (root and
nogroup) with `etc` itself; an empty `etc/hosts`, which `docker export` leaves, is filled in the same way. Any other file the tree
has, an empty `etc/passwd` or `etc/group` included, is never changed, and nothing is added when `etc` is not a directory or a file is a link. What the host adds is counted like the rest
(four entries and 12 KiB when the tree has no `etc`). `hs/argv` and `hs/env` hold NUL-terminated strings and `hs/cwd` one absolute path with a closing NUL, 128 KiB at most between them. A target that sets `HAIRSPRING_SEED` or `HAIRSPRING_PROC` in its `env` is refused, because the launcher sets both itself. A relative `command[0]`, a tree over what `memory_mib` allows (48 MiB and 15,000 entries at the default), a name over 4,095 bytes, or a NUL in the command, an
environment name or value, or the directory is refused before any virtual machine starts (and a relative `command[0]` is
refused when the configuration is loaded).

**The program is checked in the tree first.** Before a lock is taken or a VM starts, the host looks for `command[0]` in the
tree it is about to pack, following links only inside the tree. It refuses at once, with the program and the rootfs named,
only what certainly cannot start. In any doubtful case (a damaged header, a relative `#!` interpreter, a script that names
another script, a file of no known kind) it says nothing and the guest decides. It refuses when the program:

- is not there: `/no-such-program is not in the rootfs DIR, so the program cannot start`;
- is not a regular file (a directory, a link loop, a link that leads nowhere in the tree);
- has no execute permission at all: `no execute permission (mode 0644) on /bin/app in the rootfs DIR; run chmod +x on it`;
- is an ELF file for another processor (anything but x86-64 and 32-bit x86, which the guest kernel runs; only the machine field decides), or is a Mach-O or Windows executable;
- needs an interpreter that the tree does not hold, whether the dynamic loader of a dynamically linked program or the
  interpreter of a `#!` line: `/bin/app needs /lib64/ld-linux-x86-64.so.2, which is not in the rootfs DIR`. When a script's
  interpreter is there but needs a loader that is not, the message names the loader and who needs it;
- is a script whose `#!` line ends in a carriage return (Windows line endings), because the guest looks for an interpreter
  with that character in its name (unless the tree really holds a file of that name). A program or interpreter under `/proc`, `/sys` or `/dev` is left to the guest, which mounts those.

The check reads only the first bytes of the program and its program headers, and does not run anything. It does not look at
the libraries a program loads later. A program the host accepts can still fail in the guest; that is reported as
`the program could not be started in the guest (stage exec, error N)`, and the prepare ends as soon as the guest's console
holds that complete line, instead of waiting out its time limit.

**What is counted.** The guest's memory has to hold the archive and the unpacked tree at once, so the caps are what the
guest can unpack, counted the way the guest counts them (they follow `memory_mib`: see "The guest's memory"). Entries: every directory, regular file, symbolic link and every
name of a hard link below the root, including the `proc`, `sys`, `dev` and `tmp` directories the host adds; not the root
itself. Bytes: each regular file's size rounded up to whole 4,096-byte pages (an empty file counts nothing), each symbolic
link one page, a directory nothing, and each name of a hard link in full. A tree of many small files is therefore counted
by pages, not by its sizes. `hs/tree` holds `entries=<n> bytes=<m>`. Before it mounts anything the guest counts `hs/root`
again and ends the prepare with `HS_LAUNCH_FAIL unpack 0` if the two differ, and the prepare refuses a kernel that says
"Initramfs unpacking failed". So a tree the guest could not unpack whole is never run as if it were whole.

**What the guest does.** A launcher in the guest image (`hs-launch`) changes root into `hs/root`, mounts `proc`, `sys` and
`dev` (a small tmpfs with `null`, `zero`, `full`, `random`, `urandom`, `tty`, the `fd`, `stdin`, `stdout` and `stderr` links,
`pts` with `ptmx` linked to it, and `shm`, a tmpfs of its own of a quarter of the memory), brings the loopback interface up
(127.0.0.1 and ::1: the guest starts with it down, and no other interface exists), sets the environment and directory, and runs `command` with the guest's seed in `HAIRSPRING_SEED`; there is no
`PATH` search, so `command[0]` must be absolute. The environment is the one the Hermit backend gives (`PATH`, `LANG`,
`LC_ALL`, `TZ`, the Python pins) plus `HAIRSPRING_PROC=p1` and `HOME=/` when unset, and the target's own `env`.

**What a trial reports.** The program's standard output and standard error come back on the guest's console as frames
(`O text` and `E text`, longer lines split into `O+`/`E+` chunks and a final `O`/`E`; a backslash, a byte outside printable
ASCII and the `_` of the guest's own ready mark are escaped). The launcher's own lines are never framed, so output the
program prints cannot be mistaken for them: `HS_USER_GUEST 1` (the image can run user programs; its absence at the prepare
refuses the run), `HS_IMAGE features=<1a|1b|both> off=<list|->` (what the image has; see the notices below; its absence refuses
the run), `HS_EXIT <code> <signal>` (last), `HS_LAUNCH_FAIL <stage> <errno>` (the program could not be started;
an error of the run and never a finding), `HS_CUT` (output past the 512 KiB the guest keeps was dropped, or a pipe was still open when the guest stopped waiting for it) and `HS_OOM` (the
guest ran out of memory). An exit code, a signal, or a `HAIRSPRING_VIOLATION:` or property failure in the output is a
finding; a clean exit with output that was cut or could not be decoded, an out-of-memory end, or a trial that used its
branch limit is inconclusive. After the program ends the launcher kills what it left behind and reads each output pipe to
its end however long that takes; only quiet time counts against the wait.

**How a trial is judged.** The judge asks for exactly one unframed `HS_EXIT` line. A trial that ended at its time limit
is a hang whatever the console holds, so a program that writes `HS_EXIT 0 0` to the console itself (a root program can
open it through `/proc/1/fd/1`) and then hangs is not a pass. Two unframed exit lines, or any unframed line after the job
line that the guest does not write, make a clean exit inconclusive (a finding is still a finding). Denying the program
access to the console is not done: there are too many ways to reach it, so the judging is strict instead. A trial that uses its branch limit ends when the limit is reached, not at the trial's time limit (see "The branch limit" above). Roughly 3.57
billion branches remain after the prepare, about 14 seconds of guest time.

**What a run prints and what it does not do.** The default guest image has the random-number stream, the start timing and
seeded preemption (`both`). The image says which it has on a console line and the run prints the notice that matches. For
`both`: "Experimental. In this guest image the seed chooses the program's random numbers, its start timing and where its
threads are preempted, on one guest core. Trying many seeds can expose a bug but does not promise to, and a run that finds
nothing does not show that there is none." An image built with `--features 1a` (random numbers and start timing only) prints
"Experimental. Seeds do not directly choose thread switches on this backend. Trials differ only in HAIRSPRING_SEED, the
guest's random numbers and start timing."; one built with `--features 1b` (preemption only) prints a notice that says so and
that this has not been shown to work on the target machine. An image
built for a control run (`--launch-off`, below) prints a `TEST IMAGE:` line instead of either notice and its failure bundles record `image_features` and `image_launch_off`. A program that reads the random-number instruction itself
(`RDRAND`) gets the same values in every trial. If the prepare's log says the CPU cannot trap that instruction, the run ends
with an error before any trial. A bundle from this backend cannot be replayed, so a failure says to run the seed again
(`hairspring test TARGET --sweep --seeds SEED..NEXT`, where NEXT is SEED plus one) and not to replay it. The default wall budget is 60 seconds and starts
after the prepare, which is one trial at the longest trial time (100 seconds), and as many as fit when trials are shorter. A run that judged no trial, or only inconclusive
trials, is an error, never a pass. The host warnings for Hermit are not printed for a target of this backend. This is for
`hairspring test` on the FreeBSD host only; a mixed deployment (a server that dispatches runs to other machines) is not
covered.

**Trying many seeds.** Use a sweep: one prepare (about two minutes; the guest is booted, stopped and checkpointed once for each command), then one trial per seed (about three seconds each), and
a finding does not end the run.

```
hairspring test myapp --sweep --seeds 1..21 --budget-secs 400
```

`--seeds A..B` runs the seeds A up to but not including B, in order, so `--seeds 7..8` runs seed 7 alone. `--sweep --seed A
--trials N` runs N seeds from A. The wall budget (`--budget-secs`, default 60 seconds) starts after the prepare and ends the sweep
between trials, so give it at least three seconds a seed; a sweep it cuts short says how many seeds it ran, out of how many asked for, why it stopped and the seed to go on from (`coverage` in the JSON, one line in the text; the exit status is 3 when you named the range and nothing failed, 0 when you did not). A sweep in which no seed failed but one or more seeds were counted as `inconclusive`, `unusable` or `infra` (a hang, an out-of-memory kill, a branch limit, unusable output, a host error) gave no answer for those seeds: it is `INCONCLUSIVE` and exits 3, not `PASSED`. `--budget-secs` goes above 600 for this command on your own machine, to 86,400. The summary
gives counts that add up to the seeds run, and the first failing seeds (at most ten, lowest first); a hang is counted as
`inconclusive`, a trial whose output could not be used as `unusable` and an error in one seed as `infra`, each apart from
the passes:

The text output of a sweep names the result, then the counts. Nothing is printed on screen during the prepare (about two minutes).
When a seed failed, the shape is as follows (the counts are from one test run of the example program, 50 seeds from 1001, with a
different build; your counts and seeds will differ; the bundle text is cut):

```
hairspring: sweeping lost-update (seeds 1001..1051)
FAILED  lost-update (dhyve)
  exit code 1
  steps (0):
  bundle:
    hairspring-bundle v2
    seed=1003
    ... (the other lines of the bundle)
  sweep: 50 trials: 42 pass, 8 violation, 0 inconclusive, 0 unusable, 0 infra
  failing seeds: 1003, 1018, 1026, 1034, 1036, 1039, 1042, 1048
  hits: ... (a count of failing seeds out of the rated trials, with an interval)
  bundle written: .hairspring/bundles/lost-update-XXXXXXXX.hairspring  (run again with: hairspring test lost-update --sweep --seeds 1003..1004)
```

The bundle shown is the lowest failing seed's, and a `bundle written` line follows for each failing seed. When no seed failed the
first line is `PASSED  lost-update  (N steps, T trials, M ms)`, followed by the `sweep:` line and a `hits:` line, with no
`failing seeds:` line. The shapes were checked against the stand-in VM programs; the counts come from the real machine run.

`--format json` prints the same counts as JSON (`sweep` has `passes`, `violations`, `inconclusive`, `unusable`, `infra`,
`trials` and `first_failing_seeds`), and `--bundle-dir DIR` says where the bundle files go (default `.hairspring/bundles`).
Load the settings file in every shell before a sweep. One seed alone takes about two to three minutes, because the prepare is
done for each command; 50 seeds took five minutes. A sweep that gave no answer for some seed is `INCONCLUSIVE` and exits 3.

The lowest failing seed is the failure with its bundle; each later failing seed has a bundle of its own, up to the same
ten. The intent is that a seed gives the same verdict alone and in a sweep: the fake VM tests check that the verdict and its
reason are equal, and on the real machine, two seeds (one that failed and one that passed) gave the same verdict alone and in a sweep. That is two seeds, not a proof. Each command prepares for itself and removes its
checkpoint when it ends: nothing is kept between commands, so running a failing seed again (`--sweep --seeds 4..5`)
starts from a fresh prepare. `--confirm` is refused before the prepare starts, with a message that names that command.

*Bundles are written as the sweep goes.* Each finding's bundle is written to `--bundle-dir` as soon as the seed is judged,
before the next seed starts, so an early end (below) or a crash of Hairspring later in the sweep cannot lose it. A
bundle that cannot be written (the disk is full, say) is reported at once and ends the sweep with an error that names the
seed; the finding is still in the result. The bundle directory is checked before the prepare starts, so two minutes are not
spent on a sweep whose findings could not be kept. If a bundle cannot be written when the run is over, the command still
prints the failure, the run id it is stored under (see it with `hairspring show RUN_ID`) and the write error, and exits 2,
the error status, which takes precedence over the violation status (1) because a violation was found and the command could
not keep what it is for.

*How a sweep can end early.* When it ends for one of the first three reasons below, the trials judged so far, every finding
and its bundle are kept, and the checkpoint is removed:

- Ctrl-C takes effect between trials (a trial that is running ends first, at the latest at its time limit). The run is
  stored as cancelled with its trial rows, the bundles already written are named, and the exit code is the one the other
  backends use for an interrupted run.
- Three trials in a row that fail in the host (not in the program) end the sweep. The text output says so,
  `ended early: 3 trials in a row failed in the host; the last: ...`, and a sweep that had found something is still
  reported as failed (exit 1). A pass or any other verdict between them starts the count again. A sweep that ends this way
  prints counts and no summary line of its own; they cover the trials judged, not the seeds asked for.
- The wall budget ends it between trials, and the summary says how many seeds were run.
- A crash of Hairspring (a panic) is different: the trials judged before it are not stored, so the counts leave them
  out, and the run is stored as an error that says so. Bundles already written stay on disk. Because a prepare takes
  minutes, a crashed dhyve sweep is not run again (the other backends run a crashed job again, up to three times).

*A program that may be missing a library.* If the program exits 127 and everything it printed is one line in the shape of
the dynamic loader's message (glibc's `NAME: error while loading shared libraries: LIB: ...`, or musl's `Error loading
shared library LIB: ... (needed by ...)`), the seed is reported as an error, not a finding. The message says the program
"appears" to need a shared library that is not in the directory it was given, and shows the line. The name in the line is
not compared with the program's: a script's child can print such a line, and musl ignores the name. Any sign of a finding
in what was read (a property failure anywhere in the output, output that was cut or could not be read back, a line written
straight to the console) wins over this reading, and so does an exit code other than 127: cut or incomplete output is never
taken for a missing library.

Known gaps: a program running as root in the guest can still use the hypercall that reaches the VM and can write to the
console (see above). Children the program leaves behind are killed as soon as the program ends, before the output is read
to its end. A child that is still writing when the program exits can therefore lose its output, and the run can then
still pass.

**Getting the guest image on a FreeBSD machine.** `guest/dhyve/get_guest_image.sh --out NEWDIR [--kit KITDIR] [--yes] [--from DIR]` is a POSIX `sh` script that needs only FreeBSD base tools (`fetch`, `ar`, `tar`, `awk`, `sort`, `mktemp`, `find`) and no root, package or compiler. It shows the files it will download (the Ubuntu `linux-image-6.17.0-42-generic` and `busybox-static` packages, both GPL-2.0, and the guest kit below, with sizes and where they come from) and asks first; `--yes` skips the question and `--from DIR` uses `.deb` files already in DIR (DIR must not be inside `--out`; nothing in it is ever changed). `--out` must be a real folder of yours with mode 0700, not a link: the script makes it, or accepts one it made earlier, and works only inside it. Each download goes to a `mktemp` name inside `NEWDIR/dl`, is checked for size and SHA-256 before it is opened, and is then renamed into place; a file already there that does not match is left alone and the run stops. Packages are read with `ar` and `tar` only: no maintainer script runs, only the one named file is read from each, and a link, a duplicate or a name that leaves the folder is refused. The kernel and busybox inside are checked against the pinned files, the image is written by the script itself (the same newc archives as `tools/cpio_newc.py`), built beside the final place, checked again and renamed to `NEWDIR/image`. A finished image that verifies is kept as it is; one that does not is moved aside (`image.old.*`), never deleted. A lock stops two runs at once and a lock left by a run that is gone is reported, not removed. Exit status: 0 done, 1 declined, 2 refused before anything was done, 3 a check failed, 4 a download failed, 5 a write failed (for example a full disk). `fetch(1)` follows redirects (the files come through `launchpad.net` and `launchpadlibrarian.net`) and has no option to refuse a redirect to plain HTTP, so the SHA-256 check is what protects the content; the script says so before it downloads.

**The guest kit.** `guest/dhyve/build_kit.sh --cc gcc --out DIR` builds `hsctl3` and `hs-launch` (public source in `guest/dhyve/src`, Apache-2.0) with a static musl compiler twice and stops unless the two builds are byte for byte equal, then builds the example program `lost-update` (`guest/dhyve/programs/lost_update.c`) the same way and compares its two builds too, then packs them with the two init scripts, a `NOTICE`, musl's `COPYRIGHT` (the file from the musl 1.2.5 source, kept in `guest/dhyve/kit/MUSL-COPYRIGHT`), the example's source and its ready `hairspring.toml` (`guest/dhyve/kit/hairspring.toml`) and SHA-256 sums into `hairspring-dhyve-guest-kit.tar.gz`. The archive has ten plain files and no top folder: unpack it into a folder of its own, and give that folder to `--kit`. The guest image uses `hsctl3`, `hs-launch`, `base-init` and `init`; the example does not go into it. One toolchain is used for the kit everywhere: the official Alpine Linux 3.21 container image for x86-64 (Docker Hub `library/alpine`, digest `sha256:bc21487101ae47172509130ee1092cc273a831968d64b617776d1f69c81e42ab`) with `gcc=14.2.0-r4 musl-dev=1.2.5-r12 linux-headers=6.6-r1 tar=1.35-r2` from Alpine's v3.21 repository (`docker run --platform linux/amd64 ... sh -c "apk add --no-cache <those>; sh guest/dhyve/build_kit.sh --cc gcc --out /out/k"` reproduces it on any machine with Docker). The kit archive is 74297 bytes with SHA-256 `04439168f28884b59055a879227b770ac7f60c67b432ded1e6af1104f21d2a02`; two separate container runs gave it. The release workflow's `guest-kit` job runs the same build, fails if its archive differs from the size and hash pinned in `get_guest_image.sh`, and attaches the archive to the release; the script downloads it by exact name, size and hash once the release tag is filled in (blank until the first release; `--kit DIR` works without it, and `--from DIR` does not replace the kit: pass `--kit` too or the kit is downloaded). If Alpine removes one of those package versions the install fails; update the versions, the pins and this paragraph together. The programs and the image pinned in the script (`initrd-both.cpio`, 2238464 bytes, SHA-256 `8e40a6a8c33e6e1aa02242b60a985023b2d0bcb1596c2914684b9bce6011c2ff`) are what the script builds from the kit above and the two downloaded packages. They are not the bytes of any earlier hand-built image: a different compiler gives `hsctl3` and `hs-launch` different code, so a seed taken with an earlier image does not carry over.

**FreeBSD binary.** The release workflow's `freebsd-x86_64` job cross-builds `hairspring` (with `--features dhyve` and the web interface compiled in) for FreeBSD 15 on x86-64 from the released commit, against a sysroot unpacked from FreeBSD 15.2's `base.txz` after its size and SHA-256 are checked, and attaches `hairspring-freebsd-x86_64` with its `.sha256` to the release; no release is drafted unless this job and the guest-kit job both succeed. Neither file is published yet: they come with the first release that has them. The job cannot run the binary; it checks the ELF header and that the web assets are inside. Both jobs can be tried without making a release by running the Release workflow by hand.

Maintainers: set `KIT_TAG` in `guest/dhyve/get_guest_image.sh` in the commit that is tagged; the release workflow fails before any build if it is empty or differs from the tag (`scripts/check-kit-tag.sh`, tested by `guest/dhyve/tests/test_check_kit_tag.sh`).

`guest/dhyve/tests/test_get_guest_image.sh` runs the script against stand-in archives and a stand-in `fetch` (bad hash, short or truncated file, links, paths that leave the folder, an extra archive member, interrupted download, second run, a reused folder, locks, signals, a full disk). These tests use stand-ins and are not the real run stated under "Setting up a machine".

**Building the guest image.** `guest/dhyve/build_image.sh --base BASE.cpio --cc x86_64-linux-musl-gcc --out DIR` compiles
the launcher and the init script with a static x86-64 musl compiler, appends them to the base initial RAM disk with the
small newc writer in `guest/dhyve/tools/cpio_newc.py` (standard library only; byte for byte the same archive as the
earlier tool, which `guest/dhyve/tests/test_cpio_newc.py` checks when `HS_REFERENCE_CPIO_TOOL` names it), and writes
`MANIFEST.txt`. `--features` is `both` (default), `1a` or `1b`. `--launch-off LIST` (`rng`, `phase`, `preempt`, `all`) is
for a control run only: it builds the launcher with those mechanisms off, records `launch-off:` in the manifest, and the
image says so on the console, so a run prints the `TEST IMAGE:` line and a normal run can never be a control by mistake.
`guest/dhyve/tests/qemu_e2e.py` builds a target image with the backend's own code (`dhyve-user-tool`, built with the
`driver` feature), boots it in QEMU and judges the real console log with the backend's own judge. It tests function only,
not dhyve, and skips with a message naming what is missing when QEMU, a kernel, a base image or a compiler is absent.

### The guest's memory

`memory_mib` sets the guest's memory: 256 (the default, and what every earlier target had) to 2048, in steps of 64. The tree
you may pack follows from it by one rule: **the tree may take a quarter of the memory above 64 MiB, and at most 15,000 entries
for every 256 MiB.** The guest unpacks the archive into a RAM disk while the archive is still in memory, so the peak is about
twice the tree, plus 64 MiB for the kernel and the launcher.

| `memory_mib` | most bytes in the tree | most entries | free space in the root, tree at its limit |
|---|---|---|---|
| 256 (default) | 48 MiB | 15,000 | about 75 MiB |
| 512 | 112 MiB | 30,000 | about 162 MiB |
| 1024 | 240 MiB | 60,000 | about 335 MiB |
| 2048 | 496 MiB | 120,000 | about 683 MiB |

The last column is what a program could still write to the root before it filled (`/tmp` is part of it). It was measured
under QEMU with a tree of that size and one 1 MiB file at a time written until the disk was full; the guest's own memory use
differs a little between QEMU and the real machine, so read it as about right and not exact. A tree over the limit is
refused before any VM starts and the message names the size, the limit and the smallest `memory_mib` that would hold it
(`memory_mib` = 960 would fit it), or says that no value up to 2048 would.

What else changes with the memory, and what does not:

- **The root RAM disk** is 60% of the guest's memory (the kernel's own default is half). `/dev/shm` is a tmpfs of its own of
  25% of the memory, where it used to be a directory in a 1 MiB tmpfs. Both are shares of the memory, so they are the same on
  every boot of a guest of one size. A program that writes to the root and to shared memory can together ask for more than the
  memory holds; the guest then ends as out of memory (`HS_OOM`), which is inconclusive.
- **The checkpoint is as big as the memory**, and its time to take and to restore grows with it. The waits of the run (the
  prepare, the checkpoint, the restore, the shutdown) are multiplied by `memory_mib` divided by 256, rounded up. These
  multipliers are upper bounds chosen for safety, **not measured**: nobody has timed a prepare or a restore at 512, 1024 or
  2048 MiB on the real machine. Expect a longer prepare and a larger state folder.
- **Free space.** A prepare writes the guest's memory to a file and keeps a checkpoint as big again, so the state folder needs
  twice the memory, plus 272 MiB for logs, plus the image built for the run (about the tree limit and 4 MiB, a little more with very many files), and never
  less than 2 GiB: about 2.5 GiB at 1024 MiB and 4.8 GiB at 2048 MiB. The prepare checks the whole sum before it starts a VM.
  After it the checkpoint stays, and each trial asks again for room for one more copy of the memory and the logs.
  `dhyve-host-check.sh --state DIR --memory MIB` checks it ahead of time.
  A trial that does not pass keeps its logs for you to read but not `state_mem.bin`, a whole copy of the guest's memory: it is
  removed once the trial is judged (nothing reads it again; the session-driver tool, which keeps everything, still has it).
- **The input id and the bundle** record the memory (`vm_memory`), the branch limit and the VM arguments, so a finding made at
  one memory is never mistaken for one made at another.
- The chained and crash-point drivers (below) are only used by the session-driver test tool and always use the default memory
  and branch limit. A `hairspring test` target sets the shape.

`branch_limit` is the number of branches a trial may use before it is ended (see "The branch limit"). It runs from
1,000,000,000 to 4,294,967,296 (2^32); the default is 4,000,000,000. The prepare itself uses about 430 million, and the run
refuses a limit the prepare has already used up. The ceiling is there because the counter is 32 bits wide: the kernel module
(`packaging/dhyve/patches/dhyve-port.patch`) keeps the performance counter that counts branches at 32 bits (`vmx_pmc_mask()` is
`UINT32_MAX`) and `vmx_det_fence_rearm_internal` programs the countdown modulo 2^32, so a limit above 2^32 would
make the counter's interrupt come far too early, and the VM could then run one instruction at a time, too slowly to finish.
More than that needs a change to the module, not only to this key. No value other than the default has been run on a real
machine. Raise the limit only if a trial ends at it ("inconclusive: branch limit"), and expect a trial
that uses all of it to take proportionally longer.

### Bringing a program from a container image

A container image is a convenient way to collect a program and everything it needs. `docker export` writes a container's files
as a tar archive, which is the tree `rootfs` wants:

```
docker create --name myapp-tree myimage:tag
mkdir tree && docker export myapp-tree | tar -xp -C tree
docker rm myapp-tree
```

Unpacking as an ordinary user is enough: owners are not kept anyway. Then:

1. **Set `memory_mib`** so the tree fits (see the table above, or let the refusal name the value). Two images measured under
   QEMU: `python:3.12-slim` (about 123 MiB, 5,580 entries) fits at 576 MiB; `postgres:16-alpine` (about 310 MiB, 3,875
   entries) fits at 1280 MiB. Trees this big are better trimmed if you can: a smaller tree needs less memory, a smaller
   checkpoint and a shorter prepare.
2. **Everything is owned by root.** The archive keeps no owners, so a program that refuses to run as root, or a data folder
   that must belong to a user, needs a script as `command[0]` that makes the folders, hands them over (`chown`) and starts the
   program as the user with whatever the image has for it (`su-exec`, `gosu` or `setpriv`). The image's own `/etc/passwd`
   supplies the user. If it has none, the guest's minimal one has only `root` and `nobody`.
3. **Several processes from one script.** `command[0]` is one program, so a database and the client that tests it go in a
   shell script (`/bin/sh /run.sh`), started as `command = ["/bin/sh", "/run.sh"]`. The guest has one processor, so a script
   that starts a server in the background must wait for it (`pg_ctl -w`, or a loop that tries to connect) before it uses it.
   The script's exit status is the trial's.
4. **Check the tree for what the guest provides.** Loopback is up with 127.0.0.1 and ::1; there is no other network
   interface. `/etc/hosts`, `/etc/passwd` and `/etc/group` are added when the tree has none (or an empty `hosts`, which
   `docker export` leaves). `/etc/resolv.conf` is not added: nothing can be resolved but the names in `/etc/hosts`.
   `/dev/ptmx`, `/dev/pts`, `/dev/tty`, `/dev/shm` and `/dev/null` and its kin are there.
5. **Go programs** see one processor, so Go sets `GOMAXPROCS` to 1 and the program runs one thread at a time. Set
   `GOMAXPROCS` in `env` (`env = { GOMAXPROCS = "4" }`) if you want the runtime to use more worker threads, as it would on a
   bigger machine; they still run on the one processor.
6. **Hard links count in full.** Each name of a hard link counts its file's whole size and an entry, as the guest unpacks it.
   A tree that keeps one binary under many names, as BusyBox does for its applets, is counted many times over and is refused
   when it does not fit. Replace the links with symbolic links, which count one page each, or leave the extra names out.
7. **A full disk is a finding.** The root is a RAM disk of a share of the memory, so a program that writes more than it holds
   fails with "no space left on device". If it then exits with a non-zero status, that is judged like any other exit: a
   finding, not an error of the run. Raise `memory_mib` (or write less) if the program is meant to have room.
8. **Java and other runtimes** that size themselves from the memory see `memory_mib`, less the tree: give them a limit
   (`-Xmx`) that leaves room for the program, the RAM disk and `/dev/shm`.

Under QEMU, with the real guest kernel and the host's own image builder and judge, an untouched `python:3.12-slim` ran a
script of threads, a thread pool, a loopback server with clients, a queue, SQLite and 8 MiB of shared memory, and an untouched
`postgres:16-alpine` ran `initdb`, started the server, ran a query and stopped it, all as the `postgres` user from a script
that made and handed over the folders. **QEMU shows that the program runs in the guest. It says nothing about dhyve: no
checkpoint, no restore, no deterministic time, and QEMU's timing is not the real machine's.** Neither has been run on the real
machine.

**A failure to set up the program is a finding.** If the guest cannot start `command[0]` at all (`HS_LAUNCH_FAIL`), the run
ends with an error, never a finding. But a script you wrote that fails to set up (a folder it could not make, a user it
could not find, a server that never started) exits with an ordinary status, and that is judged like any other exit: a finding.
To tell the two apart, read the output of the first trial: a set-up failure of a script shows its own messages on standard
error and the same exit status for every seed, while a bug the seed exposes changes with the seed. Have the script print what
it is about to do, and use a status of its own (such as 70) for "could not set up", so it can be told from the program's.

### Settings

| Variable | Meaning |
|---|---|
| `HAIRSPRING_DHYVE_BHYVE`, `HAIRSPRING_DHYVE_BHYVECTL` | The two VM programs, by absolute path. |
| `HAIRSPRING_DHYVE_STAMP` | The session's stamp, for example `20261201T0540Z`. With none, a stamp is taken from the counter. |
| `HAIRSPRING_DHYVE_CORE` | The host core a VM is pinned to: 1, 2 or 3. Defaults to 1. |
| `HAIRSPRING_DHYVE_PIN_BHYVE`, `HAIRSPRING_DHYVE_PIN_BHYVECTL`, `HAIRSPRING_DHYVE_PIN_LIB` | SHA-256 of each program, and of the library directory's manifest (one `<sha256>  <name>` line for each file, sorted by name). |
| `HAIRSPRING_DHYVE_LIB` | The directory they load their libraries from. |
| `HAIRSPRING_DHYVE_STATE` | The directory for the lock, the stamp counter, checkpoints and each VM's files. |
| `HAIRSPRING_DHYVE_KERNEL`, `HAIRSPRING_DHYVE_INITRD` | The guest's kernel and initial RAM disk. |

`HAIRSPRING_DHYVE_SUDO` no longer exists. If it is set, the backend stops with a message that says to remove it. The device
(`/dev/vmmctl`) and the socket directory (`/var/run/bhyve`) are fixed; only a build with the stand-in programs can be told
others.

### Running without root

The backend runs as an ordinary user, with no `sudo`. A VM program is started directly by that user, so the VM, its
checkpoint files and its control socket all belong to that user. Setting up the host is a job for an operator, and it has to be done again after every restart of the machine, because the
module is not loaded at boot. As root, run `dhyve-module.sh load --user NAME` in `packaging/dhyve`, where NAME is the account
that will run Hairspring (see "Setting up a machine" for what to install first), from a copy of the folder that root has
checked and the ordinary account cannot change (`packaging/dhyve/README.md`, steps 8, 9 and 15). Right after a restart the
device is gone: `dhyve-host-check.sh --loaded` says `FAIL  vmm  no vmm module is loaded; run dhyve-module.sh load`, and
`hairspring test` is refused until root has loaded the module again. The load then says that `module.state (loaded)` is left
from an earlier boot, puts the paths back, removes the record and goes on. The installed files stay. The script checks the machine before it loads
anything and puts everything back if a step fails. Or by hand, only if `sysctl hw.apic.x2apic_mode` is 1 (a load by hand skips
the script's other checks): run `kldload PATH/vmm.ko`, where `PATH/vmm.ko` is the full path of the patched `vmm.ko` that belongs
to this bhyve (FreeBSD's own vmm module does not work here; if it is loaded, stop every VM and run `kldunload vmm` first), then
hand the device to NAME: `chown NAME /dev/vmmctl` and `chmod 0600 /dev/vmmctl`, and `mkdir -p /var/run/bhyve`,
`chown NAME /var/run/bhyve` and `chmod 0700 /var/run/bhyve` (a link at `/var/run/bhyve` is removed first). Hairspring never
does any of it.

**An account that can open `/dev/vmmctl` can create and control virtual machines on that machine,** and so reaches the
kernel's virtual machine interface directly. Use a dedicated account on a machine that nobody else uses.

Before it takes the host lock, writes a file or starts or destroys anything, for a prepare, each trial and each slice, the
backend refuses, with a message that names the path and the fix, and leaves nothing behind, when:

- it is running as root;
- the `vmm` module is not loaded;
- `/dev/vmmctl` is missing, is not owned by this account, or cannot be opened for reading and writing by it;
- `/var/run/bhyve` is missing, is a link, is not a directory, is not owned by this account, can be written to by a
  group or by others, or lacks write and search permission for its owner.

### If a run is refused

`hairspring test` prints the refusal short, reason first and then what to do, and points to `hairspring doctor --backend dhyve`
for the full steps. For a module that is not loaded it reads:

```
ERROR   t: no vmm module is loaded (/dev/vmmctl does not exist. As root, run `dhyve-module.sh load --user NAME` in packaging/dhyve, where NAME is the account that runs Hairspring (its README.md says what to install first); `hairspring doctor --backend dhyve` has the full steps.)
```

A device that this account cannot open or does not own, and a socket directory that is wrong, are reported the same way, each
with its own reason and a short fix. For a device the reason reads: `/dev/vmmctl cannot be opened for reading and writing by
this account (uid N) as its owner.`, and the fix is to run `chown` to the account that runs Hairspring and `chmod 0600` on it
as root. `hairspring doctor` says the same in its `access` line. `hairspring doctor` shows the full text: the script first, then the same steps by hand
(`kldload`, `chown`, `chmod`, `mkdir`), which are only safe to run when `sysctl hw.apic.x2apic_mode` is 1, because the script
checks the machine before it loads anything and a load by hand does not.

Whatever a backend reports as an error, the program cuts to 500 characters, with `...` at the end of a text that was cut,
before the server checks it, so a long reason is never replaced by "the result was refused". The server's check of what
a remote worker sends is unchanged. A finding's message is cut the same way, so a long reason from the guest, or several
long property messages, still give a finding with its bundle and exit status 1. The Hermit backend cuts the guest's own
words first, so that "reproduced 3/3" and "not reproducible" are never the part that is lost. A step's label and state are
cut the same way, to 500 and 4,000 characters. This backend stores no trial output on the server, so the guest's whole
line is only in the finding's `uart.log`, under `<state>/runs/`, where the last 1 MiB is kept. On the Hermit backend
the guest's whole line is in the trial's kept output (the web UI, or
`GET /api/runs/{id}/trials/{seq}/output/{stream}`), which holds the last 64 KiB of each stream at most, and a property's
whole message is in the trial's record (`GET /api/runs/{id}/trials/{seq}`).

Group membership never makes one of these checks pass. The machine check has an `access` row for the same conditions, except the module, which has its own row.

Each VM leaves a socket named for it in `/var/run/bhyve`. One routine ends every VM, on every path: it destroys the VM, ends
its process (waiting, then SIGTERM, then SIGKILL, each wait bounded), destroys once more if the first destroy failed, and then
decides from the facts whether the VM is gone: its process has ended, and a destroy succeeded or `/dev/vmm/<name>` no longer
exists. Only then is the socket of that exact name removed, if it is a socket and belongs to this user; nothing else in the
directory is touched. If the VM may still exist, its socket is left and a warning on standard error (the output of
`hairspring test`; this backend has no replay) names the VM and gives the exact `bhyvectl --destroy --vm=<name>` command. A warning never
changes a verdict, and never hides one. A failure to remove a socket is also a warning.

A VM can be left running if Hairspring is killed with SIGKILL, if a second Ctrl-C ends it at once (the first Ctrl-C asks it
to stop; the second ends the process the usual way, and it does not name the VM, because the handler is shared with other backends and
can only do what is safe in a signal handler), or if a VM will not end. List the VMs with `ls /dev/vmm`; the
names look like `vmvx_<stamp>_XB_r<nn>`. Remove one as the account that runs Hairspring with
`env -i LD_LIBRARY_PATH=<lib> <bhyvectl> --destroy --vm=<name>`, where `<lib>` is `HAIRSPRING_DHYVE_LIB` and `<bhyvectl>` is
`HAIRSPRING_DHYVE_BHYVECTL`. If its `bhyve` process is still there, end it by its process id (`ps`, then `kill <pid>`), and
remove its socket `/var/run/bhyve/<name>` yourself if it is left.

An unprivileged `bhyve` writes sixty-four `bhyve: failed to open /dev/pci: Permission denied` lines and one
`bhyve: pci_lpc_get_sel: Unable to find host selector of LPC bridge.` line to its standard error. They are in the VM's log, are not treated as a failure, and are far below the log bound.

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

`cargo test -p hairspring-dhyve` runs the run path against a fake `bhyve`, `bhyvectl`, `env`, `kldstat` and `cpuset` (one small program started
through links) that speaks the control protocol and can be scripted to misbehave: a stale stop sequence, a dropped
socket, a name that already exists, a resume that is not taken, a stop after the resume, a VM that does not go when it
is destroyed, a VM that ignores SIGTERM, a destroy that never answers, a module that is not loaded, a panic, a log
that grows past its bound, and more. Those tests show how this crate reacts to each scripted case. They say nothing about a real VM.
