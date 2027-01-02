# dhyve internals (for maintainers)

For maintainers and experimenters: how the experimental dhyve backend works inside, how its guest image and kit are built, and
the session drivers used to test it. If you want to run a program, read [experimental-dhyve-backend.md](experimental-dhyve-backend.md)
instead; to set up a machine, follow [packaging/dhyve/README.md](../packaging/dhyve/README.md).

## Experimental, not covered by the support matrix, no results published

Everything here is as true as the user page says: it was written and tested against stand-ins for the VM programs, and has
been run on one FreeBSD 15.2-RELEASE machine with one Intel CPU model, for short test runs only. The guest side (the program
that starts the user's program inside the VM, and its build and tests) is described in
[guest/dhyve/README.md](../guest/dhyve/README.md).

## The run path

The run path starts virtual machines. Most of what is described here was written and tested against a stand-in for the VM
programs. It has been run on one FreeBSD 15.2-RELEASE machine with one Intel CPU model, for short test runs only (see the user page, "Setting up a machine"). That shows it ran there; it says nothing about any program, and no results are published.

- **One prepare.** The guest is booted once, up to its first stop. A checkpoint is taken there, the VM is shut down, and
  the files, the values a restore must be given and the instruction pointer the guest resumes at are recorded.
- **One restore for each trial.** The checkpoint is restored under a new VM name, given its own input files (one of them
  holds the trial's seed), resumed through a control socket this process listens on, and read until the guest reports how
  its program ended on the serial log.
- **The program that runs** is the one built into the guest image, unless the target has a `rootfs` (see "Running your own
  program" on [the user page](experimental-dhyve-backend.md)).
- **Faults of the host or the tooling are never findings.** A trial that meets one ends the run with an error and is
  never counted as a finding. The faults are: another run holds the host; a program could not be started; no `vmm` module
  is loaded, the loaded one is not the one seen at the start, or which version it is cannot be told; a program or a library does not match its pin; the VM did
  not connect to the control socket or reach its first stop; the control connection ended unexpectedly; the resume
  command was not taken; the VM stopped again after it was resumed; log size bound reached; not enough free space; the
  serial log is missing or empty; the VM ended without reporting an exit status; the program's exit report does not match how the VM ended; the machine did not stop at the count it was told to; the machine began before it was set up; the VM program did not exit; the input
  files were not as written; the checkpoint could not be made or read, or was not made by the expected module; a
  second prepare was refused; and, for several seeds at once, not enough free memory and another VM already on the host. A line the VM logged is never put in an error text.
- **One VM at a time on a host,** unless several seeds at once are asked for (next point). A lock on a file in the state directory is held for the whole of a prepare and of each
  trial. A second run waits, and is then told that another run holds the host. Every VM name has the fixed form
  `vmvx_<stamp>_XB_rNN`. The stamp is the one in the settings, or else one taken from a counter file under the lock, so
  that no name is used twice. The prepare is `r01`, and the restores are `r02` and on.
- **Up to three VMs at once, only when asked for** (`HAIRSPRING_DHYVE_SEEDS_AT_ONCE`, experimental; `group.rs`). The lock is then
  held for a whole group: it is taken before the save is checked, and let go after every VM has gone and the save has been checked a second
  time. Under it, a VM of this backend that is already in `/dev/vmm` is an error. The VMs start one after another, each as a trial
  alone does, with a session of its own that differs only in its core, so the start check allows exactly that core. Results leave
  `restore_group` after the second check, and `run.rs` counts them in the order of their seeds with the code that counts one trial
  (`Count::one`). A trial cut off by its time limit in a group is run again alone, under a stamp of its own, unless the run is ending
  or its time budget is used; then its seed is counted as inconclusive, with that reason in its row, because it used the whole limit of
  a trial. A `cut` row would say that it did not run, and the run could pass. A panic in one
  member removes the folders of the whole group once every VM has gone. The first reason
  that ends a sweep is the one it reports. `resume_limit` and `connect_wait` are clock times too: a VM that passes one is an
  error of the host, in a group as alone, and is not run again.
- **The checkpoint is checked before every restore,** or before and after a group of them. Its three files are read whole each time and compared with what they
  were after the prepare; a trial whose checkpoint changed is an error of the host, never a pass. The two small files are
  compared by SHA-256. The memory file is compared by a *seal*: SHA-256 over every page that is not all zeros, with its place
  and the file's length, taken on up to four threads. Any change to the content or the length changes the seal. It is used only
  inside the command that took it, unless saves are kept (`HAIRSPRING_DHYVE_KEEP_SAVES`, experimental): the seal is then stored in
  the save's record, which has a checksum of its own. `checkpoint_sha256` in a bundle is still the plain SHA-256 of each whole file.
- **The module is checked before every start.** A VM start may load a kernel module by itself when none is loaded, so
  `kldstat` is asked, under the lock, just before each start. The start is refused unless the module is loaded and is the
  one seen at the prepare. Two versions of the module write saves of different sizes (`SaveForm` in `ckptmeta.rs`), so which one is running is
  asked each time as well, by the names of its settings (`vmm_version.rs`): two settings that both versions have must be there, and of the two that only the
  newer one has, both or neither. Anything else is refused. The save of a prepare must be one of the version told, in both records that differ.
- **Every wait has a deadline.** A VM that is still there after it is destroyed is asked to end through its process group,
  then killed, and destroyed once more; a VM that will not go is an error, not a wait. If Hairspring returns, errors or panics, it
  ends the VM, its starting process and its control socket first. If Hairspring itself is killed (SIGKILL, a second Ctrl-C, or the machine
  loses power) nothing can clean up, and a VM may be left running: see "Running without root" on the user page for how to find and remove it.
- **A stop is heard while a trial runs.** The thread that was asked for the run waits beside the one that waits for the VM, and asks every five
  seconds whether the trial is still wanted (`Session::heard`). After a no, every VM of the session is ended as at its time limit, and one that is
  started later ends at once.
- **Bounded logs.** The size of the VM's log and of the serial log is looked at while a trial runs. A trial that passes a
  bound is ended. Until a write rate has been measured on a host the bounds are 256 MiB and 16 MiB, a trial is cut off
  after 100 seconds unless the operator allows more (`HAIRSPRING_DHYVE_MAX_TRIAL_SECS`, at most 600, experimental; the log may then have 256 MiB for every 150 seconds started, `Session::trial_bounds`), and at least 2 GiB must be free under the state directory. A prepare in ready mode may write 256 MiB of `run.log` for every 150 seconds of `ready_timeout_secs` started (`Bounds::for_ready`): on the one machine measured, a server that only waited wrote 256 MiB in 291 seconds. The last megabyte of a log is
  kept after an error or a finding; a session that keeps everything keeps every log and input file in full.
- **A VM that stops again after it was resumed** is reported as that, and the kind of the stop is recorded. It is an error
  of the host and never taken for the branch limit.
- **The branch limit.** A limit of 4,000,000,000 branches applies to every trial. When a program uses it up, the VM ends by
  itself, and its log ends with the fence exit (`VMEXIT reason=DET_FENCE(29)`) and the three final state hashes. The VM then
  cannot tell its director, because the host has closed that connection, so it either writes `director event write failed`
  to its standard error (which shares the log) and ends by status 4, or dies by SIGPIPE; the source does not say which,
  and either is accepted. Only that whole end, read from a log that is complete and was armed
  at that limit, is judged as a trial that used its instruction budget, which is inconclusive and not an error. It
  overrides an exit report in the console log, since a program can write one itself. A log that is cut short, that ends after
  a different exit (a guest halt, a destroyed VM), or that says more after the hashes is an error of the host (the VM ended
  without reporting an exit status), whatever the program's output says.
- **Only a normal end is judged.** Two ends of a trial's VM are normal. The guest made its exit call: the log ends as in the next point,
  and the VM program ends by status 0. Or the branch limit was used up: the log ends as above, and the VM program ends by status 4
  or by a signal. If the VM ended by itself in any other way, the trial is an error of the host and gives no finding, whatever the program had printed. A
  program that could not be started keeps its own error.
- **A start from power-on counts only when the machine was set up first.** Every prepare is one, whatever kind of program it is for. The VM's log must have
  the line `director runtime connected`, for this start's own socket, before the first `VMEXIT` line. The VM writes that line once it has connected, near the end of its
  set-up. A log with the other order, or with neither line, is no proof, and the start is refused with "the machine began before it was set up; this
  start cannot be used". It is ended as soon as the log shows that, its save is removed, and the machine is started again under a new name, three
  times at most. A session with `HAIRSPRING_DHYVE_STAMP`, and one that may prepare only once, makes one start. The log is read before it is cut, so its
  beginning is always there. A restore isn't checked: its log begins with the exit that it was saved at.
- **A machine that did not stop where it was told to** ends by status 6. Then nothing of the trial is used, and the error is "the machine did not
  stop at the count it was told to; this trial gives no answer". The status alone decides. The counts in brackets are added when the VM's log has them. The seed is run
  once more under a new VM name, after its group if it ran beside others, and only that counts. If it ends in the same way again, the seed is an error like any
  other of the host. There is no second trial with `HAIRSPRING_DHYVE_STAMP`, after the run's time budget is used, or when the run was told to
  stop. The seed's run in a replay or a confirmation has the same one second trial, by the same step (`second_go.rs`), and its answer says so. Such a trial
  counts neither for nor against a kept save. A prepare, and a chained or crash-point slice, that ends by status 6 gives the same error and is not repeated.
- **A pass needs an end that agrees with the exit report.** When a guest exits in the normal way, the
  log ends with the guest's exit call (`VMEXIT reason=VMCALL(26)`, `VMCALL_EXIT: code=<n>`) and the three hashes, and `n` is
  the reported code (128 plus the signal for a signal). An exit report on any other end, or with another status, is not
  believed and is an error of the host (the message is "the program's exit report does not match how the VM ended"; with no report
  at all it stays "the VM ended without reporting an exit status"). This check does not stop a program that writes a forged
  exit report and also makes the guest's exit call itself with the same status: that is judged as a pass. In the dhyve
  source the kernel module's exit handling for that call (`vmx.c`) and the VM program's handler (`vmcall.c`) read no
  privilege level, so any program in the guest can make it, not only one running as root.

The backend never loads or unloads a kernel module; an operator does that. It runs as an ordinary user and never uses
`sudo` (see "Running without root" on the user page). The three commands that drive a VM (start a VM, destroy a VM, checkpoint a VM) run as
`env -i LD_LIBRARY_PATH=<lib> <program> ...` with the pinned program and library directory. The only other programs it runs
are the read-only questions of the machine check, `kldstat` and `df -Pk <state directory>`. A start runs under
`cpuset -l <core>` (core 1 unless the settings say 2 or 3). That holds the process; `-p 0:<core>` among the
arguments of `bhyve` puts the guest's processor on the same core, and without it `bhyve` would use host core 0. Anything else is refused before it is started: a name of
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


## The guest image script

`guest/dhyve/get_guest_image.sh --out NEWDIR [--kit KITDIR] [--yes] [--from DIR]` (and `--compose`, see "Several services in one guest") is a POSIX `sh` script that needs only FreeBSD base tools (`fetch`, `ar`, `tar`, `awk`, `sort`, `mktemp`, `find`) and no root, package or compiler. It shows the files it will download (the Ubuntu `linux-image-6.17.0-42-generic` and `busybox-static` packages, both GPL-2.0, and the guest kit below, with sizes and where they come from) and asks first; `--yes` skips the question and `--from DIR` uses `.deb` files already in DIR (DIR must not be inside `--out`; nothing in it is ever changed). `--out` must be a real folder of yours with mode 0700, not a link: the script makes it, or accepts one it made earlier, and works only inside it. Each download goes to a `mktemp` name inside `NEWDIR/dl`, is checked for size and SHA-256 before it is opened, and is then renamed into place; a file already there that does not match is left alone and the run stops. Packages are read with `ar` and `tar` only: no maintainer script runs, only the one named file is read from each, and a link, a duplicate or a name that leaves the folder is refused. The kernel and busybox inside are checked against the pinned files, the image is written by the script itself (the same newc archives as `tools/cpio_newc.py`), built beside the final place, checked again and renamed to `NEWDIR/image`. A finished image that verifies is kept as it is; one that does not is moved aside (`image.old.*`), never deleted. A lock stops two runs at once and a lock left by a run that is gone is reported, not removed. Exit status: 0 done, 1 declined, 2 refused before anything was done, 3 a check failed, 4 a download failed, 5 a write failed (for example a full disk). `fetch(1)` follows redirects (the files come through `launchpad.net` and `launchpadlibrarian.net`) and has no option to refuse a redirect to plain HTTP, so the SHA-256 check is what protects the content; the script says so before it downloads.

## The guest kit

`guest/dhyve/build_kit.sh --cc gcc --out DIR` builds `hsctl3` and `hs-launch` (public source in `guest/dhyve/src`, Apache-2.0) with a static musl compiler twice and stops unless the two builds are byte for byte equal, then builds the example program `lost-update` (`guest/dhyve/programs/lost_update.c`) the same way and compares its two builds too, then packs them with the two init scripts, a `NOTICE`, musl's `COPYRIGHT` (the file from the musl 1.2.5 source, kept in `guest/dhyve/kit/MUSL-COPYRIGHT`), the example's source and its ready `hairspring.toml` (`guest/dhyve/kit/hairspring.toml`) and SHA-256 sums into `hairspring-dhyve-guest-kit.tar.gz`. The archive has ten plain files and no top folder: unpack it into a folder of its own, and give that folder to `--kit`. The guest image uses `hsctl3`, `hs-launch`, `base-init` and `init`; the example does not go into it. One toolchain is used for the kit everywhere: the official Alpine Linux 3.21 container image for x86-64 (Docker Hub `library/alpine`, digest `sha256:bc21487101ae47172509130ee1092cc273a831968d64b617776d1f69c81e42ab`) with `gcc=14.2.0-r4 musl-dev=1.2.5-r12 linux-headers=6.6-r1 tar=1.35-r2` from Alpine's v3.21 repository (`docker run --platform linux/amd64 ... sh -c "apk add --no-cache <those>; sh guest/dhyve/build_kit.sh --cc gcc --out /out/k"` reproduces it on any machine with Docker). The kit archive is 82810 bytes with SHA-256 `047eaa16c1b1c56ca9aea09bb5232dc72aa4ee32f08d5f01532c7ff5daca2157`; two separate container runs gave it. The release workflow's `guest-kit` job runs the same build, fails if its archive differs from the size and hash pinned in `get_guest_image.sh`, and attaches the archive to the release; the script downloads it by exact name, size and hash from the release named by `KIT_TAG` (`--kit DIR` works without it, and `--from DIR` does not replace the kit: pass `--kit` too or the kit is downloaded). If Alpine removes one of those package versions the install fails; update the versions, the pins and this paragraph together. The programs and the image pinned in the script (`initrd-both.cpio`, 2255872 bytes, SHA-256 `f76b54a09762a45e85f02e17116e9b1971b72aa203ae208618f440548ae3fd0f`) are what the script builds from the kit above and the two downloaded packages. They are not the bytes of any earlier image, and a seed taken with an earlier image does not carry over: the launcher now turns scheduler autogroups off before the program starts (below), and `hsctl3`, `hs-launch` and `init` changed with it. The script's `--out` image was built from the new pins on a Mac, with `--kit` and `--from`; it has not yet been built on FreeBSD.

**An older kit does not fit.** The script also pins the SHA-256 of the kit's `hs-launch` and `init` (`KIT_HS_LAUNCH_SHA256`, `KIT_INIT_SHA256`). A kit given with `--kit` whose files differ (for example the kit attached to v0.1-RC3, used with this script) is refused at once, before anything is downloaded or written, with exit status 3 and the words "is not the kit this version of Hairspring is made for", the name of the file that differs, and "Nothing was installed". The published v0.1-RC3 kit still works with the published v0.1-RC3 script and program, which are unchanged. `KIT_TAG` names the release whose kit this script downloads; it must be set to the tag in the commit that is tagged (`v0.1-RC4` is a stand-in until that release is made).

**Scheduler autogroups are turned off.** Linux puts each session in a scheduling group of its own and shares the CPU between groups first. `hs-launch` holds a thread back by demoting it to `SCHED_IDLE`, which has no effect against a thread of another session: in QEMU with two busy processes in two sessions, one of them held back, the held-back one got about 50% of the work. Before the program starts, `hs-launch run` (and `ready-run`) writes 0 to `/proc/sys/kernel/sched_autogroup_enabled` and reads it back; if that fails it stops with `HS_LAUNCH_FAIL autogroup <errno>` (the error number is 5, `EIO`, when the file reads back anything but 0). A kernel built without autogroups has no such file; that counts as already off, not as a failure. The launcher's own check (`hs-launch check`) does not change the setting. **What this does not cover:** a program that makes its own control groups, turns the setting on again, or sets its own scheduling policy gets round it. Checked in QEMU only (`tests/qemu_boot.py`, case `autogroup_off_before_the_program`: about 0% of the work for the held-back process with the setting off, and about 49% with the program turning it on again). What it does to the number of different outcomes of a sweep on the machine has not been measured.

## Ready mode (experimental)

Experimental, not covered by the support matrix, no results published. A target asks for it with `checkpoint_at = "ready"`; the user's side is in [Save the program once it is ready](experimental-dhyve-backend.md#save-the-program-once-it-is-ready), with what has been tried on a machine.

Today the guest prints `HS_READY` before the program starts, the machine is saved there, and each trial restores it and then starts the program. Ready mode moves the line to where the program says it is ready, for a program whose start-up is slow, or must happen once (a server that must be up). The program runs through its start-up before the save; after a restore it carries on from there.

It is on when the archive's `hs/` folder holds a file named `ready` whose text is `pipe`. The file is part of the image's hash, so a target's archive and its mode go together. `hs-launch check` refuses any other text (`HS_LAUNCH_FAIL ready-mode 22`). Without the file nothing changes: `init` prints `HS_READY` itself and starts the program after the restore, as before. With it, `init` runs `hs-launch ready-run [--off LIST]` after the check, reads no fw_cfg field and prints no `HS_READY` itself.

What `ready-run` does:

1. Before the program: the same file checks, scheduler autogroups off, a fixed random stream, the root and its mounts, and two named pipes in the program's private `/dev`: `/dev/hs/ready` and `/dev/hs/seed`. The program gets no `HAIRSPRING_SEED` in its environment. No start phase and no seeded preemption yet. The launcher itself is real-time from the start, so a `ready` is handled the moment it is written; the program is put back to the ordinary policy first.
2. The program writes the line `ready` (a newline after it) to `/dev/hs/ready`; a `ready` without a newline is not seen. Its output up to then is on the console, framed as usual, before the line `HS_READY`: the launcher reads what the program has written until its pipes are empty (at most 64 reads of 4 KiB a pipe each time round), so output from before ready cannot land in the trial. Before the line is printed, the launcher checks that the program is still there and that the guest has not killed anything for memory since the program started (see the table). The machine is saved at that line (the launcher waits until the console has taken it); the counts of output forwarded start again after it, and a `HS_CUT` already due is said before it.
3. After a restore the launcher reads the fw_cfg fields itself (the program's root has no `hsctl3`; it uses the same code with iopl), prints `HS_JOB`, reseeds the kernel's random pool, burns the start phase, switches seeded preemption on, and writes the seed (decimal digits and a newline) to `/dev/hs/seed` for the first reader that opens it, then closes it, so the reader sees the seed and then the end of the file. A program that needs the seed twice keeps it. The seed is given once. If two readers open the pipe at once, one gets the seed and the other can hang; a reader that opens it later waits for ever, because the seed is not given again. The pipes are in the program's root, so any process of the program may write `ready` or read the seed, not one named process.

What it refuses, each with a `HS_LAUNCH_FAIL <stage> <number>` line and the leftovers killed:

| Stage | When |
|---|---|
| `ended-before-ready` | The program ended before it said ready. The number is its exit status (128 plus the signal number if it was killed). Its output is on the console, and no `HS_EXIT` follows. |
| `oom-before-ready` | The guest killed a process for memory between the start of the program and its `ready` (number 0): the program itself, or any process of it. A trial that began like that would be a finding for every seed. |
| `ended-at-ready` | The program had already ended when it said ready, so the machine would be saved without it and every seed would give the same answer. The number is its exit status. Its output is on the console, and no `HS_EXIT` follows. |
| `ready-word` | Anything but the line `ready` was written to the ready pipe (number 22). |
| `ready-twice` | `ready` was written a second time, before or after the save (number 0). |
| `seed-before-ready` | A process opened the seed pipe for reading before the program said ready (number 0): the seed does not exist yet. |
| `ready-mode`, `ready-pipes`, `sched`, `fwcfg`, `seed` | The mode file is missing or wrong; the pipes could not be made; the real-time policy could not be set; an fw_cfg read failed or the seed is not 20 digits (both stop with exit status 3, as init always did). |

If the program says ready, is saved, and then ends without ever opening the seed pipe, that is a plain pass. In ready mode the launcher says, in one line just before `HS_EXIT`, whether it handed the seed to a process that had the pipe open: `HS_SEED_READ 1` (it did) or `HS_SEED_READ 0` (no process ever opened the pipe, so the program never had the seed's number; the seed still steers the kernel's random numbers and which thread runs after the restore). **`1` does not say the seed was read**: a process that opened the pipe and never read, a reader killed after opening it, a reader that read one byte, and two readers at once all give `1`. The line is not written in the ordinary mode. A program that exits right after writing `ready` is normally saved (it is gone only if it ended before the launcher looked), and every seed then gives the same answer, with `HS_SEED_READ 0`. The host judge (`user_judge.rs`) accepts exactly these two lines, once, between the job line and the exit report, and only when it is told the trial is a ready-mode one (`judge_user_trial_as(.., true)`); anywhere else, twice, with another value or after the exit report, the line is one the guest does not write and the trial is inconclusive. The program's own framed output cannot make the line, but **the line is a hint and no proof**: a program running as root can write to the console (process 1's output) itself and give the host the line it wants. Two such lines, or one in a log with no exit report after it, are refused, but a program that writes one and stops the launcher from writing its own is not caught. A host that does not know the line (an older build) reads it as a line the guest does not write, so it never passes an unknown line as a pass.

A program that never says ready is not stopped by the guest. The host's time limit for the prepare ends it (`ready_timeout_secs`, which becomes the prepare's cap; the branch limit is then counted from the save, see "Counting the branch limit from the checkpoint" below), and the error names the key and shows the end of what the program printed.

How the host uses the mode (`crates/hairspring-dhyve`): the target's `checkpoint_at = "ready"` makes `set_up` refuse a base image that lacks both marks of the mode (the launcher's `HS_SEED_READ` and `init`'s `HS_READY_FILE`, read from the image file before any VM starts), writes `hs/ready` (`pipe`) after `hs/cwd` in the archive, counts the branch limit from the checkpoint, gives the prepare `ready_timeout_secs` as its cap, and judges every trial with `judge_user_trial_as(.., true)`. The launcher's failure stages before ready are mapped to errors with a sentence and the end of the program's output (`ready_errors.rs`, never over 500 characters, so the output is not what a server cuts), and `ready_seed.rs` counts the trials that ended with an exit report and never handed the seed over. The input id has a `checkpoint_at=ready` part only in this mode. The stand-in VM program (`dhyve_fake_vmm`) reads `hs/ready` from the image and takes the words `ready_fail=STAGE`, `never_ready`, `seed_read=0` and `no_seed_read_line`, and the `pre_ready_events` file.

Left open for services that start several programs in one guest, without being built: the writer of `ready` and the reader of the seed are any process of the root, the protocol assumes no single child, and the mode file's text can name more modes. Seeded preemption still picks among every task it finds under `/proc` except the launcher's own and kernel threads.

Tested by `tests/test_ready.c`, `tests/test_fields.c`, `tests/test_autogroup.c` and `tests/test_args.c` (the pure parts, and the pipes in a temporary folder), `tests/test_init.py` (the init script against fakes) and the `ready_*` and `autogroup_*` cases of `tests/qemu_boot.py`, which run the real launcher and init in QEMU. QEMU shows that the pieces work in a real Linux kernel. It cannot show that the machine is saved at the right moment, what a restore does to a program that is waiting, that a restored trial repeats exactly, or the effect on the number of different outcomes of a sweep. Only the machine can.

**On the machine.** We ran this image once on one Intel Xeon machine (FreeBSD 15.2, 256 MiB) with small test programs of our own, through a test driver, before `hairspring test` could ask for ready mode:

- A program with four threads and a planted lost update was saved at its `ready`. What it had made before `ready` (random bytes and its process id) was the same in all 54 trials, and each trial read its own seed. 21 of 50 seeds showed the lost update; the correct version showed none in 4 seeds. One seed run ten times and another run five times gave the same report, registers and memory each time, and a second prepare gave the same checkpoint memory.
- Three server processes, each in a session of its own, were saved while they waited for connections on loopback. After the restore they served four connections, with a new process for each, and a background process on a timer went on counting. 6 of 12 seeds showed the planted lost update; the correct version showed none in 4 seeds. One seed run four times gave the same result.
- A program that never opened the seed pipe gave `HS_SEED_READ 0`. A memory kill before `ready` ended the prepare with `oom-before-ready`, and no trial ran.
- An ordinary program without ready mode still worked: 50 seeds, each run twice, gave the same result both times, and 5 showed the planted lost update.
- **Autogroups.** Three processes in three sessions, 50 seeds, with autogroups off and then on: the longest unbroken run of one process was 430 steps on average with them off and 270 with them on, so a hold does last longer. The number of seeds that showed the lost update was about the same (36 and 37 of 50), and all 50 orders were different in both. So a seed now has more say over which process runs, but this run does not show that a sweep finds more bugs.

That is one machine, one run and small programs. It says nothing about a large server.

## Fault schedules (experimental)

Experimental, not covered by the support matrix, no results published. Off unless a target of `kind = "compose"` has a `faults` table or
`hairspring test` gets `--faults`; how to use it is in [experimental-compose.md](experimental-compose.md#faults-between-the-services). A schedule is drawn
from the seed (`crates/hairspring-core/src/faults`), and the supervisor in the guest image for several services carries them out
(`guest/dhyve/src/hs_fault_do.c`, with the reader `hs_faults.c` and the clock `hs_fault_run.c`). The guest's part has run in QEMU only, and
the host's part against a stand-in for the VM.

```text
[target.shop.faults]
level = "medium"        # off (the default), low, medium or high
kinds = ["restart", "pause", "cut"]   # the default on dhyve; "kill", "delay", "loss", "clock" and "partition" only when asked for
window_ms = 5000        # time in which faults may be active, 100 to 600000; a backend may allow less
quiet_ms = 2000         # time that must be left after it
start = "test"          # as the test starts; "asked": when the test asks for faults

[target.shop.faults.services]
db = "off"              # a level for one service; the test service is left alone unless it is named here
```

- **The draw.** The same seed, settings, services and links give the same schedule for ever. Services and networks count by their number and order in
  the pack, not by name: adding one, or moving one, changes what every seed draws. Its random numbers are a stream of their own, so
  drawing faults never moves the numbers that pick threads. A level sets how many faults are drawn (1 to 2, 2 to 5, 5 to 12) and how
  often a service is picked. Two faults are never on one target at once, and there is at most one kill. Kinds
  are counted in a fixed order with new ones last, so a new kind leaves the seeds of every target that does not ask for it as they were. For a partition the draw picks two
  services that may be touched and share a network, and one bit of another draw puts each other such service on a side. Two partitions count as one target.
- **Limits.** A fault lasts 1 ms to 1.024 s and ends inside the window; a kill does not end. A delay is 1 to 256 ms, a loss 1% to 50% of
  the packets, a jump of the clock 100 ms to an hour. At most 32 faults, 32 services and 16 networks.
- **The text.** One line for each fault: number, kind, service, network (or `-`), start and length in nanoseconds, amount, and the
  seed of a packet loss. A jump of the clock has `-` for its service too, and its amount, in milliseconds, is below 0 for backwards. A partition has its two groups in place of service and
  network: each is a number with one bit for each service, and the first holds the lowest service. It is filled up with spaces to 4,096 bytes, so its length does not depend on the schedule. There is one way to
  write a schedule; both readers refuse anything else.
- **Backends.** The module belongs to none of them. A backend states which kinds it can carry out and how long a trial has room for (`Carries`);
  settings that ask for more are refused as a whole, with what it can't do and what it can.
- **The clock.** A fault's start is counted from the start of the window. The window's clock stands still while the test wants no
  faults, and every active fault but a kill ends at that moment.
- **A new seed from a later moment.** `Schedule::branched` and `hs_faults_branch` keep the faults that have begun and take the rest from the new seed's
  schedule, numbered on from the highest that stays.
- **Fewer faults.** `reduce` takes faults out for as long as a run says the rest still fails. It first tries all and none, to
  tell a finding that needs a fault from one that does not. A fault keeps its number and its moment, and goes only when a run failed without it. A run without an answer takes none out.
  The result is whole when a run passed with none, and one with each single fault of the rest taken out. `hairspring confirm --needed-faults` uses it
  (`confirm/needed.rs`): every step starts from one save, which was made before any fault and so serves for all of them.
- **Crash texts** are found by the host in the lines of the console (`crash_text` in hairspring-engine), so the guest is the same with and without these checks. What a service
  printed right before its `stop` event, with no line of anybody else in between, may have been printed while it was being killed.
- **In the guest.** A target with faults has the word `schedule` in its archive's `hs/faults`. The supervisor then reads the schedule from the
  fw_cfg file `opt/hs/faults` after the restore; if it is not there, the run stops, and is never taken for a run without faults. A restart kills
  every process of the service (at once; with `init: true` the program first, see below) and starts it later with the files it had changed. A pause freezes them. A cut drops
  every packet between the service and one network, for just as long as it lasts, even if the service is started again meanwhile; its other networks go on. A kill is a restart without the start.
  A delay or a loss is done by the kernel (`sch_netem`) at the bridge's end of the cable, so to packets on their way to the service and not to those it sends. It holds for
  the new cable when the service is started again. The kernel picks the packets to drop from the seed in the schedule (Linux 6.7 or later; with an older one, or one whose version can't be read, the start of a target with faults stops: `faults-kernel`). When a delay ends, what is
  under way still comes, and what is sent then can overtake it. At most 10,000 packets can be under way on one link, and the kernel drops what comes on top: a very fast
  stream can lose packets during a long delay. When a service is started again during a loss, its new link draws from the same seed from the beginning, so the pattern of lost
  packets starts again. It is the same every time.
- **A jump of the clock** (`clock`) sets the wall clock of the whole guest (`clock_settime`) as far from the right time as the plan says, and sets it right
  again at its end, by the distance to the monotonic clock that it had before. After each the supervisor reads both clocks, and stops the run when they are
  not within 10 ms of that (`clock`). The kernel takes no time before the guest's start, so a guest without a date cannot go back: that is looked at when the
  schedule is read (`faults-clock <fault>`). The monotonic clock is not touched, and the supervisor uses no other, so the moments of faults, the
  thread switches and the times of events stay where they are. The step comes from the seed and the moment from the guest's clock, so nothing of the
  host takes part. The kernel may mix a new wall-clock time into its random numbers; that should be the same after each restore of one save. **That a seed
  with this fault repeats has not been shown on dhyve yet.**
- **A partition** is made with the VLANs of the guest's bridges. Each end of a cable at a bridge gets a VLAN for what its service sends and is a member of those whose
  senders it may hear, and one setting of the bridge (`vlan_filtering`) then turns the split on or off at once. Nothing of this is there while no partition is on, so other
  runs are as before. A cable that comes back into its bridge during a partition, because its service was started again or its cut is over, passes nothing
  until it has its side. Failures stop the run with `faults-partition`, and the host looks for that word in the guest image before it starts a target that may have this fault.
  Whoever is in neither group hears both and is heard by both.
- **A cut of a stopped service** takes effect when it is started again: its new link is cut before its program runs.
- **During a pause** the service's health checks wait, since they could only fail: one that is running is thrown away, there is one at once after
  the pause, and the paused time does not count as time since the start. So `unhealthy` never comes from a pause of the service itself. It
  can still come from another service's fault, or from a cut, when the check needs the network.
- **After a cut.** A service that was started during a cut may need up to a second more before it is reached, because its kernel asks for its
  neighbours' addresses once a second.
- **When the test asks** (`hs_fault_do.c`). The first process of the test service's box makes `/dev/hs/faults` and `/dev/hs/faults-done`, both FIFOs, and the supervisor
  opens them before the save. Its one loop wakes when a line is written. It first does what is due, then prints `HS_EVENT .. quiet - -` or `go - -` if that changes
  something, ends the active faults (`off:<n>`), and answers `quiet` once no service that was started again is still being checked. An answer that nobody has read is thrown away at the next
  request. The moment of a request is the test's own, on the guest's clock, so nothing of the host takes part. The host follows the clock of the window through these
  events: a fault that begins while it stands still, or that is still on two seconds later, makes the trial an error.
- **What stops the run**, as an error of the tooling and never as a finding: a schedule that cannot be read (`HS_LAUNCH_FAIL faults-text <line>`), a service or link that does not exist or belongs to the test service itself (`faults-target`), pipes
  that are not there (`faults-pipe`), and a line of the test that is neither `quiet` nor `go` (`faults-ask`).
- **On the host** (`crates/hairspring-dhyve/src/compose_faults.rs`). The save is made with a schedule without faults, the same for every seed; each restore
  gets the schedule of its seed. The settings are part of the input id, of a target with faults only. After a trial the host draws the schedule again and
  compares: each fault has to be reported in the order of the plan, with its own target, and none may be missing or still on when the window is over.
  Before that, none may be missing or still on whose moment was more than two seconds before the guest's last event. A guest whose last event
  comes earlier can't be asked: `HS_EXIT` has no time, so such a fault counts as not reached. A last line without its end is left out. If the guest's words
  don't fit, the trial is an error, whatever else it showed. The trial's kept output has two keys for it (`kept_faults.rs`): `faults`, the plan from the host's own schedule, and
  `events`, up to 512 of the guest's `HS_EVENT` lines and how many more there were. Their times count from the start of the test. Events are kept for every
  Compose target.
- **A new seed in the middle of a trial** (`branch_points = true`). When the supervisor takes a new seed, it reads that seed's schedule too. First it does all that is
  due, then it takes the new one at that same moment (`hs_faults_branch`, on the host `Schedule::branched`): faults that have begun stay with their ends, those that have not are
  dropped, and of the new ones those come that begin later and don't clash with what stays. Their numbers run on from the highest that stays. It says `HS_EVENT .. branch -
  seed:<seed>,at:<ns>`, counted on the clock of the window; `at:-` before the window, `at:end` when the test ended first. Another window or start is `HS_LAUNCH_FAIL faults-next 0`.
  A machine that was saved while it read a schedule would read the end of another one, so it looks at the number before and after, and reads again when that has changed. A machine that
  is asked for a command answers before it reads any schedule.
  The host takes the seeds from its own request and only the moments from the guest. The last seed must have its event. One before it can lack it, when the machine was
  saved again between the look and the event; such a seed changed nothing. Each moment has to fit the host's own clock of the window, and
  at that event no fault whose moment had passed may be missing, and none of a later one may have begun. `faults` in the kept output has
  `seeds` for such a trial: the first seed, and each later one with its moment. With the target's settings that gives the plan again, without the console.
- **A run without the faults.** `--without-faults` keeps the image, the save and the input id of the target and gives the guest a schedule without faults. Its trial
  counts in no rate, and the server refuses figures for one.
- **Events.** `EventLog` reads the guest's `HS_EVENT <seq> <vtime_ns> <kind> <service or link> <detail>` lines. The time is the monotonic clock that programs in the guest
  read. A restart is `stop` and `start`, a kill only `stop`, a pause `pause` and `resume`, a cut `cut` and `heal`, a delay or a loss `delay` or `loss` twice, a jump of the clock `clock` twice and a partition `partition` twice, both with `-` for their service; the detail is `on:` or `off:` and the fault's number. A
  fault of a service that has ended by itself is left out and says `skip:`. After a restart the service's health checks begin again and end with `healthy` or `unhealthy`. `go` is the start of the window
  and `over` its end.
- **An end by itself is never hidden.** Before each fault the supervisor collects what has ended. A service that is still ending when its
  restart or kill comes (its children have to go first, or its memory has to be given back) is told from one that the fault stopped by the status it
  leaves with: any other than a kill is its own. A kill is its own when the kernel's log says that the service's program was killed for memory. Both
  are reported with `HS_SVC_END`, and the fault says `skip:`. When another of its processes was killed for memory, the restart goes on and the
  `HS_SVC_OOM` line is there. With `init: true` a restart or kill kills the program alone; the init collects it, says how it ended and leaves, and the
  other processes go with it, so they can live a moment longer than the program. Another process of the service can kill that program with SIGKILL, so its status
  alone does not tell whose kill it was: just before its own kill the supervisor looks whether all threads of the program are ending already
  (`PF_EXITING`, or a SIGKILL that waits for them), and then it is the program's own end.
- **When the test ends**, a service that is still ending at that moment is not reported: only what had ended by then is.
- **`start`** is said once the program runs. If it cannot be started again, the run stops with an error.

Tested by `crates/hairspring-core/tests/faults.rs` (known answers made by a separate transcription of the plan), `faults_guest.rs` (the host's reader against the
guest's compiled C code, on some 30,000 texts, most of them a little wrong) and `guest/dhyve/tests/test_faults.c`. `tests/fault_fixtures.txt` is read by both sides.

`guest/dhyve/tests/qemu_faults.py` boots the supervisor in QEMU with schedules of its own and with those the host draws for some seeds
(`tests/fault_schedules.txt`, which a host test keeps in step). `tests/fault_consoles.txt` is what the real guest wrote for a schedule with every kind of fault: a host test judges it, and a case of `qemu_faults.py` fails when the guest writes something else. Three cases have a pair of nodes with a planted bug (`programs/hs_leader.c`): a leader that is cut off goes on leading.
They run each seed with all its faults, with the cuts alone, without the cuts, without faults and with the bug mended, and check by the nodes' own words that
two of them led at once only while a long enough cut was active.
QEMU shows that the parts work. It says nothing about dhyve or about whether a run repeats there.

## The FreeBSD binary

The release workflow's `freebsd-x86_64` job cross-builds `hairspring` (with `--features dhyve` and the web interface compiled in) for FreeBSD 15 on x86-64 from the released commit, against a sysroot unpacked from FreeBSD 15.2's `base.txz` after its size and SHA-256 are checked, and attaches `hairspring-freebsd-x86_64` with its `.sha256` to the release; no release is drafted unless this job and the guest-kit job both succeed. Releases from v0.1-RC3 on have both files. The job cannot run the binary; it checks the ELF header and that the web assets are inside. Both jobs can be tried without making a release by running the Release workflow by hand. The Linux and macOS release binaries are built without the `dhyve` feature.

Maintainers: set `KIT_TAG` in `guest/dhyve/get_guest_image.sh` in the commit that is tagged; the release workflow fails before any build if it is empty or differs from the tag (`scripts/check-kit-tag.sh`, tested by `guest/dhyve/tests/test_check_kit_tag.sh`).

`guest/dhyve/tests/test_get_guest_image.sh` runs the script against stand-in archives and a stand-in `fetch` (bad hash, short or truncated file, links, paths that leave the folder, an extra archive member, interrupted download, second run, a reused folder, locks, signals, a full disk). These tests use stand-ins and are not the real run stated on the user page under "Setting up a machine".

## Building the guest image

`guest/dhyve/build_image.sh --base BASE.cpio --cc x86_64-linux-musl-gcc --out DIR` compiles
the launcher and the init script with a static x86-64 musl compiler, appends them to the base initial RAM disk with the
small newc writer in `guest/dhyve/tools/cpio_newc.py` (standard library only; byte for byte the same archive as the
earlier tool, which `guest/dhyve/tests/test_cpio_newc.py` checks when `HS_REFERENCE_CPIO_TOOL` names it), and writes
`MANIFEST.txt`. `--features` is `both` (default), `1a` or `1b`. `--launch-off LIST` (`rng`, `phase`, `preempt`, `all`) is
for a control run only: it builds the launcher with those mechanisms off, records `launch-off:` in the manifest, and the
image says so on the console, so a run prints the `TEST IMAGE:` line and a normal run can never be a control by mistake.
`guest/dhyve/tests/qemu_e2e.py` builds a target image with the backend's own code (`dhyve-user-tool`, built with the
`driver` feature), boots it in QEMU and judges the real console log with the backend's own judge. It tests function only,
not dhyve, and skips with a message naming what is missing when QEMU, a kernel, a base image or a compiler is absent.

## Several services in one guest

### Experimental, not covered by the support matrix, no results published

For targets of `kind = "compose"`. One guest runs all services of a Docker Compose project, each in a box of its own, and one of them is
the test. This part describes the guest's side: `hs-supervise` (`guest/dhyve/src/hs_supervise.c` and the files beside it), its image and
its tests. It has run in QEMU only. That shows that it works; it says nothing about whether a run repeats, and it has not been run on
dhyve yet.

**The image.** `initrd-compose.cpio` is the ordinary image followed by one more archive: `hs-supervise`, the name `hs-launch` as a link
to it (so the two init scripts stay as they are), and six modules of the pinned kernel, still compressed: `veth`, `bridge`, `stp`, `llc`,
`overlay` and `sch_netem`. The kernel unpacks them and checks their signatures. The ordinary image doesn't change, so neither do the
input ids and seeds of other targets. There are two ways to make it:

- `build_image.sh --compose MODULES`, where MODULES is a folder with the six `.ko.zst` files. Each is checked against its SHA-256.
- `get_guest_image.sh --compose --compose-kit DIR`, which also downloads Ubuntu's `linux-modules-6.17.0-42-generic` package (42 MB,
  GPL-2.0) and takes only these six files out of it. DIR is the folder `compose-kit` that `build_kit.sh --compose` writes. Without
  `--compose` the script neither shows nor downloads any of this. It can be added to a finished image folder later.

The Compose kit is an archive of its own, so that the guest kit keeps its bytes and its pin. **No release has it yet.** Its pins in
`get_guest_image.sh` (`COMPOSE_KIT_ARCHIVE_BYTES`, `COMPOSE_KIT_ARCHIVE_SHA256`, `COMPOSE_BYTES`, `COMPOSE_SHA256`) are empty, and until they are filled in
the script refuses `--compose` without `--compose-kit`, and says that the image it makes has no pin. The release workflow builds the kit
each time and attaches it only when all four are set and match (`scripts/stage-compose-kit.sh`, tested by
`guest/dhyve/tests/test_stage_compose_kit.sh`). They change with every change to `hs-supervise`.

**What it reads.** The host adds one archive for the target: `hs/plan.txt` (the services, one key to a line; `hs_plan.h` has the format and
the limits), `hs/ready` with the word `compose`, `hs/tree` with the totals to count again, and the files below `hs/root/images`,
`hs/root/binds` and `hs/root/files`.

**A service's box**

| Part | How |
|---|---|
| Files | An overlay of its image (never written) and its own changes. Volumes are shared by the services that name them and start with what the image has at that place. Mounts are made in order of depth |
| Processes | A process namespace of its own. Its first process is the program, or a small init with `init` |
| Network | A network namespace with one cable (`eth0`, `eth1`, ...) for each network of the project. Network n is `10.77.n.0/24`, and service m has the address `.(m+2)` in it. Names are in `/etc/hosts`; there is no name server and no way out |
| Rights | Docker's usual capabilities without `CAP_MKNOD`, and a filter that refuses system calls such as `mount`, `unshare`, `setns`, `bpf`, `keyctl` and `io_uring_setup`. No device works outside a box's own `/dev` |
| Memory | `mem_limit` is the limit of its cgroup. Files are in memory here, so what a service writes counts too, and so does the first content of a volume |
| Processors | One, and the services share it. There is no cgroup controller for it: it would give each service a share of its own, and a thread that is held back would then still run against the other services |

A box reads `cpuset cpu memory pids` in its `cgroup.controllers`, although the guest has only the last two. A Java machine takes no notice of
a memory limit unless all are named, and then makes its heap a quarter of the guest. With this file, Java 17 and 21 read the service's limit
and one processor.

The boxes keep services apart so that they behave as they do in containers. They are not a wall against a hostile image, and the host
treats everything on the console as text that can't be trusted.

**The start.** Services start in the order of `after`. Every service with a health check is checked once a second until its first success; one
without a check counts as up when it has run for a second. A failed check doesn't count during the start period. When all are up, or have ended with 0 where
another service waits for that, the box of the test service is made, and only then `HS_READY` is printed and the machine is saved. The start has fixed
random numbers. After a restore the seed is read, mixed into the kernel's random numbers, and handed to the test service as `HAIRSPRING_SEED`.
From then on one thread of any service may be held back at seeded moments, as with a single program.

**The end.** The trial ends when the test service ends. If another service dies before that, the test goes on, and the host makes the
finding out of `HS_SVC_END`. All processes are killed at the end, and `HS_EXIT` comes last.

**Console lines**, besides those of `hs-launch` (<n> is the service's number in the plan)

| Line | Meaning |
|---|---|
| `HS_SVC <n> <name>` | the service starts |
| `O<n> text`, `E<n> text`; `O<n>+`, `E<n>+` when the line goes on | its output, framed as for one program |
| `H<n> text` | the last output of a failed health check |
| `HS_SVC_CHECK <n> <code>` | its health check gave another code than before; 124: took too long, 125: couldn't be started |
| `HS_SVC_WAIT <n>` | once a minute before the save: the start still waits for it |
| `HS_SVC_END <n> <code>` | it ended by itself; never the test service |
| `HS_SVC_OOM <n> guest` | a process of it was killed because the whole guest was short of memory |
| `HS_SVC_OOM <n> limit <files> <limit>` | a process of it was killed at its own limit. In bytes: its files, read right after the kill, and the limit. At most ten `HS_SVC_OOM` lines for a service before the save and ten after it; the first kill with files above a tenth of the limit is always said |
| `HS_CUT <n> <time_ns>` | its output is cut from here on, except for reports (below) |
| `HS_LOST <n>` | a report of it did not fit the room for reports either, and no more of its output is kept |
| `HS_EVENT <seq> <time_ns> <kind> <n or n/network> <detail>` | something happened after the save: `start`, `end`, `stop`, `cut`, `heal`, `healthy`, `unhealthy` |
| `HS_SVC_FAIL <n> <what> <number>`, then `HS_LAUNCH_FAIL <stage> <number>` | the start failed and no seed was run |

A trial's 512 KiB of console output are shared out when it starts:

- half for the test service. No other service can use it, also when the test leaves it empty;
- a quarter split evenly between the other services. No one else can take a service's part, so one that keeps within it is never cut, however much its neighbours write;
- a quarter for reports and for whoever needs more. Each service, the test too, has 4 KiB of it for reports after a cut, or an even part of 32 KiB when there are more than eight.
  The rest goes to whoever needs more than its own part, in the order in which the supervisor reads the output. With three services beside the test
  that is 112 KiB, and with the test alone all but its room for reports.

The room for reports makes the shared quarter smaller than in earlier images, by 8 KiB for two services and by 32 KiB at most. A service that wrote more than its own part can therefore be cut a little earlier.

What a service gets depends only on what the services wrote and in which order the supervisor read it, never on the host.

A *report* is a line of standard output or standard error that begins, after blanks, with `HAIRSPRING_VIOLATION`, `ANTHILL_VIOLATION` or `HAIRSPRING_EVENT`.
After a cut only reports are kept. A line that the cut falls in is ended there, so that a report after it stands on a line of its own. How a service
ended, its memory kills and the events are lines of the supervisor: they count against no share and come after a cut as well.

An image from before these rules writes `HS_CUT <n>` without a time and keeps nothing after it. The host goes by the form of the line: without the time, the seed has
no answer, whichever service was cut. A host from before these rules does not know the new lines, and gives no answer either.

**Whose memory it was.** The kernel counts how often a service met its own limit, and how many of its processes were killed for whatever
reason. No more kills are called the service's own than times it met its limit; the rest are the guest's. The kernel's log is asked too, because
it says of each kill which it was. When either points at the whole guest, `HS_OOM` is printed at once and the seed has no answer,
whatever the lines of the services say: when a service meets its limit and the guest runs short within the same second, the second kill can be called `limit` too.

**Why the memory line has two numbers.** On an ordinary machine the kernel can write files back to the disk when a service comes near its
limit. Here it can't. A service that keeps many files can so be killed here and not elsewhere, and that must not be reported as its bug. With files above a tenth of the
limit the host gives no answer for the seed. When the files can't be read, the line gives the limit in their place, with the same effect. The number is
taken a moment after the kill: a service that removes its files in that moment can still be blamed wrongly.

**Images that fail here though they run elsewhere.** An image that makes device nodes when it starts (`mknod`) fails. So does a read-only mount on `/etc` without
an empty file `hosts`, `hostname` and `resolv.conf` in it (`HS_SVC_FAIL <n> etc-readonly 30`), and a service whose volumes start with more than
its `mem_limit` (`HS_SVC_FAIL <n> setup-memory 12`).

**The present seed as a file.** Every service sees `/run/hairspring/seed`, in a folder that is mounted read-only on top of whatever the plan puts on `/run`. It holds
the seed in decimal and a newline: `0` until the machine is saved, the trial's seed after the restore, before the test service starts, and the new seed after each
`HS_BRANCH`. The file is replaced and never changed in place, so a reader gets the old seed or the new one, whole; a program that wants to follow a branch
opens it again each time. `HAIRSPRING_SEED` stays the seed the test service was started with. A read-only mount on `/run` must have a folder `hairspring` in it, or
the start fails (`HS_SVC_FAIL <n> run-readonly 30`). `hs-launch` makes the same file for an ordinary target only when its archive holds `hs/branch`, in an image built
with `--branch-points`.

**Branch points (only in an image built with `--branch-points`).** The supervisor looks every 10 ms of guest time at a number the host
gave the machine, as the launcher does, when the target's archive holds `hs/branch`. With a new number it reads the seed again, prints `HS_BRANCH <seed>`, and starts the
kernel's random numbers, the start phase and the seeded holds again from that seed. A target with faults gets that seed's later faults too (see above). Nothing is started again: a service that has read its seed or
drawn its random numbers before keeps them.

**Not done:** a name server, IPv6, a way out to the internet, publishing ports to the host. Restarts, stops and link cuts of a service are in the supervisor,
and only tests use them so far.

**Tests.** `guest/dhyve/tests/run_unit.sh` has the rules without Linux calls. `guest/dhyve/tests/qemu_pack.py` boots a file that
`hairspring compose pack` wrote, with the host's own code to build the image and to judge the console. `guest/dhyve/tests/qemu_compose.py` boots the image with
plans made by hand; it covers the start order, health checks, networks, memory kills, stops and link cuts, attempts to leave a box, the I/O ports after the save, the file with the seed, and with `--postgres`, `--java` and `--go` a small shop with a real
database, the memory limit as Java sees it, and Go programs of 64 and 32 bits. A boot of these has no save and no restore: the trial goes on from `HS_READY`, and time is the computer's own.
`guest/dhyve/tests/qemu_branch.py` does save and restore, by QEMU's own means: two services go on with new random numbers when they are given another seed.

## The program's archive and the memory rule

For a user's program the host appends one archive to the base image (`crates/hairspring-dhyve/src/image.rs`). It is a newc
cpio stream written through `gzip.rs`: a gzip header with no time, name or host byte, deflate level 6 from `miniz_oxide` (pure
Rust, no threads), input fed to the compressor in 64 KiB blocks whatever the size of the writes, and the CRC-32 and length
trailer (the kernel's decoder does not check them: images with a flipped bit booted, so `gunzip` in `gzip.rs` is where they are checked, in tests and the fake VM). `flate2` is not used, because it chooses its engine by the build's features and another crate
in the same build could change it; `gzip.rs` pins the output of a fixed input by hash in its tests, so a new `miniz_oxide`
that changed the bytes would fail there and have to be said in the change log. The kernel unpacks the base, then finds the gzip
stream after it (both need to start at a four-byte aligned place, which `image.rs` pads for).

The archive of a Compose project (`compose_image.rs`) is not compressed (`archive_encoding` is `none`): it is written faster, the guest
has less work, and no compressor can change its bytes. The guest needs more memory while it unpacks it.

The kernel command line has `initramfs_options=size=100%` (`vmargs.rs`): without it the RAM disk that the archive is unpacked
into is half of the memory that the archive does not hold, and a large tree fails with "Initramfs unpacking failed: write error"
before the memory is full. The guest's own `size=60%` remount (`hs_root.c`) comes after the unpack and is unchanged. The option
is in `vm_args_sha256` and so in the input id; `qemu_boot.py` has the same option and a test in `vmargs.rs` checks that.

The rule for what fits is in one place, `crates/hairspring-dhyve/src/shape.rs` (`TreeLimits`):

- the tree (bytes in whole pages, as the guest recounts) at most `(memory_mib - 64) / 2` MiB;
- entries at most 15,000 for every 256 MiB;
- tree + archive (compressed for a program, not for a Compose project) + `unpack_reserve_bytes(memory_mib, entries)` at most the memory, where the reserve is
  `88 MiB + ceil(memory_mib / 20) MiB + 3 KiB for each entry`. The doc comment on `unpack_reserve_bytes` has the four single-file
  measurements it was fitted to (a tree of random bytes, which does not compress, under QEMU with the real guest kernel) and what
  the per-entry term was fitted to: a folder of the most entries with 255-character names and random bytes. `qemu_e2e.py` has
  that case (`test_a_tree_of_most_entries_with_255_character_names...`, at 256, 320, 512, 1024, 1280, 1536, 1664, 2048 and 3072 MiB; above 2048 the test
  boots a machine laid out as `bhyve` lays it out: one block of memory, with the archive below 2 GiB).

`write_room_bytes` (same file) estimates what is left to write: 60% of what the guest sees, less the tree and about 3 MiB of the
guest's own files; a run prints it at its start (`dhyve room:`) and the refusal gives it for the memory it suggests.

A guest that stops with "System is deadlocked on memory" or "Out of memory" while it unpacks is reported by `prepare_logs.rs` as a
root filesystem problem with a larger `memory_mib` suggested, not as a guest image that cannot run programs. Any other kernel panic (for
example "Unable to mount root fs" or "No working init found") is reported as a kernel panic with a base image that may be broken, and
no memory is suggested.

`walk_for` (`rootwalk.rs`) checks the first two before anything is read, with no archive, and a refusal there says the files need
at least some `memory_mib`. `build_image` makes the archive and then checks all three with its real size, and removes the image
when they fail, with a refusal that names the smallest `memory_mib` that would do or says that none does. This is before any VM
starts. The guest's own recount of `hs/root` against `hs/tree` stays, so a tree that was not unpacked whole is never run. The
reserve was fitted under QEMU. One run on one real machine at these limits (real files at the limit at all four sizes, and the worst case
at 256, 1536 and 2048 MiB) unpacked, ran and repeated; another machine or guest kernel may still need a different reserve.

## The session driver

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
- the `vmm` module is gone, is not the one the session started with or is of a version that cannot be told, before the prepare or before a restore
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
one is not. `--deadline-secs` is seconds from its own start, so the caller hands in what is left of the session's
time. Every summary says whether the stand-in programs are built in (`fake_vmm`), a build that has them refuses to run
without `--allow-fake` and runs no machine check, and `--build-info` prints only that. It is not built by a default `cargo
build` or by any release: it needs the `driver` feature. It runs the backend's own prepare, restore and judging functions in
its own loop and not through the engine's `run`.

### Counting the branch limit from the checkpoint (experimental)

Normally the branch limit is a count from power-on, for the prepare and for every restore, so a program whose start takes
a large share of it leaves a trial little to use. `dhyve-session-driver --limit-from-checkpoint [--prepare-cap SECS]`
(the plain session only) counts it the other way:

- the prepare is started with no `deterministic.max_branches` option, so it is bounded by its time limit and by the size of
  its log, not by a count. `--prepare-cap` sets that time limit, from 1 to 3,600 seconds, in place of the default for the
  memory (420 seconds at 256 MiB);
- each restore is given the checkpoint's own count plus the target's `branch_limit` as its limit. A checkpoint taken at
  20,000,000,000 branches with the default budget gives 24,000,000,000. The VM counts its branches in 64 bits and the limit
  is an absolute count, so the checkpoint's count is not set back to zero (that would turn the guest's clock back). A count
  that would take the sum past 2^64 is an error and never wraps;
- the director's answer to the resume and the reading of the end of the log use the same number, and the allow list refuses a
  start of this kind that leaves the limit out, gives the old one, or is one off;
- the input id gains a part, `branch_limit_from=checkpoint`, in this mode only, so no earlier id changes. It does not
  depend on the prepare: the id is made with a checkpoint count of zero.

`prepare.json` then says `limit_from`, `trial_branch_limit` and `prepare_cap_secs`. Counted from power-on (the default)
this mode changes no argument list, input id or record. A trial's budget is still at most 2^32
branches, because the VM's countdown to the limit is 32 bits wide; a longer budget would need a change to the patch.

We ran this mode on one Intel Xeon machine, at 256 MiB, with a small test server that does a fixed amount of work before it is
ready. Starts of 6,000,000,000 and 18,000,000,000 branches passed 2^32 with no limit, and the prepare took about 210 and 360
seconds. Twelve seeds, each run twice from every checkpoint, gave the same report, registers and memory. Three prepares of the
shorter start gave the same checkpoint memory. A seed took about 1.8 seconds after either start. A program that loops for ever
ended as inconclusive at exactly the checkpoint's count plus the limit. That is one machine and one program: it does not say
that the long start of another program gives the same checkpoint each time.

## The chained run (experimental)

`dhyve-session-driver --chain --control N --other M [--job J]` runs one prepare, then one restore of it (the slice) that
is resumed and left to run to the guest's second stop, is checkpointed there (c2) and is shut down, then `N` control
restores of c2 and `M` restores of c2 given another seed file, all controls first. The job value `J` (default 2) is the
same in every run, so the six input files differ between the two groups only in the seed. The VM must stop a second
time with `stop_seq` one past the restore's: any other value gets no checkpoint and no shutdown. Nothing about this has
been run on a real machine; the fake VM programs encode this reading of the source and nothing measured, so a pass
against them is consistent with that reading and says nothing about a real machine.

The slice has its deadlines enforced in order: 70 seconds from the start of its VM program to the second stop, then the
checkpoint command and the wait for its three files together within 120 seconds, then the held check and the shutdown,
with 200 seconds as a backstop. A chain asks for at most twelve restores of c2 (fourteen starts with the prepare and the
slice) and the job value 2 or 3; any other plan starts nothing (`END:PLAN`). A VM with no second stop at 70 seconds is closed at that
limit and ends the session (`END:CHAIN-FAIL`). A kill at the backstop ends it as `END:CHAIN-CAP`, and a kill that lands
while the checkpoint command is running is recorded as its own reason (`CHAIN-INFRA:cap reached during R6`): c2's files
may be partial, they are left where they are, no restore of them is ever started, and a second checkpoint into that
directory is refused because its `boot` file is there.

The other ends: `END:C2-CHECK` (c2's memory file is not the size of c1's, its `memsize` differs, or it was not made by the
version of the module that made c1), `END:C2-CHANGED` (c2's files changed after it was taken, found before the next restore),
`END:CKPT-CHANGED` (c1's files changed), `END:REPREPARE` (a third checkpoint was asked for), `END:CHAIN-FAIL` (any other
fault of the slice) and `END:WCAP` (a run could not end by the deadline; the slice is sized at 575 seconds (its worst of 275 plus 300 of host steps before it starts), a restore
at 95). c1's files are read again before each restore of c2 by default. The sizes of c2's other two files are recorded
and gate nothing.

Readings of these records that need stating: a VM that was sent the shutdown and is still there at the cap is
`CHAIN-INFRA:shutdown failed`, not the cap; "during R6" covers the checkpoint command and the wait for its files; every
refusal of the slice's checkpoint command, whatever its cause, is `END:REPREPARE`; c1's change found before the slice
carries the label `CHAIN-INFRA:c1 changed`; a VM ended by status 4 and one ended by signal 13 after a stop into a closed
socket are both a missing serial log, told apart only by how the VM ended. A summary and a `chain` record are written under `<state>/records`.

## The crash-point run (experimental)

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
run on a real machine; the fake VM programs encode this reading of the source, so a pass against them says nothing about a real machine.

## Testing it on any machine

`cargo test -p hairspring-dhyve` runs the run path against a fake `bhyve`, `bhyvectl`, `env`, `kldstat` and `cpuset` (one small program started
through links) that speaks the control protocol and can be scripted to misbehave: a stale stop sequence, a dropped
socket, a name that already exists, a resume that is not taken, a stop after the resume, a VM that does not go when it
is destroyed, a VM that ignores SIGTERM, a destroy that never answers, a module that is not loaded, a panic, a log
that grows past its bound, and more. Those tests show how this crate reacts to each scripted case. They say nothing about a real VM.

## For maintainers of the dhyve kit

These three sections moved here from `packaging/dhyve/README.md`, which is for people setting up a machine.

### Maintainers: making the patch

`dhyve-make-patch.sh [--exclude FILE] [--replace-pin] --src-sha256 HEX REPO BASE_REF PORT_REF OUTDIR` makes `dhyve-port.patch` and `dhyve.pin` from a
git repository that holds the release source (`BASE_REF`) and our port (`PORT_REF`). It is not part of a tester's install. The
output is the same for the same input: files in path order, a plain unified diff with no dates or object names. It refuses a
deleted file, a mode change, an executable, a binary file and any path outside letters, digits and `. _ / + -`, and it never
overwrites an output file with different content. It does not read the repository's own settings (`.git/config`,
`.git/info/attributes`, `diff.orderFile` and so on). It prints the name of every file it leaves out. An existing `dhyve.pin` with
`BUILT` lines is replaced only with `--replace-pin`, and the `BUILT` lines are kept and named. `patch-exclude.txt` lists what is left out. 

`dhyve-make-notices.sh PIN TREE` prints the licence texts and every copyright line of the FreeBSD files the patch modifies,
read from the pinned source (each file is checked against its `BASE` hash first). Its output is the generated section of
`THIRD-PARTY.md`; `dhyve-make-notices.sh --check THIRD-PARTY.md PIN TREE` says whether the file still holds exactly that section.

### What the machine runs showed

On one machine (see [What has and has not been tried](../packaging/dhyve/README.md#what-has-and-has-not-been-tried)), an earlier run used an account in `wheel` with `sudo`: the check, the dry
run, the real set-up (twice; the second run changed nothing), the settings file, the load, `hairspring doctor`, one short
sweep as `NAME` (not root), unload, load and unload again, the removal, and a comparison of the machine with a record taken
before. A later run did the path above from an account that is not in `wheel`, with the administrator steps done from another
login, and one restart with the module loaded. `NAME` ran `bhyve` and `bhyvectl` without `sudo`. AMD was not tried.

### Tests

`sh packaging/dhyve/test/test-dhyve.sh` runs all of the above with fake commands on `PATH` and temporary roots. It needs git,
patch and a SHA-256 tool, makes its own synthetic source trees, patches and repositories, and touches nothing outside its temporary directory. `TEST_SH` picks
the shell (`sh`, `dash` and `bash` all pass), and `PARTS` runs some parts only (`tree`, `host`, `module`, `remove`). A shell
started in the background ignores SIGINT, so the INT rows of the interrupted-run tests are skipped there, with a note. It does not show that anything works on FreeBSD.
