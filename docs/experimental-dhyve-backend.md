# The dhyve backend

## Experimental, not covered by the support matrix, no results published

For anyone who wants to run their own Linux program on a FreeBSD machine under Hairspring, and for anyone who wants to know
what this backend does and does not do. This page is the reference. To set up a machine, follow
[packaging/dhyve/README.md](../packaging/dhyve/README.md): it is the one ordered path from a bare machine to a first run.
How the backend works inside (for maintainers) is in [dhyve-internals.md](dhyve-internals.md). Nothing here is covered by the
[support matrix](support-matrix.md), and nothing it does can back a claim about any language or program.

## What it is

dhyve is an experimental route for running an **unmodified Linux x86-64 program** inside a small virtual machine on a
**FreeBSD** host. The program under test is a Linux program, even though the host is FreeBSD. A seed chooses the
program's random numbers, its start timing and where its threads are switched, on **one CPU core inside the machine**; the
same seed with the same guest image, program and Hairspring build gives the same run. You try many seeds, and a seed on
which the program fails is a finding you can run again.

It is a separate route from the `process` backend (Hermit, on Linux). Neither says anything about the other. Nothing has
been proven about any language or program on this backend.

**What exists today:** a machine check (`hairspring doctor --backend dhyve`), and `hairspring test` (with `--sweep`) for a
`process` target that has `backend = "dhyve"` and a `rootfs`. A finding can be replayed and confirmed (`hairspring replay`,
`hairspring confirm`; see "Checking a finding again").
**Not available:** workers, `hairspring test --sweep --confirm` and `hairspring gc`.

The backend is off by default. A normal build and the Linux and macOS release binaries leave it out, and a default build
answers `unknown backend` for this name. The FreeBSD release binary has the backend compiled in;
it is still off until a target sets `backend = "dhyve"`.

> **You need v0.1-RC3 or later to set this up.** That is the first release with the files the set-up page downloads: the FreeBSD
> `hairspring` program, the guest kit and the source archive. Releases up to v0.1-RC2 don't have them.

## What fits, and what does not

- **The program** is a Linux x86-64 program (an ELF file, or a script whose interpreter is in the tree). Build it for Linux, not
  on the FreeBSD host: FreeBSD's compiler makes FreeBSD programs. A static binary is the simplest case: one file.
- **One CPU core** inside the machine. A program with threads runs them on that one core; this is what makes a seed repeat.
- **No network except loopback** (127.0.0.1 and ::1). Nothing can be resolved except the names in `/etc/hosts`.
- **Everything is owned by root** in the guest. A program that refuses to run as root needs a script that starts it as a user
  (see "Bringing a program from a container image").
- **A program is started by an absolute path.** There is no `PATH` search for `command[0]`.
- **A trial lasts 100 seconds at most** (`trial_timeout_secs`), unless the operator of the machine allows more, up to 600 (see
  "Trials of more than 100 seconds").
- **The program and everything it needs sit in one folder** (`rootfs`), which goes into the guest's memory. At the default
  of 256 MiB the folder may hold 96 MiB and 15,000 entries. More memory allows more, up to 1504 MiB and 180,000 entries at 3072
  MiB (see "The guest's memory", which also says how much memory is left for the program). We have run 256, 512, 1024 and 2048 MiB with files at
  their limits on one Intel Xeon machine (one run, three seeds each; see "How we measured").
- **A program that exits is the test.** See "Running your own program" for what counts as a failure.

## Setting up a machine

[packaging/dhyve/README.md](../packaging/dhyve/README.md) has the steps, in order, from the release files to a first run of an
example program with a planted race, in which some seeds may fail (who does each step, what it takes and how long).
[packaging/dhyve/THIRD-PARTY.md](../packaging/dhyve/THIRD-PARTY.md) gives the credit and licence of every file in the patch.
In short, on a bare-metal Intel machine running **FreeBSD 15.2-RELEASE**: apply our patch (`patches/dhyve-port.patch`) to the
release source, build the five files (`bhyve`, `bhyvectl`, `vmm.ko` and two libraries), install them as root, write the
settings file, load the module and hand `/dev/vmmctl` and `/var/run/bhyve` to one dedicated account, and take it all out again
with the remover. The patch is **our port of dhyve, a fork of FreeBSD's bhyve by Peter Graugaard and Nicholas Kristiansen; it is
not theirs**, and they have not reviewed it. See [the patch notes](../packaging/dhyve/patches/README.md).

- **Tried:** one Intel Xeon machine, FreeBSD 15.2-RELEASE. Short test runs as an account in `wheel` with `sudo` (used for the
  root steps only; the backend never calls it), and again as an account outside `wheel` with no `sudo`, with the root steps done
  from another login. One restart was done with the module loaded; after it the module was loaded again, `hairspring doctor`
  was ok, and the same failing seed and the same passing seed gave the same results as before. A later run followed the
  copy of the set-up page inside v0.1-RC3, with the public downloads, in its own folders on a machine that already had an earlier
  set-up. Steps 1 to 14 and the unload worked, and so did a second load, a repeat of the same failing seed after it and a second unload; the machine was then as before apart
  from the new account and folders the walk made. The restart step was not part of it, and the commands corrected since
  (steps 3, 7, 8, 13 and 14) haven't been run on FreeBSD in their new form. **Not tried:** the restart step of that walk, removal beyond a dry run, the page on a clean machine with the default
  folders, other Intel models, **AMD (not tried)**, and any FreeBSD release other than 15.2-RELEASE.
- **The guest kernel and initial RAM disk come from `guest/dhyve/get_guest_image.sh`**, which downloads two Ubuntu packages after
  you agree and builds the image on your machine (see "Getting the guest image on a FreeBSD machine" below). It needs the guest
  kit, which a release job builds and which also holds the example program. The kit is attached to releases
  from v0.1-RC3 on, and you can also build it with `guest/dhyve/build_kit.sh` (see
  [dhyve-internals.md](dhyve-internals.md)). The image changed after v0.1-RC3 (scheduler autogroups are now switched off in the
  guest), so seeds found with the v0.1-RC3 image do not carry over to a later one, and a kit from v0.1-RC3 is refused by a later
  script. The script has been run on one FreeBSD 15.2 machine, as an ordinary account, with its
  real downloads from Ubuntu's archive (the kit was given with `--kit`, and later downloaded from the v0.1-RC3 release), twice from new, and the image it built equalled the pinned hash. Short test runs with that image ran on
  the same machine. Nothing more has been tried. `HAIRSPRING_DHYVE_KERNEL` and `HAIRSPRING_DHYVE_INITRD` name the two files it makes.
- **A `hairspring` for FreeBSD** is attached to releases from v0.1-RC3 on. You can also build it yourself with the `dhyve`
  feature (see "Building it"). Ours were cross-built from another operating system against a FreeBSD sysroot;
  building on a FreeBSD machine itself has not been tried.

### Building it

```bash
cargo build -p hairspring-cli --features dhyve
```


## Checking a machine

```bash
. ~/hs/env.sh        # the settings file (see "Settings"); load it in every shell, before doctor and before test
hairspring doctor --backend dhyve
```

The settings file is the one `dhyve-write-env.sh` wrote; without it the check cannot find the two programs.

This reads a few facts about the machine and prints one line for each prerequisite, then says what is missing and how to
fix it. It reads files and asks `kldstat` and `sysctl` questions with a five second limit each. It never loads or
unloads a kernel module, never starts a virtual machine and never changes a setting.

- On a machine that is not FreeBSD on x86-64 it runs no command, prints that the machine is not supported, and exits 4.
- On FreeBSD on x86-64 it checks the CPU's virtualisation features, that a `vmm` kernel module is loaded and which version it is, that the two
  programs named by `HAIRSPRING_DHYVE_BHYVE` and `HAIRSPRING_DHYVE_BHYVECTL` exist (with their SHA-256), that no
  virtual machine from an earlier run is left, that this account may use `/dev/vmmctl` and `/var/run/bhyve` (see "Running without root"), and the `machdep.panic_on_nmi` setting.
- Exit 0 means the prerequisites it can read are met. It does not show that the backend works. With the module loaded and the
  device handed over, every prerequisite line says `ok` (the `module kind`, `space` and `nmi` lines are `note` lines) and the
  last line is `result: ok: prerequisites met; this backend is experimental and its results are unproven. No virtual machine was started, so this does not show that dhyve runs correctly here`.
  With the module not loaded it says `FAIL` on `module` and `access`, ends `CANNOT RUN the dhyve backend (experimental) on this machine:` and exits 4.

A build without the feature answers `unknown backend` for this name, as for any other name it does not have.


## What every run does

Each `hairspring test` command does one **prepare**: it boots the guest, stops it at its first stop and takes a checkpoint, and
it keeps nothing between commands unless you ask it to (see "Keeping the save for the next command"). Then each trial is one **restore** of that checkpoint with the trial's seed. How this works
inside is in [dhyve-internals.md](dhyve-internals.md); what matters to a user is this:

- **A fault of the host or the tooling is never a finding.** A trial that meets one (another run holds the host, a program or
  library does not match its pin, the VM did not start or did not report how its program ended, not enough free space, and
  so on) ends the run with an error. It is never counted as a finding.
- **One VM at a time on a host,** unless you ask for several seeds at once (see that section). A second run waits for the first, and
  is then told that another run holds the host.
- **The module is checked before every start.** The run is refused unless the loaded `vmm` module is the one seen at the
  prepare. Two versions of it can be used; see "The two versions of the VM module".
- **Limits.** Until a write rate has been measured on a host, the VM's log is bounded at 256 MiB and the serial log at 16 MiB,
  a trial is cut off after 100 seconds unless more is allowed and asked for (see "Trials of more than 100 seconds"), and at least
  2 GiB must be free under the state directory. With
  `checkpoint_at = "ready"` the VM's log may be larger until the program says `ready`: 256 MiB for every 150 seconds of
  `ready_timeout_secs`, and that much must be free as well.
- **The branch limit.** The default limit is 4,000,000,000 branches for every trial; `branch_limit` changes it (see "The guest's
  memory"). A trial that uses it all up ends by itself and is judged **inconclusive**, not an error and not a finding. For a small
  tree roughly 3.57 billion branches remain after the prepare, about 14 seconds of guest time. The boot and the unpack count as
  well, so a big tree leaves less. With files at the limit, the checkpoint was at 0.68, 1.03, 1.68 and 3.02 billion branches at 256, 512,
  1024 and 2048 MiB, which leaves about 3.3, 3.0, 2.3 and **0.98** billion of the default 4 billion for a seed (measured on one machine, once; see
  "How much of the branch limit the unpack uses" in "The guest's memory"). At 2048 MiB with full files a program has about a quarter of the
  default limit to work in. A user can put fewer files in the folder, which leaves more; `branch_limit` can go up to 4,294,967,296, which adds only
  about 0.29 billion.
  The limit counts conditional branches (the processor's retired-conditional-branch event), so a program that loops without one never
  uses its budget. An empty endless loop can compile to that, a single unconditional jump. Such a trial is stopped by the trial's time
  limit and reported as inconclusive, not as a finding.
- **Cleaning up.** If Hairspring returns, errors or panics, it ends the VM, its starting process and its control socket first.
  If Hairspring itself is killed (SIGKILL, a second Ctrl-C, or the machine loses power) nothing can clean up, and a VM may be
  left running: see "Running without root" for how to find and remove it.
- **No kernel module is loaded or unloaded by Hairspring.** An operator does that. The backend runs as an ordinary user and
  never uses `sudo`.

Of the capability flags `replay`, `confirm`, `strict_verify`, `multi_process` and `shared_start` are `true`; the others are `false`. Workers and
`hairspring gc` do not use this backend; other seeds can be run from a moment of a trial (see "Running other seeds from a chosen moment of a trial"). A sweep runs (`hairspring test --sweep`, below). A run is reached through
`hairspring test`. Runs on this backend are never used to back a claim.


## Running your own program

**The program is the test.** Exit status 0 means this seed found nothing. A non-zero exit, death by a signal, or a
`HAIRSPRING_VIOLATION:` line in its output is a **failure** for that seed. So make your
program check its own result and exit non-zero (or print a `HAIRSPRING_VIOLATION: <message>` line) when the bug shows. An
ordinary test binary that always exits 0 will show `PASSED` and tell you nothing. A trial that runs out of time is a hang,
which is reported as **inconclusive**, not as a failure.

A `process` target with `backend = "dhyve"` and a `rootfs` runs a Linux program of your own in the guest.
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
trial_timeout_secs = 30                   # at most 100, or what the machine's operator allows
memory_mib = 512                          # optional: the guest's memory, 256 (the default) to 3072 in steps of 64
branch_limit = 4000000000                 # optional: 1,000,000,000 to 4,294,967,296 (the default is 4,000,000,000)
```

**An example you can run.** The guest kit holds `lost-update`, a small static Linux x86-64 program with a planted race (two
threads each add one to a shared counter and some updates can be lost); `lost-update.c`, its source (also
`guest/dhyve/programs/lost_update.c`); and a ready `hairspring.toml` for it. It exits 0 when no update was lost and 1 when one
was, and prints `counter=<n> expected=<m>`. [packaging/dhyve/README.md](../packaging/dhyve/README.md) (step 13) shows how to set it up and run it.

`memory_mib` and `branch_limit` are for this backend only: they are refused on any other backend and any other kind, and a value
out of range is refused when the file is loaded. Leave them out and the target is as it was before they existed. See "The guest's
memory" below for what `memory_mib` changes and what it costs. **We have run
`memory_mib` at 256, 512, 1024 and 2048 on one real machine; for 3072 see "The guest's memory". We have not run any `branch_limit` other than the default.**

Every Hermit-only key is refused for such a target, and a message never repeats the value it refused: `parallelism`
above 1, `hermit_args`, scheduler options, `pass_env`, `hang_is_violation` and a `trial_timeout_secs` above 600. `rootfs`
is refused on any other backend and on any other kind. A default build (without the `dhyve` feature) still loads a file
that has such a target and runs its other targets; running the dhyve target says the backend is not available in that
build.

**What the run builds.** Before the prepare, the run reads the tree under `rootfs` and writes one archive (newc cpio, compressed
with gzip at a fixed level, with no time stamp) of it into `<state>/images/<stamp>.cpio`, appended to the base initial RAM disk,
which is left as it is. The guest's kernel unpacks both. The archive holds
`hs/argv`, `hs/env`, `hs/cwd`, `hs/tree` (the entry and byte totals the host counted) and the tree as `hs/root/...`; the tree is never merged into the guest's own `/`. The same
tree gives the same bytes, on any host: the compressor is part of Hairspring (a fixed version, no threads, and nothing in the
output that depends on the machine). Once the archive exists, its size and the files' size are checked together against
`memory_mib` (see "The guest's memory"), and an image that does not fit is removed before any VM starts. The image is removed
when the run ends, on every path, and an image left by an earlier run is refused and left alone. A run's bundle records the
SHA-256 of the base image, the kernel and the built image, and how the archive was compressed (`archive_encoding`).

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
`branch_limit`, `hairspring_build` and, with the newer version of the VM module only, `vmm_save_bytes` (see "The two versions of the VM module"). `hairspring_build` is what `hairspring --version` prints. Beside them, as information that is not in the
id: `cpu_model`, `os_release`, `host_core` and `checkpoint_branch_count`. Everything that shapes a run is in those parts or in the bundle: the
compressed archive is in `image_sha256` (and its encoding in `archive_encoding`), and the size the RAM disk has while the archive
is unpacked is in the kernel command line, so in `vm_args_sha256`.

The first twelve digits are also on the run's page in the web UI, under **Input id**, and in the run's events (see
[api.md](api.md#get-apirunsidevents)). They say the same as the line on standard error and no more.

**Seeds from an earlier build do not carry over.** Builds of Hairspring before the one that compresses the archive made it
uncompressed and left the size of the RAM disk to the kernel. The archive and the kernel command line are different now, so every
input id differs from one made by such a build, and a seed found with it may not repeat. Take the seeds again from a new sweep.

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
(four entries and 12 KiB when the tree has no `etc`). `hs/argv` and `hs/env` hold NUL-terminated strings and `hs/cwd` one absolute path with a closing NUL, 128 KiB at most between them. A target that sets `HAIRSPRING_SEED` or `HAIRSPRING_PROC` in its `env` is refused, because the launcher sets both itself. A relative `command[0]`, a tree over what `memory_mib` allows (96 MiB and 15,000 entries at the default), a name over 4,095 bytes, or a NUL in the command, an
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
guest can unpack, counted the way the guest counts them (they follow `memory_mib`, and the archive's own size counts too: see "The guest's memory"). Entries: every directory, regular file, symbolic link and every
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

**What is stored of a trial.** The run's store has, for every seed, its result, the exit code or the signal, and for the
trials below what the program printed and what its properties reported. Runs stored by an earlier version stay as they are.

- *Which trials keep their output:* every trial that did not pass, the first 32 of a run, and each seed that is a multiple of
  100, up to 64 MiB for a run. The Hermit backend has the same rule. A trial whose output was dropped because the run had used
  its 64 MiB says so: its row has `kept: "dropped_cap"`, shown as "dropped (size cap)", where a trial that was not chosen has `none`.
- *How much:* 64 KiB of standard output and 64 KiB of standard error, less when the two would not fit in a record of 128 KiB.
  A longer stream keeps its start and its end, with a line `[... N bytes omitted ...]` between them.
- *When some may be missing:* the guest itself had to drop output, the console was too long or a part of it could not be read back,
  a program wrote to the console itself (that line is not stored), or the trial did not end by its exit report: the VM
  died, or the time, the branches or the memory ran out. The last thing written may then never have reached the host. Each stream
  then ends with the line `[... some of this trial's output was lost, here or before ...]`, and the trial has
  `output_incomplete: true` in the API. In a Compose project a service whose log was longer than what is kept also has
  `output_cut_at_ns`, the time from which on only its violations and properties were kept, as far as they fitted, and the trial's page says so. Of the passing
  trials whose output would not be kept otherwise, the first five with such a cut keep theirs; the run's warning counts them all.
- *Work operations:* the number that the program reports through an SDK, up to 9223372036854775807.
- *Only what came after the save:* what a program with `checkpoint_at = "ready"` printed before it said `ready` is the same for
  every seed and is in no trial's output.
- *A target with no `rootfs`* has no separate streams: its whole console is stored as standard output.
- *Properties* (from an SDK) are in the trial's record, with their counts. They are **in no rate**: the run's page has no
  property table for this backend, and a passing trial is listed as excluded. The `hits:` line of a sweep counts seeds, not
  properties, and is as before.

The output is stored as the program wrote it. If your program prints a password, it is in the store.

**How a trial is judged.** The judge asks for exactly one unframed `HS_EXIT` line. A trial that ended at its time limit
is a hang whatever the console holds, so a program that writes `HS_EXIT 0 0` to the console itself (a root program can
open it through `/proc/1/fd/1`) and then hangs is not a pass. Two unframed exit lines, or any unframed line after the job
line that the guest does not write, make a clean exit inconclusive (a finding is still a finding). Denying the program
access to the console is not done: there are too many ways to reach it, so the judging is strict instead. A trial that uses its branch limit ends when the limit is reached, not at the trial's time limit (see "The branch limit" above). For a small tree roughly 3.57
billion branches remain after the prepare, about 14 seconds of guest time; a big tree leaves less (0.98 billion of the 4 billion at 2048 MiB with files at the limit; see "The guest's memory").

**What a run prints and what it does not do.** The default guest image has the random-number stream, the start timing and
seeded preemption (`both`). The image says which it has on a console line and the run prints the notice that matches. For
`both`: "Experimental. In this guest image the seed chooses the program's random numbers, its start timing and where its
threads are preempted, on one guest core. Trying many seeds can expose a bug but does not promise to, and a run that finds
nothing does not show that there is none." An image built with `--features 1a` (random numbers and start timing only) prints
"Experimental. Seeds do not directly choose thread switches on this backend. Trials differ only in HAIRSPRING_SEED, the
guest's random numbers and start timing."; one built with `--features 1b` (preemption only) prints a notice that says so and
that this has not been shown to work on the target machine. An image
built for a control run (`--launch-off`, see [dhyve-internals.md](dhyve-internals.md)) prints a `TEST IMAGE:` line instead of either notice and its failure bundles record `image_features` and `image_launch_off`. A program that reads the random-number instruction itself
(`RDRAND`) gets the same values in every trial. If the prepare's log says the CPU cannot trap that instruction, the run ends
with an error before any trial. A failure names its bundle and the command that replays it. The default wall budget is 60 seconds. It starts after the prepare, and it holds about 20 seeds at three seconds each, which is the time at the default memory: give
`--budget-secs` about three seconds for every seed you ask for, and more with a larger memory. A run that judged no trial, or only inconclusive
trials, is an error, never a pass. The host warnings for Hermit are not printed for a target of this backend. This is for
`hairspring test` on the FreeBSD host only; a mixed deployment (a server that dispatches runs to other machines) is not
covered.

**Trying many seeds.** Use a sweep: one prepare (about two minutes; the guest is booted, stopped and checkpointed once for each command), then one trial per seed (about three seconds each at the default memory), and
a finding does not end the run.

```
hairspring test myapp --sweep --seeds 1..21 --budget-secs 400
```

`--seeds A..B` runs the seeds A up to but not including B, in order, so `--seeds 7..8` runs seed 7 alone. `--sweep --seed A
--trials N` runs N seeds from A. The wall budget (`--budget-secs`, default 60 seconds) starts after the prepare and ends the sweep
between trials, so give it at least three seconds a seed at the default memory; a sweep it cuts short says how many seeds it ran, out of how many asked for, why it stopped and the seed to go on from (`coverage` in the JSON, one line in the text; the exit status is 3 when you named the range and nothing failed, 0 when you did not). A sweep in which no seed failed but one or more seeds were counted as `inconclusive`, `unusable` or `infra` (a hang, an out-of-memory kill, a branch limit, unusable output, a host error) gave no answer for those seeds: it is `INCONCLUSIVE` and exits 3, not `PASSED`. `--budget-secs` goes above 600 for this command on your own machine, to 86,400. The summary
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
  bundle written: .hairspring/bundles/lost-update-XXXXXXXX.hairspring  (replay with `hairspring replay .hairspring/bundles/lost-update-XXXXXXXX.hairspring`)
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
checkpoint when it ends: nothing is kept between commands unless `HAIRSPRING_DHYVE_KEEP_SAVES` is set, so running a failing
seed again (`--sweep --seeds 4..5`) starts from a fresh prepare. `--confirm` on a sweep is refused before the prepare starts, because a confirmation takes minutes for each finding here:
confirm afterwards, with `hairspring confirm`.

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

- Ctrl-C also ends the trial that is running, within seconds. That seed has no answer: it counts as inconclusive, and its row says
  why. The run is stored as cancelled with its trial rows, the bundles already written are named, and the exit code is the one the other
  backends use for an interrupted run.
- Three trials in a row that fail in the host (not in the program) end the sweep. The text output says so,
  `ended early: 3 trials in a row failed in the host; the last: ...`, and a sweep that had found something is still
  reported as failed (exit 1). A pass or any other verdict between them starts the count again. A sweep that ends this way
  prints counts and no summary line of its own; they cover the trials judged, not the seeds asked for.
- The wall budget ends it between trials, and the summary says how many seeds were run.
- A crash of Hairspring (a panic) keeps the trials and findings judged before it, and the run is stored as an error that
  says so, with their counts. Because a prepare takes
  minutes, a crashed dhyve sweep is not run again (the other backends run a crashed job again, up to three times).

*"The machine did not stop at the count it was told to; this trial gives no answer."* A seed with this error is run once more by itself, if
the run still has time; if it still gives no answer, the run says so and the seed counts neither as a pass nor as a failure (it is under `infra`).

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


## Checking a finding again

**Experimental, not covered by the support matrix, no results published.** Whatever a
confirmation says, runs on this backend back no claim.

```
hairspring replay BUNDLE
hairspring confirm RUN_ID [--control FIXED_TARGET] [--strict-verify] [--needed-faults]
```

`confirm` also takes a failure id or a bundle file. Both need the program's folder and the settings as they were: the bundle names them by
hash and holds neither the program nor the save.

| Check | What runs | It passes when |
|---|---|---|
| `same_seed_rerun` | the seed 3 times (`--reruns`, 1 to 10) from one save: the finding's own if it was kept (`save: recorded`), else a new one (`save: fresh`) | the recorded failure comes each time: the same kind, text and exit status |
| `bundle_replay`, and `hairspring replay` | a prepare from the beginning, then the seed once | the recorded failure comes again |
| `fixed_control` | the target named with `--control`, from a prepare of its own, the seed as often as the reruns | it does not fail. This says only "does not fail at this seed": another program goes another way at a seed |
| `strict_verify` | no more runs: the ends of the first two checks are compared with each other and with the bundle | the registers, the memory, the number of branches and the output are all equal. The devices' state is noted, not judged |
| `needed_faults` (`--needed-faults`) | only for a Compose project with faults: the seed with fewer and fewer of its faults | there is a whole answer. It does not change the finding. See "Which faults does it need?" in [experimental-compose.md](experimental-compose.md#faults-between-the-services) |

The control must have the target's environment variables, memory, branch limit, save point and `branch_points`, and for a Compose project the same `checks`; else it is not run. The same program under
another name, or with only another `cwd`, is no control and is not run either; a fixed program may have another `cwd`. If only `cwd` decides which
build runs, name the build by its full path in `command`. A control saved at `ready` that never took its seed is inconclusive. With
`HAIRSPRING_DHYVE_STAMP` set, `--control` is refused, because only one start can be made.

**Time.** A prepare takes minutes, so the whole confirmation gets 1,800 seconds here, and at most 7,200 (`--wall-secs`). What does not fit
is `skipped`. Ctrl-C ends a prepare or the run of a seed within seconds, and a run that was ended so is not counted. The VM is ended first,
and the files of a save that was being written are removed.

**When something is not as recorded.**

- *The program, its command or environment, the guest image or kernel, the memory, the branch limit or the save point:* refused before
  any VM starts, and the message names what changed. This would be another program. For a fixed build use `--control`.
- *The build of Hairspring, the VM programs, the library, the kernel module or its version, the CPU model or the FreeBSD release:* refused, unless you
  give `--allow-environment-change`. A failure then still counts; a seed that does not fail shows nothing.
- *Nothing, but the new start is not the recorded one* (`prepare: differs`; the memory of the two saves is compared): if the seed fails the
  same way, the check passes and says so, and `strict_verify` fails. If it does not fail, the result is inconclusive: "The new start is
  not the recorded one, so this seed is another run. This does not show that the finding was wrong or is fixed."

- *The seed fails, but with another kind, text or exit status:* this is neither the finding nor a fix. The result is inconclusive, names what
  differs (`other_failure`) and exits with 3. That holds for a confirmation too, even when other runs of the seed did not fail.
  A finished confirmation that saw this takes a `not_reproducible` finding back to `candidate`, because the seed still fails. It does not
  lower a stronger finding.
- *The bundle does not hold the hash of its save* (`prepare: not known`): a seed that does not fail shows nothing, and `strict_verify` is inconclusive.

A seed that does not fail from the recorded start on the recorded host is a real miss: `not_reproducible`. A trial that gives no answer (a
hang, a host error) shows nothing.

**A machine that did not stop at the count it was told to.** As in a sweep, such a run of the seed is made once more, and only the second counts.
A replay says so in a warning, and a confirmation in the check's record: `second_go` says why, and `second_goes` how many of its runs had one.
Both starts have the same branch limit, and the time of both counts in the time of the confirmation. If the second ends in the same way, the
run gives no answer. There is no second one when that time is used up, after Ctrl-C, or with `HAIRSPRING_DHYVE_STAMP` set. Without an answer you can simply run the
command again; an earlier finding stays as it was.

The bundle gives the CPU model and the release, not which machine it was.

**What the bundle holds for this,** since the version that can replay: `failure_kind`, `failure_sha256` (of the failure's text), `exit_code` or
`signal`, `final_regs`, `final_mem`, `final_devices`, `final_branches`, `output_sha256`, `prepare_seed` and `trial_timeout_secs`. They are not part of
the input id. A bundle of an earlier version can be replayed too. Its build differs, so it needs `--allow-environment-change`; any failure of
the seed counts, the reruns are compared with the first of them, and the answer says that the bundle does not hold how the failure ended. A
bundle that has only some of these fields is damaged and is refused.

## Save the program once it is ready

**What has been tried.** One small Java web server, written for this test, on one Intel Xeon machine. The server has a planted bug: two
requests at the same moment can be given different prices for the same item.

- A sweep of 30 seeds found the bug with 11 of them. Two more sweeps, each starting the server and saving it again, found it with the same 11.
- A corrected copy of the server passed all 10 seeds it was given.
- One trial in another run was wrongly counted as a host error. The cause is fixed, but the timing that led to it comes by chance and
  has not been seen again on the machine since the fix.

The bug was put there to be found, so this does not show that a sweep would find a rare one. It says nothing about larger servers or
other programs.

**When to use it.** Normally the machine is saved before your program starts, so every seed starts the program from its first
line. That is wasteful for a program that takes a long time to get ready (it starts a server, loads data, warms a cache), and
wrong for one whose start-up must happen once. With `checkpoint_at = "ready"` the program starts first, says when it is ready,
and the machine is saved at that moment. Every seed then carries on from that point.

```toml
[target.myserver]
kind = "process"
backend = "dhyve"
command = ["/bin/sh", "/run-test.sh"]
rootfs = "/srv/myserver-root"
checkpoint_at = "ready"        # "start" is the default and is what every target did before
ready_timeout_secs = 900       # optional: 1 to 3600, the default is 900; only with "ready"
```

Both keys are for this backend only, and refused on any other backend or kind. `ready_timeout_secs` without
`checkpoint_at = "ready"` is refused when the file is loaded, because it has nothing to time. The time is for the whole start,
from power-on to the save. `branch_limit` is then counted from the save, so a long start does not use up the budget of the trials.

**The three lines a program needs.** The guest makes two named pipes in the program's own `/dev`. In a shell:

```sh
echo ready > /dev/hs/ready        # 1. say it is ready: the machine is saved here
read seed < /dev/hs/seed          # 2. read the seed (this waits for a trial to start), 3. then use it
```

In C, the same three steps are `write(fd, "ready\n", 6)` on `/dev/hs/ready`, a `read` from `/dev/hs/seed`, and `strtoull` on what
it gives. A small server that does exactly this, with two server threads that add to a counter without a lock (a planted race that some seeds hit and some do not), is
`guest/dhyve/programs/ready_server.c`. Build it as a static x86-64 Linux program, for example with
`x86_64-linux-musl-gcc -static -O2 -pthread -o ready-server ready_server.c`, and put it in your `rootfs`.

What the program must do:

- Write the line `ready` (with its new line) once, when it can take its work. Anything else, or a second `ready`, is an error.
- Read `/dev/hs/seed` only after it has said `ready`. The seed does not exist before the machine is saved, and a program that
  opens the pipe earlier is refused.
- Keep the seed once it has it: it is given once. Use it for whatever should differ from seed to seed (random numbers, delays,
  which requests to send). In this mode `HAIRSPRING_SEED` is not in the environment, because the program starts before any seed.
- Keep running after it says `ready`. A program that has ended by then leaves nothing to save, and is an error.

**A server you cannot change.** Write a short shell script that starts it, waits until it is listening, says `ready`, reads the seed
and then runs the client that does the testing. It needs a shell and the tools it uses (here `grep`, `sleep` and `kill`) in your
`rootfs`, for example a static BusyBox. The exit status of the script is the exit status of its last command, which is the test's.

The wait looks at the guest's own list of open TCP ports, `/proc/net/tcp`, for one in the listening state on the port of the
server (9000 is 2328 in hexadecimal, the form that file uses). That needs no `nc` or other tool, which a small image often does
not have. If the server ends before it listens, the script says so and stops, so that the run reports the end of the server at
once and does not wait for ever.

```sh
#!/bin/sh
/usr/local/bin/myserver --port 9000 &          # starts once, before the save
server=$!
port=$(printf ':%04X' 9000)
until grep -qs "$port .* 0A " /proc/net/tcp /proc/net/tcp6; do
    kill -0 "$server" 2>/dev/null || { echo "the server ended"; exit 1; }
    sleep 0.1
done
echo ready > /dev/hs/ready                     # the machine is saved here
read seed < /dev/hs/seed                       # each trial starts from here, with its own seed
/usr/local/bin/myclient --port 9000 --seed "$seed"
```

A port that is listening does not always mean a server that is ready: it may still be loading data or opening its files. Where
the image has a client, a request of the server's own that has to be answered (a health check, a first query) is the better
test, in place of the `until` loop. The script was run in QEMU with two small stand-ins for `myserver` and `myclient`, and on
the machine a program made connections over loopback (127.0.0.1) after a restore; the script itself has not been run on the
machine.

**What is the same in every seed.** Everything that happened before `ready`: the server's memory, the files it wrote, its
connections, the time it started, and the random numbers it drew (they come from a fixed stream until the save, so every seed
sees the same ones). Only what happens after the seed is read can differ. What the program printed before `ready` is on the
console before the save and is not part of any trial: a failure is judged on what a trial itself printed and how it ended.

**A warning for a program that never reads the seed.** If the program says `ready` and never opens `/dev/hs/seed`, it never picks
up its seed, so its own choices (its input, its test case) are the same in every trial. The seed still steers the guest's random
numbers and which thread runs after the restore, so the trials are not identical, but a pass says little. The run counts the trials
that ended with an exit report, and says, beside the result:

```
warning: In 3 of 3 trials the program never picked up its seed, so its own choices (input, test case) were the same in every one
of them. The seed still steers the guest's random numbers and thread switching, but a pass from these trials says little. The
program must open and read /dev/hs/seed after it has said `ready`.
```

A finding stays a finding when the warning is there: the warning stands beside it, and is in the JSON as `warnings`. A trial that
ended without an exit report (it ran out of time, work or memory) is not counted either way. The check says only that a process
had `/dev/hs/seed` open when the seed was offered, not that it used the number, and a program that runs as root can write the line
itself, so it is a hint and not proof.

**When the start goes wrong.** Each of these is an error of the run with no trial run, never a finding, and each says what
happened, what to do, and the end of the program's own output (unless there is too much of it to read back):

- the program ended before it said `ready`, or at the moment it said it;
- the guest ran out of memory before `ready` (raise `memory_mib`);
- it wrote something other than `ready`, or `ready` twice, or opened the seed pipe too early;
- it never said `ready` within `ready_timeout_secs` (the message names the key; raise it, at most 3600, if the program is only slow);
- it had not said `ready` when the virtual machine's own log was full. That log grows while a program only waits, and faster while it
  prints. Its limit grows with `ready_timeout_secs` (256 MiB for every 150 seconds, so 1.5 GiB for the default 900), which is
  about twice what a waiting program wrote on the one machine we measured. So this error most likely means that the program printed
  too much: make it print less, or say `ready` sooner;
- it had printed 16 MiB to the console before it said `ready`. This limit does not grow with the time.

While the program starts the run says on standard error (never in a `--format json` result on standard output) ``waiting for the program to say `ready`: 35 s so far, up to 900 s`` when the wait begins and then every 30 seconds, so a
start of minutes is not silent. The run's page in the web UI shows the same under **Now**, about every five seconds. Before that, and
in a run without this mode, **Now** says that the image is being built and then that the virtual machine is being got ready; that last
step has no count of its own, so the line stays the same until it is over. A guest image built before this mode existed would ignore it and start the program from the
beginning in every trial, so the run refuses such an image before any VM starts, and tells you to fetch the current guest kit
(`get_guest_image.sh`) or to use `checkpoint_at = "start"`. A seed from a run in this mode repeats only in this mode: the id of
the input has a part for it (`checkpoint_at`), the finding's bundle records `checkpoint_at = "ready"`, and a bundle with no such
field is one from the start.

**Limits.**

- One save, one point. Whatever the start left behind is in every trial, so a bug that needs the start itself to go a certain way
  cannot be found this way: use the default for that.
- Any process of the program may write `ready` or read the seed, not one named process. If two processes open the seed pipe at
  once, one gets the seed and the other can wait for ever.
- A replay makes a new save, and so does running a seed again with `--sweep --seeds N..N+1`. If the start-up went differently the new
  save is not the recorded one: a replay says so, and a seed that then does not fail does not cancel the finding.
- The earlier seeds of a program do not carry over to this mode, and the guest image changed with it (see the change log).

## Running other seeds from a chosen moment of a trial

**Experimental, not covered by the support matrix, no results published.** Off unless the target asks for it. Tried with
stand-in VM programs, and the guest's part in QEMU; not yet shown on a real machine.

A finished trial can be a starting point. `hairspring branch` runs the trial again up to a moment you choose, saves the machine
there, and runs other seeds from that save. That is useful when a trial gets to a rare state that few seeds reach.

```toml
[target.app]
kind = "process"
backend = "dhyve"
rootfs = "rootfs"
command = ["/usr/local/bin/app"]
branch_points = true
```

```sh
hairspring test app --sweep --trials 20                                   # the first run, as always
hairspring branch run_0123456789abcdef --trial 7 --list-lines             # the trial's output lines, each with its count
hairspring branch run_0123456789abcdef --trial 7 --after-line "job 40 done" --seeds 10
hairspring branch run_0123456789abcdef --trial 7 --at 2500000000 --seeds 10
```

`hairspring targets` says under each target of this backend whether starting from a moment is on, and for a Compose project also which faults are.

**The point.** It is an exact number of branches the guest's processor has executed since the save that the trial started from.
You can give the number (`--at`), or name an output line of the trial (`--after-line TEXT`, with `--occurrence N` when more than
one line holds the text): the point is then right after that line, and the number is worked out while the trial is repeated.
A trial that ended before the point is refused.

**What is checked.** Before any new seed runs, the trial is run three times: to its end; up to the
point, where the machine is saved; and from that save to its end with the same seed. The first must have the stored trial's result, output,
branch count at the end, registers and memory. For that, a run of such a target stores with each trial its branch count and hashes of the
rest; a trial without them (its time ran out, or it printed more than is read) cannot be branched from. The last two together must give the
same output to the byte, the same branch count, the same registers and the same memory as the first. If anything differs, the command says
what, and nothing is run from the point. The state of the devices is compared too: when only that differs, the seeds run and the run carries a
warning. The input id must be that of the first run too, and the save must be at the same branch count: another program, image, module,
processor or core is refused. So a branch costs about three trials, and a prepare when no save is kept, before its first seed.

**What a new seed changes.** About every 10 ms of guest time the guest's launcher looks at a number the host gave the machine
(the fw_cfg file `opt/hs/look`, only for these targets). When it is not the number the save was made with, it reads the seed again,
starts its random stream from it, stirs the kernel's random generator with it and plans the next thread switches from it. It
says so with the line `HS_BRANCH <seed>`; a trial without that line, or with another seed in it, does not count. A seed the program has already read
(from `HAIRSPRING_SEED` or `/dev/hs/seed`) does not change, nor do the choices the program makes from it. In ready mode, a program that
has not read `/dev/hs/seed` yet gets the new seed. A program that wants to follow a branch reads `/run/hairspring/seed` again each time it chooses: the
file holds the seed now in use and a newline (`0` in ready mode until a trial starts), is read-only, and is there only for these targets. A program that ends within about 10 ms of guest time after the point ends before the launcher
looks, so those seeds are errors.

**What is stored.** A branch is a run of its own, a sweep whose trials start at the point. The run it starts from does not change. A
branch's trial can be branched from again, once: two levels at most. One command runs at most 1000 seeds, and a run
with all its branches has at most 1000 branch runs. The seeds of a branch run one
at a time, whatever `HAIRSPRING_DHYVE_SEEDS_AT_ONCE` says. `hairspring gc` removes a run and its branches together or not at all.

**A finding of a branch** can be replayed and confirmed like any other. Its bundle records the way to its start: `branch_of`, the trial it
went on from; `branch_steps`, the seed and the count of each stop; `branch_way`, each stop as it was asked for and what its trial had stored;
`branch_devices`, whether the devices were in the same state (`same` or `differ`);
and for a Compose project with faults the faults of every seed. `hairspring replay` and `hairspring confirm` make the machine ready, go that
way again with all the checks above, and run the seed from there. If a trial on the way is not the recorded one, or the way leads to another moment, the
seed is not run and the result is inconclusive (exit code 3), never "fixed". The way is gone once for each start, so a replay costs about three trials more
for each stop, and a confirmation that many for each start it makes: give a long one more time with `--wall-secs`.
When only the devices' state differed on the way, in this check or for the finding itself, the seed runs and the result says so; a seed that then
does not fail is inconclusive. A control that then does not fail still passes; its result names the difference. A replay has no time limit of its own.
The control of `--control` goes its own way: it runs the same seeds to its own output line with the same text, or to the same count when the moment was named by its count. At
the same count another program is at another moment of its work, so a clean result says less, and the result says so. What the control's trials on the way give is not compared
with what the target's gave. A control that never gets to the moment is inconclusive.
A bundle of an older version has no `branch_way`. It is refused before anything runs; run the branch again and use the bundle of the new finding.

**Stopping it.** Before the first new seed, a cancel (or Ctrl-C) ends the step of the check that is going on, within seconds. The
wall limit (`--budget-secs`) does not cover those steps: it starts with the first new seed. A
cancelled branch stores no record of the check, so it cannot be branched from again.

**Disk.** The save at the point is about as big as the guest's memory. It is removed when the command ends, so a second branch from the
same point repeats the trial again. If Hairspring itself is killed (`kill -9`, or the machine goes down), the save stays, up to 3 GiB, in
the state folder as `ckpt-s1/<stamp>` or `ckpt-s2/<stamp>`, beside the ordinary `ckpt/<stamp>`, and nothing removes it later: delete those folders by
hand when no run is going on.

**What it needs.**

- A guest image whose launcher takes a new seed: build it with `guest/dhyve/build_image.sh --branch-points`. The guest kit does not have it,
  and a run of such a target with another image is refused before a VM starts.
- The newer version of the VM module (see "The two versions of the VM module"). It is not released yet. Without it the command is refused: it makes the machine
  ready, stops with "this machine's VM module is not one this version can use to save at a chosen moment", and runs no seed. `--list-lines`
  and ordinary runs do not need it.
- A single program with a `rootfs`, or a Compose project; see "Other seeds from a moment of a trial" in [experimental-compose.md](experimental-compose.md).
- The first run must have been made with `branch_points = true`. The setting is part of the input, so the target gets a new input id and
  its earlier seeds do not carry over. A target without the setting keeps its image, its id and its results.

Over HTTP: `GET` and `POST /api/runs/{id}/points`; see [api.md](api.md).

## Running a command, or reading a file, at a chosen moment of a trial

**Experimental, not covered by the support matrix, no results published.** Off unless `HAIRSPRING_ALLOW_EXEC=1` is in the environment of the
command. Tried with stand-in VM programs, and the guest's part in QEMU. Not tried on a real machine: in particular, that a restored machine
sees the added file `opt/hs/ask` there is only read from the VM program's source.

To look at what a program had in its files or its database at a moment of a finished trial, run one command there, or read one file out:

```sh
export HAIRSPRING_ALLOW_EXEC=1
hairspring exec run_0123456789abcdef --trial 7 --after-line "job 40 done" -- /usr/local/bin/app-admin list-jobs
hairspring copy run_0123456789abcdef --trial 7 --at 2500000000 /var/lib/app/state.json state.json
```

**What it is.** An experiment, and marked as one. The trial is repeated, stopped and checked exactly as for `hairspring branch` (see above, with
the same needs and the same refusals); then one more machine goes on from the point, with the trial's own seed, does the one thing and ends.
It is no run, no trial and no finding, it counts in no rate, and the run it starts from does not change. The save at the point is removed when the
command ends, so each use repeats the trial again.

**The command** runs in the program's file system, with its working folder and its environment, as root, beside the running program.
It goes through no shell: for one, name it (`-- /bin/sh -c "..."`), and it must be in the target's `rootfs`. A name
without a slash is looked for in the program's `PATH`. It gets `--time-ms` of guest time (5000; at most 10000) and `--output-kib` of output (64; at most 256):
what is over that is dropped, and the answer says so. When it ends, or its time is up, everything in the machine is ended.
The machine that does it runs for 100 seconds of real time at most, also where the trials of the target may take longer. There is no limit of its own on processes or
memory. Its lines are shown after `out |` and `err |`, and a character that could change the terminal is shown as `?`. Its exit code is
printed; the exit code of `hairspring exec` is 0 when there was an answer and 2 on an error, so that a script cannot take an experiment for a finding.

**A file** must be a regular file of at most 1 MiB. The program is stopped while it is read. A link, a folder or a device is refused; links earlier in the path are followed inside
the program's file system. On this side only the file you name is written, with mode 0600; one that exists is refused unless you give
`--overwrite`, and a link is never followed. The SHA-256 that is printed is worked out on this side.

**What to trust.** The program and the command are root in the guest and could forge the answer. Take it as what the guest said.

**The log.** Each use is written to `exec.log` in the folder of the local results database (`.hairspring/` by default, also when the results are in PostgreSQL),
mode 0600: a line before it starts, with the whole command, and a line when it has ended, without the output (for a file, `written` says whether it was saved on this side). When the first line cannot be written, nothing
is run. A command line can hold a password: it is in this file as you typed it. Nothing removes the file, `hairspring gc` neither.

**On a server.** `hairspring serve --allow-exec` lets callers with the `admin` role do the same over HTTP; see [api.md](api.md#apirunsidexperiments).
`HAIRSPRING_ALLOW_EXEC` does not turn it on. It needs tokens and workers of the server's own (`--workers` above 0): the work is done on the server's machine and
is refused for a trial that a remote worker ran. There the record is in the results database, in a table of its own that no list, rate or report reads
and that is made by the first use. It holds the whole command and the caller's label, and not the output. `hairspring gc` does not remove it.

**Beside other work.** An experiment needs the machine for itself, as a run does. A server does not start one while a dhyve run of its own workers is going or
any dhyve run waits in the queue of its results database (also one for another server on the same database), and lets such a run wait while an experiment goes. It knows nothing of other processes: `hairspring exec` or `copy` beside a server or a
local run, and a replay or a confirmation on the server, share the machine's lock with them. Whichever waits too long for the lock ends with an error; a sweep
then ends early and says so. Use them when nothing else runs on the machine.

**In a Compose project** both need `--service NAME`; see "A command or a file at a moment of a trial" in [experimental-compose.md](experimental-compose.md).
For a single program `--service` is refused.

**Not there:** an MCP tool, and a way to put a file in.

It needs a guest image made with this version's `guest/dhyve/build_image.sh --branch-points`, for the run the trial belongs to as well. An older one is
refused before a VM starts.

## Getting the guest image on a FreeBSD machine

`guest/dhyve/get_guest_image.sh --out NEWDIR [--kit KITDIR] [--yes] [--from DIR]` makes the guest's kernel and initial RAM disk
on your machine. It is a POSIX `sh` script that needs only FreeBSD base tools and no root, package or compiler. It lists the
files it will download (the Ubuntu `linux-image-6.17.0-42-generic` and `busybox-static` packages, both GPL-2.0, and the guest
kit, with sizes and where they come from) and asks first. `--yes` skips the question; `--from DIR` uses `.deb` files already in
DIR; `--kit KITDIR` uses a guest kit you have already unpacked. `--out` must be a real folder of yours with mode 0700, not a
link. Each download is checked for size and SHA-256 before it is opened, and the finished image is checked against a pinned
hash. Exit status: 0 done, 1 declined, 2 refused before anything was done, 3 a check failed, 4 a download failed, 5 a write
failed (for example a full disk). `fetch(1)` follows redirects (the files come through `launchpad.net` and
`launchpadlibrarian.net`) and cannot refuse a redirect to plain HTTP, so the SHA-256 check is what protects the content; the
script says so before it downloads. The details (the checks it makes, the kit's build, the pinned sizes) are in
[dhyve-internals.md](dhyve-internals.md).

The image holds the guest's own programs, so a **seed taken with one image does not carry over to another**: see "A seed
repeats only with the same input".


## The guest's memory

`memory_mib` sets the guest's memory: 256 (the default) to 3072, in steps of 64. On one FreeBSD machine at 3072 MiB, with a PostgreSQL test program: 5 seeds, each run twice from one save, gave
the same output, registers and memory, in each of three separate prepares. `hairspring test` judged all 10 seeds it was given. Not
tried on any other machine.

The guest has no disk. Everything the program
has sits in that one memory, and it is shared. The program's files, the program's own memory (its heap and its stacks),
`/dev/shm` and everything the program writes all come out of the same memory. A program that writes a lot has less left for its
heap, and the other way round.

### How big the files may be

Three things limit the folder you give as `rootfs`. Hairspring checks all three before it starts a VM. When the files are too
many or too big, the message gives a `memory_mib` that they need at least, or says that no value up to 3072 would do. The
archive can be made only when the files are accepted; if archive and files together are then too big, the message names the
smallest `memory_mib` that would do.

1. **The files may take half of the memory above 64 MiB.** That is `(memory_mib - 64) / 2`, counted in whole pages. We keep the
   other half so that the program has room to run and to write after the files are unpacked.
2. **There may be 15,000 entries for every 256 MiB.** An entry is a file, a folder or a link.
3. **The files and their archive have to fit in memory together while the guest unpacks them.** The archive is compressed (gzip, a
   fixed level, the same bytes for the same folder on every host), and the guest's kernel unpacks it into a RAM disk while the
   archive is still in memory. So at that moment the guest holds the files, the archive, and some memory of its own for the
   kernel and the launcher. We call that last part the reserve: `88 MiB + memory_mib / 20`, and 3 KiB for every entry (each file, folder
   or link costs the kernel an inode and a name while it unpacks, and a name can be 255 characters long). We fitted it to what the real guest
   kernel did under QEMU (see "How we measured" below). The folders of ordinary software that we tried packed to a quarter of their
   size or less, and with few entries the first rule is the one you meet; with very many entries the third can come first. Files that are already compressed (video, archives, packed data) do not pack, and then
   the third rule is the one you meet.

| `memory_mib` | most bytes in the files | most entries | most bytes if the files do not pack at all | most bytes if they do not pack, with the most entries and the longest names |
|---|---|---|---|---|
| 256 (default) | 96 MiB | 15,000 | 77 MiB | about 55 MiB |
| 512 | 224 MiB | 30,000 | 199 MiB | about 155 MiB |
| 1024 | 480 MiB | 60,000 | 442 MiB | about 354 MiB |
| 2048 | 992 MiB | 120,000 | 928 MiB | about 752 MiB |
| 3072 | 1504 MiB | 180,000 | 1415 MiB | about 1151 MiB |

The fourth column is the most the rule lets through when the archive is as big as the files, which is the worst case for the
files themselves; the fifth adds the most entries, each with a 255-character name, which is the worst case for the kernel's own
records. Real folders come in between. The limits for the bytes follow your folder's real archive, which Hairspring makes before it starts
anything, so you do not need to guess its ratio.

**The reason we gave before was not quite right.** We said that the peak is twice the files plus 64 MiB. It is true that the
files and the archive are in memory together, but the limit you meet first is the size of the RAM disk that the kernel unpacks
into. The kernel makes it half of the memory that the archive is not holding, and our own 60% came only after the unpack. A study before
this change booted a tree without the option at 512 MiB, and the unpack stopped with a write error when the files reached 141 MiB, far
short of the memory. Now the kernel is told to let the RAM disk take all the memory that is free while it
unpacks, so that the memory is the only limit, and the guest sets its own size afterwards, as before.

### How much is left for the program

Once the files are unpacked, the guest sets the root RAM disk to 60% of the memory it sees, and the rest of the memory is for
everything else. With the files at the limit the guest has this much left. We measured it under QEMU, with the real guest
kernel (and on the machine at 256 MiB, see "How we measured"), by writing 1 MiB files into `/tmp` until the disk was full, and by reading the memory the kernel reported as available
(the two overlap: a file you write takes memory that the heap could have had).

| `memory_mib` | files at the limit | space left to write in the root | memory the kernel reports as available |
|---|---|---|---|
| 256 | 96 MiB | 25 MiB | about 73 MiB |
| 512 | 224 MiB | 48 MiB | about 192 MiB |
| 1024 | 480 MiB | 94 MiB | about 370 MiB |
| 2048 | 992 MiB | 185 MiB | about 857 MiB |

A run says this at its start (a line beginning `dhyve room:`), worked out from the size of your files with the same estimate
(`write_room_bytes` in the source, which agrees with the four measurements above to within 2 MiB). When less than 64 MiB is left,
it names the next `memory_mib` that leaves more. The refusal of a folder that does not fit says how much room the memory it
suggests would leave. A program that fills the room and then exits with a failure counts as a finding, so this line is worth reading
before you look for a bug.

That is less room than a smaller folder would leave, and at 256 MiB it is not much: a program that writes more than 25 MiB, or
needs more than about 73 MiB of heap, will run out. If your program needs room, give it more memory than the folder alone asks
for. The total memory that the kernel reported under QEMU was the same as on the real machine at all four sizes (205, 457, 960 and
1,966 MiB), but the kernel's own use may differ a little, so read these as about right and not exact. A folder that is smaller than its limit leaves more room: every MiB
fewer in the files is a MiB more to write, and about a MiB more for the heap.

### What can go wrong when memory runs out

- **A full disk can look like a bug in your program.** When the root RAM disk or `/dev/shm` is full, a write fails and the
  program sees "no space left on device". A program that does not expect this may crash or report a corrupt result, and
  Hairspring judges that like any other failure: a finding. The program is not necessarily wrong. It is worth reading the output
  of the first failing trial before you look for a bug. `/dev/shm` is limited to a quarter of the memory.
- **A program that uses more memory than the guest has is ended by the guest's kernel.** The run reports `HS_OOM`, which is
  inconclusive. It is never a pass and never a finding.
- **`fsync` does nothing.** The root is a RAM disk: there is no disk for `fsync` to flush to, and everything the program writes
  is gone at the end of a seed. This backend cannot find bugs that need a sudden power cut, such as data that was written but not
  yet flushed when the power went. We do not have a way to test that today.
- **The guest has one core.** Threads take turns on it and never run at the same moment. A bug that needs two cores running at
  the same moment cannot be found here. A bug where a thread is stopped at a bad point and another gets in can be, and the seeds
  change where that happens.

### What fits

The rule for the memory is `2 x files + 64 MiB`, rounded up to a multiple of 64. It holds for folders with few entries, and each entry
costs 3 KiB more: at 256 MiB, 96 MiB of files in 15,000 entries leave about 15 MiB for the archive. It also needs the files to pack to less than about two
thirds of their size. The two folders of ordinary software that we measured packed to a quarter (79 MiB of a language runtime
to 19 MiB) and to a sixth (696 MiB of tools and firmware to 108 MiB), so the packing part holds for folders like these. Here are some examples.

| What | Files (estimate) | Smallest `memory_mib` |
|---|---|---|
| A static Go, Rust or C program with test data, or a small embedded database | tens of MiB | 256 |
| A Java runtime cut down to the modules the program uses | about 50 MiB | 256 |
| A slim image of a scripting language | about 120 MiB | 320 |
| A web-server runtime image on a small Linux distribution | about 170 MiB | 448 |
| A database server image on a small Linux distribution | about 300 MiB | 704 |
| The same kind of image on a large distribution | 400 to 450 MiB | 896 to 1024 |
| The most the host takes | 1504 MiB | 3072 |

The sizes in the middle column are our estimates from what such images usually weigh. We did not build or boot these images.
Measure your own folder: Hairspring counts it before it starts anything and names the `memory_mib` it needs.

What does not fit at all, at any `memory_mib`:

- A folder over 1504 MiB, or over 180,000 entries. Full language-development images, full Java development kits and large
  database servers are usually over that.
- Test data of more than about half a gigabyte, or a sort or a compaction that needs more room than the memory has.
- Anything that must survive from one seed to the next. Each seed starts again from the same memory.
- Anything that needs the network or a second machine. There is only loopback, and all processes share one kernel.
- Bugs that need a sudden power cut or two cores running at once (see above).

A larger memory does not raise the work limit, which is the branch limit (4,000,000,000 by default, 4,294,967,296 at most).

#### How much of the branch limit the unpack uses

The guest boots and unpacks the files before the program starts, and the branches that takes count against the limit. We measured them
on one Intel Xeon machine, in one run, with real software files at each limit and the default limit of 4 billion branches
(the checkpoint count is the same in all three prepares at each size):

| `memory_mib` | Files | Prepare | Seconds for one seed | Branches used at the checkpoint | Left of 4 billion for a seed |
|---|---|---|---|---|---|
| 256 | 96 MiB | 144 to 145 s | 1.4 to 1.7 | 0.68 billion | about 3.3 billion |
| 512 | 224 MiB | 149 to 151 s | 2.2 to 2.6 | 1.03 billion | about 3.0 billion |
| 1024 | 480 MiB | 157 to 160 s | 4.1 to 4.6 | 1.68 billion | about 2.3 billion |
| 2048 | 992 MiB | 186 to 192 s | 7.6 to 8.6 | 3.02 billion | about **0.98 billion** |

So at 2048 MiB with full files only about a quarter of the default limit is left for a seed. A program that does a lot of work
after a big unpack can reach the branch limit, or the time limit of a trial, before it reaches the memory. Two things help: put fewer
files in the folder, or raise `branch_limit`, which can go up to 4,294,967,296 and so adds only about 0.29 billion. Hairspring does not
refuse a folder for this, but it says so at the start of a run (a line beginning `dhyve branches:`) when less than an eighth of the
limit is likely to be left.

**Above about 1200 MiB of files, use `checkpoint_at = "ready"`.** By the same line (0.44 billion branches and 2.6 million for each MiB of
files, an estimate beyond 992 MiB, and from files of ordinary software; files that do not pack may cost a different number), a folder of 1504 MiB uses about 4.35 billion branches before the program starts. That is more
than the default, and more than the most that `branch_limit` can be. With `checkpoint_at = "ready"` the limit counts from
the save, so the unpack uses none of it.

### How we measured

The limits and the reserve were fitted with the real guest kernel under QEMU (`guest/dhyve/tests/qemu_e2e.py`, with
`HS_E2E_AT_LIMIT=1`). QEMU shows that the guest unpacks the files and runs the program; it shows nothing about whether a seed repeats.
With v0.1-RC3 the limits are 48, 112, 240 and 496 MiB at 256, 512, 1024 and 2048. Builds after it allow 96, 224, 480 and 992 MiB.

**On the machine.** We then ran the new limits once on one Intel Xeon machine (FreeBSD 15.2-RELEASE) with the test program from
`guest/dhyve/programs/hs_case.c`, which prints 16 random bytes from the seed. In 18 runs, all completed:
- With real software files at the limit (96, 224, 480 and 992 MiB at 256, 512, 1024 and 2048 MiB), three fresh prepares of the same
  folder and three seeds each gave the same input id and, for each seed, the same verdict, console report and final registers and
  memory at every size. The device state did not always match, as it is not part of the comparison. The measured times and branch
  counts are in the table above.
- The worst case (the most entries, 255-character names and data that does not pack, at the rule's limit) started and passed at 256,
  1536 and 2048 MiB, once each.
- At 256 MiB with 96 MiB of files, a program that fills the disk got "No space left on device" after 25 MiB, which matches the room that
  the run printed. A program that asked for 120 MiB of heap was inconclusive ("the guest ran out of memory"). A folder one page over the limit was
  refused before any VM started.

The limits of this evidence: one machine, one run, one test program (with real software files as ballast, not the program of a user),
and three seeds each. It does not say that any other program repeats.

- **The share (rule 1).** A folder of exactly the limit, of text that packs very well, unpacked whole and ran at 256, 512, 1024
  and 2048 MiB.
- **The reserve (rule 3).** To find where the unpack stops working, we made folders with one file of random bytes and grew it until the
  guest's kernel ran out of memory. The largest that unpacked, and the smallest that did not (MiB of files, with an archive of
  the same size): 86 and 86.5 at 256; 208 and 212 at 512; 457 and 460 at 1024; 940 and 945 at 2048. The rule's single-file limit
  is 8 to 15 MiB inside the largest that unpacked, at those four sizes. Between them it is an estimate.
- **The entries.** A folder of exactly the entry limit (one-byte files) unpacked and ran at all four sizes. A first version of the
  reserve had no cost for entries, and a folder with the most entries, 255-character names and random bytes at the rule's limit
  panicked the guest at 256, 320, 512 and 1,024 MiB ("System is deadlocked on memory"). With 2 KiB for an
  entry (and a smaller fixed part) it still failed at 1,024 and 2,048 MiB; with 2.5 KiB and with 3 KiB it passed at both. We took 3 KiB, and a 255-character name was
  the worst case we tried. A folder with the most entries, 255-character names and as many random bytes as the rule lets through
  with them unpacked whole and passed at 256, 320, 512, 1,024, 1,280, 1,536, 1,664 and 2,048 MiB. That run sizes the random bytes
  a little under the rule's limit (it allows for 120 bytes of archive for each entry, and the archive used less).

What else changes with the memory, and what does not:

- **The root RAM disk** is 60% of the guest's memory (the kernel's own default is half). `/dev/shm` is a tmpfs of its own of
  25% of the memory, where it used to be a directory in a 1 MiB tmpfs. Both are shares of the memory, so they are the same on
  every boot of a guest of one size. A program that writes to the root and to shared memory can together ask for more than the
  memory holds; the guest then ends as out of memory (`HS_OOM`), which is inconclusive.
- **The checkpoint is as big as the memory**, and its time to take and to restore grows with it. The waits of the run (the
  prepare, the checkpoint, the restore, the shutdown) are multiplied by `memory_mib` divided by 256, rounded up. These
  multipliers are upper bounds chosen for safety, not times to expect. On the one machine we have timed, a prepare took about two and a half minutes at each of 256, 512, 1024 and 2048
  MiB, and a restore under two seconds. Each seed also has checks that grow with the memory, so a seed of a small
  program took about 2 seconds at 256 MiB and about 6 at 2048 (v0.1-RC3 takes about 3 and about 19). Expect a larger state folder.
- **Free space.** A prepare writes the guest's memory to a file and keeps a checkpoint as big again, so the state folder needs
  twice the memory, plus 272 MiB for logs, plus the image built for the run (at most about the tree limit and 4 MiB, a little more with very many files; usually a quarter of that, because the archive is compressed), and never
  less than 2 GiB: about 2.7 GiB at 1024 MiB, 5.2 GiB at 2048 MiB and 7.7 GiB at 3072 MiB. With `checkpoint_at = "ready"` the logs may take more: 256 MiB
  for every 150 seconds of `ready_timeout_secs`, and 16 MiB, so about 1.5 GiB at the default 900 seconds in place of the 272 MiB.
  The prepare checks the whole sum before it starts a VM.
  After it the checkpoint stays, and each trial asks again for room for one more copy of the memory and the logs.
  `dhyve-host-check.sh --state DIR --memory MIB` checks it ahead of time, but does not count the larger log of `checkpoint_at = "ready"`.
  A trial that does not pass keeps its logs for you to read but not `state_mem.bin`, a whole copy of the guest's memory: it is
  removed once the trial is judged (nothing reads it again; the maintainers' session-driver tool, which keeps everything, still has it).
- **The input id and the bundle** record the memory (`vm_memory`), the branch limit and the VM arguments, so a finding made at
  one memory is never mistaken for one made at another.
- The chained and crash-point drivers (see [dhyve-internals.md](dhyve-internals.md)) are only used by the session-driver test tool and always use the default memory
  and branch limit. A `hairspring test` target sets the shape.

`branch_limit` is the number of branches a trial may use before it is ended (see "The branch limit"). It runs from
1,000,000,000 to 4,294,967,296 (2^32); the default is 4,000,000,000. The prepare of a small tree uses about 430 million (the unpack of a big tree adds to that: see "The guest's memory"), and the run
refuses a limit the prepare has already used up. The ceiling is there because the counter is 32 bits wide: the kernel module
(`packaging/dhyve/patches/dhyve-port.patch`) keeps the performance counter that counts branches at 32 bits (`vmx_pmc_mask()` is
`UINT32_MAX`) and `vmx_det_fence_rearm_internal` programs the countdown modulo 2^32, so a limit above 2^32 would
make the counter's interrupt come far too early, and the VM could then run one instruction at a time, too slowly to finish.
More than that needs a change to the module, not only to this key. No value other than the default has been run on a real
machine. Raise the limit only if a trial ends at it ("inconclusive: branch limit"), and expect a trial
that uses all of it to take proportionally longer.

## Bringing a program from a container image

A container image is a convenient way to collect a program and everything it needs. `docker export` writes a container's files
as a tar archive, which is the tree `rootfs` wants:

```
docker create --name myapp-tree myimage:tag
mkdir tree && docker export myapp-tree | tar -xp -C tree
docker rm myapp-tree
```

Unpacking as an ordinary user is enough: owners are not kept anyway. Then:

1. **Set `memory_mib`** so the tree fits (see "The guest's memory", or let the refusal name the value). A tree of about 123
   MiB needs 320 MiB by the rule (an estimate: we have not booted that tree); with v0.1-RC3 it needed 576. Trees
   this big are better trimmed if you can: a smaller tree needs less memory, a smaller checkpoint and a shorter prepare.
2. **Everything is owned by root.** The archive keeps no owners, so a program that refuses to run as root, or a data folder
   that must belong to a user, needs a script as `command[0]` that makes the folders, hands them over (`chown`) and starts the
   program as the user with whatever the image has for it (`su-exec`, `gosu` or `setpriv`). The image's own `/etc/passwd`
   supplies the user. If it has none, the guest's minimal one has only `root` and `nobody`.
3. **Several processes from one script.** `command[0]` is one program, so a server and the client that tests it go in a
   shell script (`/bin/sh /run.sh`), started as `command = ["/bin/sh", "/run.sh"]`. The guest has one processor, so a script
   that starts a server in the background must wait for it (a loop that tries to connect, or the server's own wait option) before it uses it.
   The script's exit status is the trial's.
4. **Check the tree for what the guest provides.** Loopback is up with 127.0.0.1 and ::1; there is no other network
   interface. `/etc/hosts`, `/etc/passwd` and `/etc/group` are added when the tree has none (the rules are under "Running your own
   program"; an empty `hosts`, which `docker export` leaves, is filled in). `/etc/resolv.conf` is not added: nothing can be resolved but the names in `/etc/hosts`.
   `/dev/ptmx`, `/dev/pts`, `/dev/tty`, `/dev/shm` and `/dev/null` and its kin are there.
5. **Go programs** see one processor, so Go sets `GOMAXPROCS` to 1 and the program runs one thread at a time. Set
   `GOMAXPROCS` in `env` (`env = { GOMAXPROCS = "4" }`) if you want the runtime to use more worker threads, as it would on a
   bigger machine; they still run on the one processor.
6. **Hard links count in full.** Each name of a hard link counts its file's whole size and an entry, as the guest unpacks it.
   A tree that keeps one binary under many names, as BusyBox does for its applets, is counted many times over and is refused
   when it does not fit. Replace the links with symbolic links, which count one page each, or leave the extra names out.
7. **A full disk is a finding, and it can look like a bug.** The root is a RAM disk of a share of the memory, so a program that
   writes more than it holds fails with "no space left on device". If it then exits with a non-zero status, that is judged like
   any other exit: a finding, not an error of the run. Raise `memory_mib` (or write less) if the program is meant to have room.
   "The guest's memory" says how much room is left at each size.
8. **Java and other runtimes** that size themselves from the memory see `memory_mib`, less the tree: give them a limit
   (`-Xmx`) that leaves room for the program, the RAM disk and `/dev/shm`.

**A failure to set up the program is a finding.** If the guest cannot start `command[0]` at all (`HS_LAUNCH_FAIL`), the run
ends with an error, never a finding. But a script you wrote that fails to set up (a folder it could not make, a user it
could not find, a server that never started) exits with an ordinary status, and that is judged like any other exit: a finding.
To tell the two apart, read the output of the first trial: a set-up failure of a script shows its own messages on standard
error and the same exit status for every seed, while a bug the seed exposes changes with the seed. Have the script print what
it is about to do, and use a status of its own (such as 70) for "could not set up", so it can be told from the program's.

## Settings

| Variable | Meaning |
|---|---|
| `HAIRSPRING_DHYVE_BHYVE`, `HAIRSPRING_DHYVE_BHYVECTL` | The two VM programs, by absolute path. |
| `HAIRSPRING_DHYVE_STAMP` | The session's stamp, for example `20261201T0540Z`. With none, a stamp is taken from the counter. |
| `HAIRSPRING_DHYVE_CORE` | The host core a VM is pinned to: 1, 2 or 3. Defaults to 1. See "Which host core a VM uses" below. |
| `HAIRSPRING_DHYVE_PIN_BHYVE`, `HAIRSPRING_DHYVE_PIN_BHYVECTL`, `HAIRSPRING_DHYVE_PIN_LIB` | SHA-256 of each program, and of the library directory's manifest (one `<sha256>  <name>` line for each file, sorted by name). |
| `HAIRSPRING_DHYVE_LIB` | The directory they load their libraries from. |
| `HAIRSPRING_DHYVE_STATE` | The directory for the lock, the stamp counter, checkpoints and each VM's files. |
| `HAIRSPRING_DHYVE_KERNEL`, `HAIRSPRING_DHYVE_INITRD` | The guest's kernel and initial RAM disk. |
| `HAIRSPRING_DHYVE_COMPOSE_INITRD` | Experimental. The guest image for targets of `kind = "compose"`; see [Testing a Docker Compose project](experimental-compose.md). Not needed otherwise. |
| `HAIRSPRING_DHYVE_KEEP_SAVES` | Experimental. How many saves to keep for later commands, 0 to 16. Defaults to 0: none. See "Keeping the save for the next command" below. |
| `HAIRSPRING_DHYVE_SEEDS_AT_ONCE` | Experimental. How many seeds run at once: 1, 2 or 3. Defaults to 1. See "Several seeds at once" below. |
| `HAIRSPRING_DHYVE_MAX_TRIAL_SECS` | Experimental. The longest trial a target may ask for on this machine, 100 to 600 seconds. Defaults to 100. See "Trials of more than 100 seconds" below. |

`HAIRSPRING_DHYVE_SUDO` no longer exists. If it is set, the backend stops with a message that says to remove it. The device
(`/dev/vmmctl`) and the socket directory (`/var/run/bhyve`) are fixed; only a build with the stand-in programs can be told
others.

### Which host core a VM uses

`HAIRSPRING_DHYVE_CORE` says it for the whole VM. The VM program is started under `cpuset -l <core>`, which holds the threads
that do its other work, and it is told with `-p 0:<core>` to run the guest's processor on the same core. A start without
that option, or with another core in it, is refused before anything runs. Core 0 cannot be chosen: it is left to the host.

Builds of Hairspring before this one did not give `-p`. The patched `bhyve` then puts the guest's processor on host core 0,
whatever the setting says (`fbsdrun_start_thread` in `bhyverun.c`, in `packaging/dhyve/patches/dhyve-port.patch`). The VM
program's arguments are part of the input id, so every id differs from one made by such a build.

The core is not part of the input id. A finding's bundle records it beside the id, as `host_core`.

## Keeping the save for the next command

**Experimental, not covered by the support matrix, no results published.** Tried on one real machine with one 3 GiB
target: a second command with the same input started from the kept save and gave the same results, and a save with one changed
byte was refused and made again.

Set `HAIRSPRING_DHYVE_KEEP_SAVES=N` (1 to 16) and the backend keeps the save of a finished prepare. A later command with the
same input starts its seeds from that save and does not prepare again. It says so on standard error, and a finding's bundle
records `checkpoint_kept` as `reused` (or `made`, for the command that made the save).

- **When a save is used.** The input id must be the same, with no part `unknown`. The loaded module and its version, the CPU model, the
  host's release, the host core and the time the host was started must be known, and be those the save was made with: a restart
  of the host makes every save unusable, and so can setting its clock. With another `HAIRSPRING_DHYVE_CORE` the backend
  prepares again, and the new save takes the place of the old one. The core that is compared is the one of the prepare, also when
  several seeds run at once and the others run on other cores. All three files are read and checked first, and again before every seed,
  as always. If any of this fails, the backend says why and prepares again. So it does once for a save made by a version of Hairspring that
  did not check yet that the machine was set up before its guest began.
- **The seed of the prepare is 0 while saves are kept,** so one save serves any seeds. Without the setting, the prepare is given
  the first seed of the command.
- **Space.** A save is about as big as the guest's memory. When there are more than N, the ones used longest ago are removed. A
  save that another command is using is never removed, so there can be more than N for a while. 16 saves at 3072 MiB take about
  48 GiB. Old saves are removed only after a new prepare has finished, so when a command says there is not enough free space,
  look in `<state>/kept/` too.
- **A save that does not work.** When host errors, or a program that could not be started, kept a run from judging even one seed from a kept save, the save is removed and
  the next run prepares again. When every seed hung, used up its branches or gave
  no answer in a similar way, the save is left and the run names its directory, because the program itself may be the cause. The same is done when every machine
  did not stop at the count it was told to, because that says nothing about the save. If it happens again, delete that directory and run again.
  When a program came to its end and only its output could not be used, the save is left and nothing is said of it: it works, and the run
  says why there is no answer.
- **`ready_timeout_secs` is for a prepare.** A run from a kept save does not wait for `ready`, so a shorter time set since then
  is not tried.
- **Removing them.** They are in `<state>/kept/`, one directory for each input id. When no command is running, any of them can
  be deleted. Unsetting the variable, or setting it to 0, stops their use and leaves the files.
- **It has no effect with `HAIRSPRING_DHYVE_STAMP`:** a session with its own stamp makes its own save.
- **When a finding is checked again** (`hairspring confirm`), the reruns start from the finding's own save if it is still there. The
  replay never uses a kept save and never replaces one: it also shows that the start itself can be made again.

`hairspring_build` does not mark uncommitted changes, so delete the kept
saves when you work on Hairspring itself.

## Several seeds at once

**Experimental, not covered by the support matrix, no results published.** Off by default.

Set `HAIRSPRING_DHYVE_SEEDS_AT_ONCE` to 2 or 3 and a command runs its seeds in groups of that size. Each seed has a VM of its own, and
the next group starts when the last VM of a group has ended. The prepare still runs alone. `parallelism` in the target file stays 1.

- **The results are meant to be those of one seed at a time.** The seeds are judged and reported in their order, with the same rows
  and the same bundles; a bundle does not say how many seeds ran at once. `hairspring test` without `--sweep` still reports the lowest
  failing seed, and drops what later seeds of the same group gave.
- **Cores.** Two VMs never share a host core, and core 0 is left to the host, so three is the most. The first seed of a group runs on
  the core of `HAIRSPRING_DHYVE_CORE` (1 by default), which is also the core of the prepare; the others take the remaining ones of 1,
  2 and 3. `host_core` in a bundle is the core of the prepare.
- **The save is checked before every group, and once more after it.** No result of a group counts before the second check. If the save
  has changed, every seed of the group is an error of the host, and the run ends.
- **A seed that runs out of time beside others is run again alone,** and only that counts. The run says so on standard error. When
  the run ends before that, because of an error, because you stopped it or because its time budget is used, the seed gives no answer: it
  counts as inconclusive, its row says why, and the run names it. It may be a hang, so a run in which every other seed passed is then
  inconclusive (exit 3) and not a pass, as it is with one seed at a time. Run that seed again alone to know.
- **The time budget (`--budget-secs`) is looked at between groups,** and before a seed is run again alone. It counts from the first group, not from the
  prepare. What has started runs to its end, so a run can pass its budget by the length of one group or of one second run: at most the
  time limit of a trial, and the time to check the save, load the VMs and end them. With one seed at a time it can pass it by one trial.
- **An error of the host in one VM is that seed's.** The other seeds of the group run to their end and count. When a VM cannot be
  started, no later seed of the group is started. A sweep that ends because of an error counts the group it had started first, so it
  can hold up to two seeds more than one at a time would.
- **Memory and disk.** Before each group the host must have free, for each VM, the guest's memory and 128 MiB, and 4 GiB more: 13,696 MiB
  for three guests of 3072 MiB. Under the state directory it must have, for each VM, its logs at their bounds and a copy of the guest's memory,
  and once the size of the save and 2 GiB. If there is too little, the run ends with an error that names both figures, and no VM of
  the group is started. It never runs fewer at once by itself.
- **A last group of one seed,** and a seed that is run again alone, also start only when no other VM is there and the memory and the disk
  are enough for one.
- **The host lock** is taken once for a group and held until its last VM has gone and the save has been checked again. Another
  command that uses the same state directory waits, as it does for one seed. Never run two commands with different state directories at the same time:
  their VMs could be on the same cores.
- **Ctrl-C and cancel** end every seed of the group that still runs, within seconds. Those have no answer and count as inconclusive.
  What the others gave is kept, and no new group starts.
- **If Hairspring is killed** (SIGKILL, or a second Ctrl-C), up to three VMs are left. The next command with this setting
  names each on standard error, with the command that destroys it, and starts nothing while one is there. It also
  names copies of guest memory (`state_mem.bin`) that an earlier run left under the state directory; delete them when no command is running.
- **It has no effect with `HAIRSPRING_DHYVE_STAMP`:** a session with its own stamp runs one seed at a time, and says so.

To check a finding, use `hairspring confirm` (see "Checking a finding again"). It runs the seed alone each time, whatever this
variable says.

## Trials of more than 100 seconds

**Experimental, not covered by the support matrix, no results published.** Off by default. No trial of more than 100 seconds has
been run on a real machine yet.

A trial may take 100 seconds of real time. The operator of a machine can allow more, up to 600, with
`HAIRSPRING_DHYVE_MAX_TRIAL_SECS`, in the environment of the command, the server or the worker that runs on that machine. A target then asks for it:

```toml
trial_timeout_secs = 300
```

- **Both are needed.** A target that names no limit keeps 100 seconds, whatever the machine allows. A target that asks for more than the
  machine allows is refused before any VM starts, and the message names both numbers. It is never cut short instead.
- **What it costs.** A program that hangs holds the machine for its whole limit, for every seed that hangs, and a seed that ran out of time
  beside others is run again alone: up to 20 minutes for one seed at 600 seconds. Other commands on the machine wait 60 seconds and are
  then told that another run holds the host. That is why it is for the operator to allow, and not for the target file alone.
- **Give the run enough time.** `--budget-secs` is 60 unless you say otherwise, and no trial starts once it is used up. With long trials the first
  one can use it all. Reckon with the trial's limit for every seed you ask for. On a server the most is 600 seconds for each run, unless
  it was started with `--max-run-secs` (see [deploy.md](deploy.md#runs-of-more-than-ten-minutes)).
- **Stopping.** Ctrl-C, a cancel in the web interface and a stopping server end the trial that is running, within seconds. While the
  command waits for another run to give up the machine, or reads a save's files, it is heard when that is over. Only a run
  that a server finishes before it stops (one that was given 600 seconds or less) goes on to its end, so keep `TimeoutStopSec` of its unit above the longest such run
  (see [deploy.md](deploy.md)).
- **Disk.** The VM's log may be larger: 256 MiB for every 150 seconds of the limit started, so 1 GiB for 600 seconds, for each VM that
  runs at once. That much must be free before a trial starts, as well as what is needed otherwise.
- **Checking a finding again.** A bundle records the limit its trial had, and `hairspring replay` and `hairspring confirm` use that one. Where the machine does not
  allow it, they refuse and run nothing, and so they do when the target file now asks for more than the machine allows. A version of Hairspring from before this setting does not refuse: it ends the trial after 100 seconds, so a failure
  that comes later does not show there. Use this version or a newer one on both machines. A confirmation gets 1,800 seconds; give it more with
  `--wall-secs` (at most 7,200) when its trials are long.
- **The branch limit stays as it is.** A trial that uses up its `branch_limit` ends then, whatever time is left.
- **An older version refuses the target file.** It accepts at most 100 and reads none of the file's targets otherwise, so update a server and its
  workers before the file.

## Running without root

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
- which version of the `vmm` module is loaded cannot be told (asked once the host lock is held, still before a VM is started);
- `/dev/vmmctl` is missing, is not owned by this account, or cannot be opened for reading and writing by it;
- `/var/run/bhyve` is missing, is a link, is not a directory, is not owned by this account, can be written to by a
  group or by others, or lacks write and search permission for its owner.

## The two versions of the VM module

**Experimental, not covered by the support matrix, no results published.** Two versions of the `vmm` module write saves of different
sizes, and this version of Hairspring works with either, so you can exchange the module and go back. Use each with the `bhyve`, `bhyvectl` and
library directory that were built with it: when they are in other places, change the `HAIRSPRING_DHYVE_` paths with the module. Nothing else is to be set.

- **Which one is loaded** is asked of the running kernel before every start (`sysctl -N hw.vmm.vmx`, a question that changes nothing), and the save of
  each prepare must then have the size that version writes: 1,155 bytes in its `vmcx` record, or 1,171 with the newer one. Any other
  save is refused with "the checkpoint was not made by the expected module" and the size that was found.
- **A save is used only with the version that made it.** A save kept for the next command is not used when the other version is loaded;
  the backend prepares again. After going back, the earlier save is used again only if it is still there and the host was not restarted
  in between: with `HAIRSPRING_DHYVE_KEEP_SAVES=1` the new save takes its place.
- **A finding made with the other version** is one from another environment: `replay` and `confirm` refuse it with "the version of the vmm module changed"
  unless you give `--allow-environment-change`, and a seed that does not fail then shows nothing.
- **When the version cannot be told,** every run is refused before a VM starts, and `hairspring doctor` says `FAIL` on `module`. The reason
  reads: which version of the vmm module is loaded cannot be told. That is also said when
  the question was not answered. Run it by hand; if it answers, load the module that belongs to your `bhyve`.

## If a run is refused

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
cut the same way, to 500 and 4,000 characters. The guest's whole line is in the trial's kept output (the web UI, or
`GET /api/runs/{id}/trials/{seq}/output/{stream}`), and a property's whole message is in the trial's record
(`GET /api/runs/{id}/trials/{seq}`). The Hermit backend keeps the last 64 KiB of each stream at most. This backend keeps
64 KiB of each, half from its start and half from its end ("What is stored of a trial", above); a finding's `uart.log`,
under `<state>/runs/`, has the last 1 MiB of the console.

Group membership never makes one of these checks pass. The machine check has an `access` row for the same conditions, except the module, which has its own row.

Each VM leaves a socket named for it in `/var/run/bhyve`. One routine ends every VM, on every path: it destroys the VM, ends
its process (waiting, then SIGTERM, then SIGKILL, each wait bounded), destroys once more if the first destroy failed, and then
decides from the facts whether the VM is gone: its process has ended, and a destroy succeeded or `/dev/vmm/<name>` no longer
exists. Only then is the socket of that exact name removed, if it is a socket and belongs to this user; nothing else in the
directory is touched. If the VM may still exist, its socket is left and a warning on standard error (the output of
the command) names the VM and gives the exact `bhyvectl --destroy --vm=<name>` command. A warning never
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
