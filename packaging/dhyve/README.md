# Setting up a machine for the dhyve backend

## Experimental, not covered by the support matrix, no results published

This page is for you if you have a spare bare-metal Intel machine and want to run a Linux program of your own, repeatably,
under Hairspring. It's the one ordered path from a bare FreeBSD machine to a first run of an example program with a planted
race, where some seeds may fail. [The reference](../../docs/experimental-dhyve-backend.md) says what the backend does and
doesn't do. Nothing here is covered by the [support matrix](../../docs/support-matrix.md), and a run on a machine set up this
way doesn't back any claim about a language or a program. Further down you'll find
[what has and has not been tried](#what-has-and-has-not-been-tried) and [words used here](#words-used-here).

## Read this first: which release you need

> You need **v0.1-RC3 or later**. Steps 2 and 8 download three files from a release: `hairspring-freebsd-x86_64` (the FreeBSD
> `hairspring` program), `hairspring-dhyve-guest-kit.tar.gz` (the guest kit) and `hairspring-src.tar.gz` (the source, which
> holds the scripts). Releases up to v0.1-RC2 don't have them. `TAG` in the addresses below means the release you're using, for
> example `v0.1-RC3`. For v0.1-RC3, follow this page and not the copy inside its source archive: the steps are the same, but this one corrects several
> places where a new tester could get stuck. For a later release, use the copy that comes with it.
>
> We've followed the copy of this page inside v0.1-RC3, with a new account and the public downloads, on one machine that already
> had an earlier set-up, so we used our own folders. Steps 1 to 14 and the unload (step 16) worked. We then loaded the module a
> second time, repeated the same failing seed and unloaded again, and the machine was as before apart from the new account and
> folders the walk made. We haven't done the restart step, and the commands corrected since (steps 3, 7, 8, 13 and 14) haven't
> been run on FreeBSD in their new form. We haven't followed the page on a clean machine with the default folders. See
> [what has and has not been tried](#what-has-and-has-not-been-tried).

## What it gives you

Your **unmodified Linux program** runs inside a small virtual machine on a **FreeBSD** host. The program is a Linux program
and the host is FreeBSD. A seed picks the random numbers, the start timing and the points where the program's threads are
switched, all on **one CPU core inside the machine**. So the same seed gives the same run, as long as the guest image, the
program and the Hairspring build stay the same. You try many seeds and look for the ones on which your program fails. This is
an alternative to the `process` backend (Hermit, on Linux), not a replacement for it. We haven't proven anything about any
language or program.

## What you need

- A **dedicated, bare-metal Intel x86-64 machine** that you can reboot, with FreeBSD **15.2-RELEASE** installed. The scripts
  refuse FreeBSD 14.x, 15.0 and 15.1. It can't be a cloud virtual machine (no nesting), and it shouldn't be a machine other
  people use.
- A CPU with VT-x, EPT and unrestricted guest, and at least 4 logical CPUs. We haven't tried AMD.
- The base system's `cc`, `make`, `patch`, `fetch` and `tar`. You don't need any packages or a Rust toolchain.
- Console or rescue access (a screen and keyboard, or a remote console). If the machine doesn't have x2APIC switched on yet, the
  administrator has to edit `/boot/loader.conf` and restart it (see step 7).
- Network access from the machine to github.com, release-assets.githubusercontent.com (where GitHub sends its release downloads),
  download.freebsd.org, launchpad.net and launchpadlibrarian.net. If you use a firewall rule or a proxy allow-list, add all five.
- About 8 GiB of free disk in the ordinary account's home folder, and at least 2 GiB under `/var/db/hs-dhyve`. A larger guest
  memory needs more, and so does `checkpoint_at = "ready"` (see "Before you start").
- An **administrator** login (root, with `su`, or `sudo` if you've installed it) and one **ordinary account** that will run
  Hairspring. Each step below says which one to use. This page calls the ordinary account `NAME`.

## What the module load gives away

We designed it so that `bhyve` and `bhyvectl` run as `NAME` itself, with no `sudo`. That works because, in the source this fork
is built from, `/dev/vmmctl` is `root:wheel` mode 0660, the privilege check there restricts only jails, and each VM device
belongs to the user who created it. It ran that way on the test machine, as an account outside `wheel`.

The cost is that **`NAME` can use the kernel `vmm` interface directly**, and so can any program running as `NAME`. That's
kernel attack surface, and the dhyve module is a modified one that has had no security review. Use a dedicated account on a
machine that nobody else uses or logs in to. This isn't a setup for a shared machine.

`NAME` also owns the state directory. Treat `NAME` as able to affect the whole machine, because it can use the kernel interface
directly. Our aim is that nothing runs as root after the load.

The set-up also changes the interrupt controller mode of the whole machine at every boot (x2APIC, step 8), with or without our
module. It installs a kernel module that you load by hand and that is never loaded at boot.

## What counts as a failure

**Your program is the test.** In a run, exit status 0 means that seed found nothing. A non-zero exit, death by a signal, or a
`HAIRSPRING_VIOLATION:` line in the program's output is a **failure** for that seed. A trial that runs out of time is a hang,
and Hairspring reports it as **inconclusive**, not as a failure. So your program has to check its own result and exit non-zero
when the bug shows. A program that prints errors and still exits 0 never fails, and the page then says `PASSED`. A pass shows
that these seeds gave no failure. It doesn't show that the program is correct.

## Before you start

| Step | Who | What it takes |
|---|---|---|
| 2 Download the release files and the source archive | ordinary user | the FreeBSD program about 36 MB; the guest kit 74,297 bytes; the source archive about 5 MB |
| 5 Download the FreeBSD source | ordinary user | `src.txz`, 229,020,428 bytes; about 8 GiB free in your home folder for source, build and image; the administrator's copy in `/root` needs a few MB more |
| 5 Unpack and patch the source | ordinary user | under 2 minutes on the test machine |
| 6 Build | ordinary user | about 1 to 3 minutes |
| 10 Guest image | ordinary user | two downloads from Ubuntu's archive, 16,039,826 and 1,008,874 bytes; a few seconds to a minute |
| 13 and 14 Runs | ordinary user | one seed alone takes about 2 to 3 minutes; a sweep of 50 seeds took 5 minutes |
| State folder | administrator | at least 2 GiB free under `/var/db/hs-dhyve` (`dhyve-host-check.sh --state` checks it); a target with `memory_mib` above 768 needs more: twice its memory plus 272 MiB plus its image, about 2.7 GiB at 1024 and 5.2 GiB at 2048 (`--state DIR --memory MIB` checks it); a target with `checkpoint_at = "ready"` needs room for a larger log, 256 MiB for every 150 seconds of `ready_timeout_secs` (so a little over 2 GiB in all at the defaults), which the script does not count but the run checks before it starts a VM |

These times are upper ranges for slower machines and links. On the one Intel Xeon machine we timed, with a fast link and the guest at
its default memory of 256 MiB, the release downloads took 3 seconds, the FreeBSD source about 30 seconds, the build 70 seconds and the
image 3 seconds. Yours will differ. On the same machine a prepare took about two and a half minutes at 512, 1024 and 2048 MiB too. A single seed is slow because of the **prepare**.
Before the first trial, the run boots the guest, stops it and takes a checkpoint. Every `hairspring test` command does this
again, because it keeps nothing between commands. That's most of the 2 to 3 minutes, and the run prints nothing while it
waits. After the prepare, each seed takes about three seconds at the default memory, so a sweep of many seeds costs only one prepare.

## The path, step by step

Every command is `sh`. Each block says above it who runs it. Replace `TAG` and `NAME`. Each script prints what it did and
stops at the first problem.

**Open a root shell first** (`su -`, or `sudo -i` if you have `sudo`), then type `sh`, and do every administrator step in
that one shell. `sudo` before single commands does not work for these steps: the `cd` and `umask` would be lost.

**Already have an earlier set-up on this machine?** The scripts' default folders are `/opt/hs-dhyve` and `/var/db/hs-dhyve`, and
`dhyve-host-setup.sh` stops if the state folder exists with a different owner or mode. You have two choices. Either take the old
set-up out first (see "Removing it again"), or give every script its own folders. Only one `vmm` module can be loaded at a time, so
unload the earlier set-up's module first, with its own scripts and `--prefix`. Then add or change `--prefix /opt/hs-dhyve-new --state
/var/db/hs-dhyve-new` (any two new absolute paths) on `dhyve-host-setup.sh`, `dhyve-host-remove.sh` and `dhyve-write-env.sh`, add
`--prefix` alone to `dhyve-module.sh load` and `unload`, and use the new state folder wherever the page says
`/var/db/hs-dhyve` (including `dhyve-host-check.sh --state`) and the new prefix wherever it says `/opt/hs-dhyve`. We tried the install, load and settings
this way, not the unload or removal. We haven't followed the page with the default folders on such a machine.

**1. Make the account. (administrator)**

```
pw useradd -n NAME -m -M 0700 -s /bin/sh -w no
```

This makes an ordinary account with a private home folder, no password and no group but its own. To work as it, from the root
shell, type `su - NAME`; type `exit` to come back to root. Do steps 2 to 7 in a shell of that account.

**2. Download the release files and the source archive. (ordinary user)**

```
mkdir -p ~/hs/in && cd ~/hs/in
R=https://github.com/spiculedata/hairspring/releases/download/TAG
fetch $R/hairspring-freebsd-x86_64 $R/hairspring-freebsd-x86_64.sha256
fetch $R/hairspring-dhyve-guest-kit.tar.gz $R/hairspring-dhyve-guest-kit.tar.gz.sha256
fetch $R/hairspring-src.tar.gz $R/hairspring-src.tar.gz.sha256
```

**3. Check them. (ordinary user)** FreeBSD's `sha256` has no `-c` option. `sha256 -q FILE` prints only the hash, which must be
the first word of the `.sha256` file. The block starts with `cd`, so you can run it from any shell of the ordinary account:

```
cd ~/hs/in
for f in hairspring-freebsd-x86_64 hairspring-dhyve-guest-kit.tar.gz hairspring-src.tar.gz; do
  if [ ! -f "$f" ] || [ ! -f "$f.sha256" ]; then echo "MISSING $f"; continue; fi
  want=$(cut -d' ' -f1 $f.sha256)
  if [ -n "$want" ] && [ "$(sha256 -q $f)" = "$want" ]; then echo "OK $f"; else echo "DIFFERENT $f"; fi
done
sha256 -q hairspring-src.tar.gz
```

All three must say `OK`. `MISSING` means a file or its `.sha256` file isn't in `~/hs/in`: repeat step 2. `DIFFERENT` means
the file isn't what its `.sha256` file says. Stop: delete that file and download it again, and if it is still different open an
issue (see "If something goes wrong"). Write down the number the last command prints: the administrator compares it in step 8.

The `.sha256` files come from the same release page as the files themselves. So this check tells you that a download wasn't
damaged on its way to you, and that the administrator in step 8 gets the same archive. It can't tell you that the release itself
is what its authors meant.

**4. Unpack the source and the kit, and put the program on your path. (ordinary user)** The source archive has one top folder,
`hairspring`. The kit has no top folder, so unpack it into a folder of its own:

```
cd ~/hs
tar -xzf in/hairspring-src.tar.gz
mkdir kit && tar -xzf in/hairspring-dhyve-guest-kit.tar.gz -C kit
mkdir -p ~/bin && cp in/hairspring-freebsd-x86_64 ~/bin/hairspring && chmod 755 ~/bin/hairspring
PATH=$HOME/bin:$PATH; export PATH
hairspring --version
```

The version line ends with the short commit and its date in brackets, as the release notes say. Put the `PATH` line in `~/.profile` too, or repeat it in each new shell. The kit holds the guest's programs and an example
(`lost-update`, `lost-update.c` and `hairspring.toml`, used in step 13). The source holds the scripts, under
`~/hs/hairspring/packaging/dhyve` and `~/hs/hairspring/guest/dhyve`. Use the source **archive**, not a `git clone`: the archive
is the tagged commit exactly (the release workflow makes it with `git archive`), and root checks its hash in step 8.

**5. Get the FreeBSD source and make the patched tree. (ordinary user)**

```
cd ~/hs/in
R=https://download.freebsd.org/releases/amd64/15.2-RELEASE
fetch $R/MANIFEST $R/src.txz
sha256 -q src.txz
awk '$1 == "src.txz" { print $2 }' MANIFEST
mkdir ~/hs/src && tar -xf src.txz -C ~/hs/src
cd ~/hs/hairspring/packaging/dhyve
sh dhyve-make-tree.sh --src-txz ~/hs/in/src.txz dhyve.pin ~/hs/src/usr/src
```

The two numbers must be equal. If they are not, stop: delete `src.txz` and fetch it again, and if it is still different open an
issue. `dhyve-make-tree.sh` checks the archive again against `SRC_TXZ_SHA256` in `dhyve.pin`, checks
the patch and every file it changes, and applies it. Near the end it prints `ok: patched ...; every file matches the pin`. Its last lines say that it does **not** check the release files
the patch leaves alone: that is why the archive's hash matters.

**6. Build. (ordinary user)** The build installs nothing and refuses to run as root.

```
cd ~/hs/hairspring/packaging/dhyve
sh dhyve-build.sh ~/hs/src/usr/src ~/hs/build
```

It prints the compiler and each file's hash, and `MATCH the recorded hash` or `DIFFERENT` for each of the five files. A
difference is not an error here, but the administrator will not install a file that differs (step 8). If the build stops with an
error, stop there and open an issue (see "If something goes wrong").

**7. Check the machine. (ordinary user)** Read only. Give no `--state` yet: the state folder does not exist before step 8,
and the option then fails with `is not a directory`.

```
cd ~/hs/hairspring/packaging/dhyve
sh dhyve-host-check.sh
```

Every line should say `PASS`, except `NOTE  state  free space not checked (give --state DIR)`, which is what you get with no
`--state`, and, on a machine where x2APIC is not on yet, the `x2apic` line, which says `FAIL`. A `FAIL` on any other line names what
to fix. A `FAIL` on `vt-x` is a firmware setting (VT-x, and EPT where the firmware has it, must be on); nothing here changes it.
What `dhyve-host-setup.sh` does is listed as item 4 of the reference list further down this page.

**If the `x2apic` line says `FAIL`, that is a job for the administrator, and it needs a restart.** The module needs
`hw.apic.x2apic_mode` to be 1, and that setting changes the interrupt mode of the whole machine at every boot, with or without our
module. The best time is now, before step 8. As the administrator, in the root shell, with console or rescue access:

<!-- loader-conf:begin -->
```
cp -n /boot/loader.conf /boot/loader.conf.orig
printf '\nhw.apic.x2apic_mode="1"\n' >> /boot/loader.conf
tail -n 3 /boot/loader.conf
```
<!-- loader-conf:end -->

The first command keeps a copy, and `-n` stops it from replacing a copy you already have. If `loader.conf.orig` was already
there, it may be older than your current file: make a copy under another name. The second command starts with a newline on
purpose: if the file has no final newline, a plain `echo >>` would join the setting to the last line. If `/boot/loader.conf`
doesn't exist, the second command makes it. `tail` shows the end of the file: the setting must stand alone on its own line.

Restart only if the setting stands alone on its line and your console or rescue access works:

```
shutdown -r now
```

If the machine doesn't start, use that access to put `/boot/loader.conf.orig` back, or delete the added line if there was no file
before. The restart ends every shell, so afterwards open a root shell
(`su -`, then `sh`) and a shell of the ordinary account again, and put the `PATH` line from step 4 back if it isn't in `~/.profile`.
Nothing you made in steps 1 to 6 is lost: the account, the downloads, the source and the build all stay. Then run step 7 again;
the `x2apic` line should now say `PASS`.

**8. Make a root-owned copy, check it, install. (administrator, in the root shell)** This step needs **two terminals**: the root
shell, where you type everything below, and a shell of the ordinary account (`su - NAME`) that you keep open for the number you wrote
down in step 3. In the root shell `~` is `/root`, so never type an ordinary account's `~/hs` path there. The commands below assume the ordinary
account's home folder is `/home/NAME`; if yours is elsewhere, change the path in the copy loop. The scripts that root runs, and the files
that go into the kernel, must not be ones the ordinary account can change while root is reading them. So root works from its
own copy, in a folder only root can enter (`/root`, not `/var/tmp`, which anyone can write to):

```
umask 077
mkdir /root/hs-root
cd /root/hs-root
```

If `mkdir` says the folder exists, stop and look at who made it. If it is yours from an earlier try, `rm -r /root/hs-root` and start step 8 again. Then fetch the source archive again, as root, and check it:

```
R=https://github.com/spiculedata/hairspring/releases/download/TAG
fetch $R/hairspring-src.tar.gz $R/hairspring-src.tar.gz.sha256
sha256 -q hairspring-src.tar.gz
cut -d' ' -f1 hairspring-src.tar.gz.sha256
```

The two numbers must be equal, and equal to the number the ordinary user wrote down in step 3. If not, stop. Then unpack it,
copy the five built files into root's folder, write the build record from the pin, and check the copies, never the originals,
against the `BUILT` lines of the pin in root's own copy of the source:

<!-- root-check:begin -->
```
tar -xzf hairspring-src.tar.gz
mkdir build build/bin build/lib
bad=0
for f in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
  if [ -f /home/NAME/hs/build/$f ] && [ ! -L /home/NAME/hs/build/$f ]; then cp /home/NAME/hs/build/$f build/$f; else echo "COPY FAILED $f"; bad=1; fi
done
awk '$1 == "BUILT" { print "sha256", $2, $3 }' hairspring/packaging/dhyve/dhyve.pin > build/build.manifest
for f in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
  h=$(awk -v n="${f##*/}" '$1 == "BUILT" && $3 == n { print $2 }' hairspring/packaging/dhyve/dhyve.pin)
  s=$(sha256 -q "build/$f" 2>/dev/null)
  if [ -n "$h" ] && [ -f "build/$f" ] && [ ! -L "build/$f" ] && [ "$s" = "$h" ]; then echo "SAME $f"; else echo "DIFFERENT $f"; bad=1; fi
done
if [ "$bad" = 0 ]; then echo "CHECK PASSED"; else echo "CHECK FAILED: do not install"; (exit 1); fi
```
<!-- root-check:end -->

All five lines must say `SAME`, and the block must end with `CHECK PASSED` and exit status 0 (`echo $?` shows it). If any line says `DIFFERENT`, or `COPY FAILED` appears, the block ends with `CHECK FAILED: do not install` and status 1. Stop and do not install: `vmm.ko` goes
into the kernel. Files built with an earlier version of `dhyve-build.sh` say `DIFFERENT` for all but `vmm.ko`: the ordinary user then
moves `~/hs/build` and `~/hs/build-obj` away and builds again from step 6 with this version. In any other case open an issue (see
"If something goes wrong").
Otherwise install, from root's copy, never from the ordinary account's folder:

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-host-setup.sh --dry-run --user NAME --from /root/hs-root/build
sh dhyve-host-setup.sh --user NAME --from /root/hs-root/build
```

The dry run lists the changes and makes none. The real run lists them again and asks `Apply step 'install'? [y/N]` and
`Apply step 'state'? [y/N]`; answer `y` to each. It ends with a `Next:` line that lists the later scripts in another order than
this page: follow this page's order. It has made `/opt/hs-dhyve` (root-owned) and `/var/db/hs-dhyve` (owned by `NAME`). A second
run says `nothing to change`. If it exits with status 3, x2APIC is not on yet: do what step 7 says (add the line to
`/boot/loader.conf`, restart), then open a new root shell, type `umask 077` and `cd /root/hs-root/hairspring/packaging/dhyve`, and run
it again.

**9. Load the module. (administrator, in the root shell)** The script checks the machine before it loads anything; a load by
hand does not.

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-module.sh load --user NAME
```

On success it prints `module sha256 ... matches /opt/hs-dhyve/install.manifest`, the `kldload` it ran, `loaded.` and
`/dev/vmmctl and /var/run/bhyve now belong to NAME. NAME can use the kernel vmm interface; use a dedicated account on a
machine nobody else uses.` Then, in a shell of the ordinary account (`su - NAME` first; in the root shell `~` is `/root`), with the state folder
now there:

```
sh ~/hs/hairspring/packaging/dhyve/dhyve-host-check.sh --loaded --state /var/db/hs-dhyve
```

Now `vmm` says `loaded`, a `NOTE  vmmctl` line says the device belongs to `NAME`, and the output ends `No item failed.`

Steps 10 to 14 are done in a shell of the ordinary account (`su - NAME` first; in the root shell `~` is `/root`).

**10. Make the guest image. (ordinary user)** The script downloads two packages from Ubuntu's archive (the kernel and BusyBox,
both GPL-2.0) after you agree, checks their size and SHA-256 before opening them, and builds the image with the kit's
programs. It reads your answer from standard input, so run it from a terminal or answer through a pipe. End of input means no.

```
sh ~/hs/hairspring/guest/dhyve/get_guest_image.sh --out ~/hs/guest --kit ~/hs/kit
```

It lists the two files (name, address, size, licence), prints the kit's notice (what the kit holds, and its licences), then asks
`Download these files? [y/N]`. Anything but
`y` or `yes` prints `Declined. Nothing was downloaded.` and exits 1. `--yes` skips the question. On success it ends:

```
IMAGE-BUILT /home/NAME/hs/guest/image
  HAIRSPRING_DHYVE_KERNEL=/home/NAME/hs/guest/image/vmlinuz-6.17.0-42-generic
  HAIRSPRING_DHYVE_INITRD=/home/NAME/hs/guest/image/initrd-both.cpio
```

**11. Write the settings file. (ordinary user)** The pins in it are computed from the installed files on this machine.

```
sh ~/hs/hairspring/packaging/dhyve/dhyve-write-env.sh --prefix /opt/hs-dhyve --state /var/db/hs-dhyve \
  --kernel $HOME/hs/guest/image/vmlinuz-6.17.0-42-generic --initrd $HOME/hs/guest/image/initrd-both.cpio --out $HOME/hs/env.sh
```

The file has ten `export` lines, in this order (values left out here: the paths you gave, and SHA-256 pins computed from the
installed files):

```
export HAIRSPRING_DHYVE_BHYVE='...'
export HAIRSPRING_DHYVE_BHYVECTL='...'
export HAIRSPRING_DHYVE_LIB='...'
export HAIRSPRING_DHYVE_STATE='...'
export HAIRSPRING_DHYVE_KERNEL='...'
export HAIRSPRING_DHYVE_INITRD='...'
export HAIRSPRING_DHYVE_CORE='...'
export HAIRSPRING_DHYVE_PIN_BHYVE='...'
export HAIRSPRING_DHYVE_PIN_BHYVECTL='...'
export HAIRSPRING_DHYVE_PIN_LIB='...'
```

(We haven't printed this list from a real run.) **Load it in every shell** before `hairspring doctor` or `hairspring test`:

```
. ~/hs/env.sh
```

**12. Check with Hairspring. (ordinary user)** Load the settings file first, as step 11 says. In a new shell the check fails without it.

```
. ~/hs/env.sh
hairspring doctor --backend dhyve
```

With the module loaded it prints one line for each prerequisite (`os`, `cpu`, `module`, `bhyve`, `bhyvectl`, `access` and
`leftovers` say `ok`; `module kind`, `space` and `nmi` are `note` lines) and ends with
`result: ok: prerequisites met; this backend is experimental and its results are unproven. No virtual machine was started, so this does not show that dhyve runs correctly here`
and exit status 0. With the module not loaded it says `FAIL` on `module` and `access`, then `CANNOT RUN`, and exits 4.

**13. First run. (ordinary user)** The kit holds a small Linux program, `lost-update`, with a planted race, its source
(`lost-update.c`) and a ready `hairspring.toml`. Hairspring reads `hairspring.toml` from the current folder (`--config` names
another file), and `rootfs` in it is the folder that holds the program. `command[0]` in it (`/lost-update`) is the program's path inside that
folder. Make that folder, and run from the folder that holds
the file:

```
mkdir ~/hs/try && cd ~/hs/try
cp ~/hs/kit/hairspring.toml .
mkdir rootfs && cp ~/hs/kit/lost-update rootfs/
. ~/hs/env.sh
hairspring test lost-update --sweep --seeds 1001..1051 --budget-secs 400 2>&1 | tee ~/hs/try/step13.txt
```

**Keep the output.** The `tee` saves everything the run prints, including the `dhyve input` line, which goes to the error output and
scrolls away. Step 14 compares against it. (The `2>&1` joins the error output to the normal output so that `tee` sees both. Because
of the pipe, `$?` is `tee`'s status, not Hairspring's.)

The `--budget-secs 400` is there because the default budget (60 seconds) holds only about 20 seeds: give about three seconds
for every seed you ask for at the default memory, and more with a larger one. The run prints `hairspring: sweeping lost-update (seeds 1001..1051)` and nothing else on screen
while it prepares (about two minutes); a `dhyve input NNNNNNNNNNNN` line and the notice that starts `Experimental. In this guest image the seed chooses ...`
go to the error output. Then it runs 50 seeds. If a seed failed, the result is as below (the counts are from one test run with a
different build of the program, and your seeds will differ; the bundle text is cut):

```
hairspring: sweeping lost-update (seeds 1001..1051)
FAILED  lost-update (dhyve)
  exit code 1
  steps (0):
  bundle:
    hairspring-bundle v2
    seed=1003
    build=dhyve-0.1.0
    target=lost-update
    backend=dhyve
    ... (the other lines of the bundle)
  sweep: 50 trials: 42 pass, 8 violation, 0 inconclusive, 0 unusable, 0 infra
  failing seeds: 1003, 1018, 1026, 1034, 1036, 1039, 1042, 1048
  hits: ... (a count of failing seeds out of the rated trials, with an interval)
  bundle written: .hairspring/bundles/lost-update-XXXXXXXX.hairspring  (replay with `hairspring replay .hairspring/bundles/lost-update-XXXXXXXX.hairspring`)
```

The bundle shown is the lowest failing seed's, and a `bundle written` line follows for each failing seed. If no seed failed,
the first line is `PASSED  lost-update  (N steps, 50 trials, T ms)`, then the `sweep:` line, a `hits:` line and no `failing seeds:`
line. Every seed that is not in the failing list passed. `lost-update` exits 1 when a thread's update was lost, and prints
`counter=<n> expected=<m>`; that exit status is what makes the seed a failure. The exit status of `hairspring` (without the `tee` pipe) is 0 when every seed passed, 1 when a seed failed, 2
on an error or a refusal before anything started, and 3 when the run gave no answer for some seed (a hang, a host error, or the
budget ran out before the range was done: `INCONCLUSIVE`). A pass shows that these seeds gave no failure; it does not show that
the program is correct, and a failure says nothing about how often the backend finds bugs.

**The bundle records what the run was made from** (the seed, the build, the target and the input parts) and how it ended. It does not hold the
program. `hairspring replay BUNDLE` prepares the machine from the beginning and runs the seed again, and `hairspring confirm` does more.
An earlier version of this code was run on one FreeBSD 15.2 machine; no results are published.
See "Checking a finding again" in [the reference](../../docs/experimental-dhyve-backend.md#checking-a-finding-again).

If no seed failed, widen the range, for example `--seeds 1001..1201 --budget-secs 800`. If the run is refused, read the reason
first; see "If a run is refused" in [the reference](../../docs/experimental-dhyve-backend.md#if-a-run-is-refused).

**14. Repeat a failing seed, and see why it failed. (ordinary user)** Use a seed from **your own** `failing seeds:` line in
`~/hs/try/step13.txt`, because the numbers in the sample above belong to another run. Take the lowest one (in one run it
was 1005; yours will differ). A single seed
`N` is written `N..N+1`. It prepares again, so it takes the 2 to 3 minutes of one seed:

<!-- repeat-seed:begin -->
```
cd ~/hs/try
. ~/hs/env.sh
SEED=1005   # change this to a seed from your own list
hairspring test lost-update --sweep --seeds $SEED..$((SEED + 1)) 2>&1 | tee ~/hs/try/step14.txt
grep -h 'dhyve input' step13.txt step14.txt
```
<!-- repeat-seed:end -->

It should fail again (`FAILED  lost-update (dhyve)`, `exit code 1`, the bundle text, and one `bundle written` line). The two
`dhyve input` lines from the `grep` must be identical. A seed repeats only with the same guest image, kernel, program, Hairspring
build and settings: do not carry a seed to another image or build.

**Check that the failure is the planted race, and not a mistake in your set-up.** `hairspring test` says only `exit code 1`,
but the program's output is stored with the run, for the web UI and the API. A finding also keeps the guest's console log, in the
state folder, and the program's own text is in it. Only if step 14 said `FAILED`, the newest one is the seed you just ran. If it
said `PASSED`, its log is gone and this shows an older run:

```
f=$(ls -t /var/db/hs-dhyve/runs/*/*/uart.log | head -1)
grep 'counter=' "$f"
```

(Use your own state folder if you gave `--state`.) You should see a line with `counter=` and `expected=`, where `counter` is smaller
than `expected`: updates were lost, which is the planted race. The program's lines start with `O ` in the log, and the program's
exit shows as `HS_EXIT 1 0`. In an earlier run with another build, a failing seed's log read `O counter=733 expected=800`, then
`HS_EXIT 1 0`. We haven't printed one from the v0.1-RC3 run. If there is no `counter=` line, the seed failed for another reason, such as a program that could not
start or an exit that has nothing to do with the race: check `rootfs` and `command` in `hairspring.toml` and the reasons in
[the reference](../../docs/experimental-dhyve-backend.md#if-a-run-is-refused), and open an issue if you can't find it. The kept log holds the last 1 MiB of the console, and a seed that passes keeps none.

When this works, go on to "Next: your own program", after step 16.

**15. After a restart. (administrator, then ordinary user)** The module is never loaded at boot, and a restart removes it and
the hand-over of `/dev/vmmctl` and `/var/run/bhyve`. What was installed stays (`/opt/hs-dhyve`, `/var/db/hs-dhyve`, the
settings file, the guest image, your `~/hs` folder and root's copy in `/root/hs-root`). Right after a restart,
`dhyve-host-check.sh --loaded` says `FAIL  vmm  no vmm module is loaded; run dhyve-module.sh load`, `hairspring doctor
--backend dhyve` says `CANNOT RUN`, and `hairspring test` is refused. As the administrator, in the root shell, load again:

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-module.sh load --user NAME
```

It first says `module.state (loaded) is left from an earlier boot, or the module it describes is no longer loaded. Putting
the paths back and removing it.`, then loads as in step 9. Then, in a shell of the ordinary account:

```
. ~/hs/env.sh
sh ~/hs/hairspring/packaging/dhyve/dhyve-host-check.sh --loaded --state /var/db/hs-dhyve
hairspring doctor --backend dhyve
cd ~/hs/try
SEED=1005   # change this to a seed from your own list
hairspring test lost-update --sweep --seeds $SEED..$((SEED + 1))
```

In our one restart test, a failing seed and a passing seed gave the same results as before. If you removed root's copy, make it again,
with the checks, as in step 8.

**16. Unload. (administrator, in the root shell)**

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-module.sh unload
```

It prints `unloaded vmm and put /dev/vmmctl and /var/run/bhyve back`. The installed files, the state folder and the account
stay. To take them out, see "Removing it again".

## Next: your own program

We've run test programs this way on one machine, with `memory_mib` at 256, 512, 1024 and 2048, at tree limits that were half
of today's. What has been tried above 2048 is in "The guest's memory" in
`docs/experimental-dhyve-backend.md`. We haven't published
results for any program, and we haven't tried a `branch_limit` other than the default, 4,000,000,000. The reference page has the full detail: [Running your own program](../../docs/experimental-dhyve-backend.md#running-your-own-program).

**A. Build your program for Linux, not on the FreeBSD host.** The guest is a Linux x86-64 machine, and FreeBSD's `cc` makes FreeBSD
programs, which the guest can't run. Build on a Linux machine or in a Linux container (we built the example in the kit in
one, with a static musl compiler), then copy the result to the FreeBSD host.

**B. Prefer a static binary.** A static program needs nothing but itself, so `rootfs` is a folder with one file in it. Most
compilers have an option for a static build.

**C. Or bring the program with its libraries, or a container image.** `rootfs` can hold a whole tree: the program, its
dynamic loader and its libraries, at the same paths as on the Linux machine (`ldd` on the Linux machine lists them), or
the files of a container image (`docker export`; see
[Bringing a program from a container image](../../docs/experimental-dhyve-backend.md#bringing-a-program-from-a-container-image)).
If the tree is missing the loader or an interpreter, Hairspring refuses the run before any virtual machine starts and tells
you which one is missing.

**D. Point a target at it.** Make the folder, copy the kit's `hairspring.toml`, and edit it:

```
mkdir -p ~/hs/mine/rootfs && cd ~/hs/mine
cp ~/hs/kit/hairspring.toml .
cp /path/to/myapp rootfs/
```

```toml
[target.myapp]
kind = "process"
backend = "dhyve"
command = ["/myapp"]        # an absolute path inside rootfs; there is no PATH search
rootfs = "rootfs"
trial_timeout_secs = 60     # at most 100, unless HAIRSPRING_DHYVE_MAX_TRIAL_SECS allows more
```

Then `. ~/hs/env.sh` and `hairspring test myapp --sweep --seeds 1..21 --budget-secs 100`.

**E. Know the limits.**

- **Size.** Everything shares the guest's memory: the tree, the program's own memory, `/dev/shm` and whatever the program
  writes. With v0.1-RC3 the tree at the default `memory_mib` of 256 may hold 48 MiB and 15,000 entries; builds after it allow 96
  MiB and 15,000 entries, and about 25 MiB are left to write once it is unpacked. `memory_mib` goes from 256 to 2048 in steps of
  64 (to 3072 in builds after v0.1-RC3), and the reference page has a table for each size (with v0.1-RC3: 112, 240 and 496 MiB at 512, 1024 and 2048; after it: 224,
  480 and 992 MiB, with 30,000, 60,000 and 120,000 entries), with how much room is left. Hairspring compresses the tree, and files
  that do not compress take more memory than files that do. If the tree is too big, Hairspring refuses it before anything starts
  and names the smallest `memory_mib` that would hold the files (once they are packed it may name a larger one, if they do not compress). A run says at its start how much room is left to write. We have run those limits once on one Intel Xeon machine, with a test program and real software files, and all four sizes unpacked, ran and repeated. More memory makes the state
  folder bigger (twice the memory plus 272 MiB plus the image, and never under 2 GiB; more with `checkpoint_at = "ready"`) and each seed slower. On the one machine
  we've timed, a small program run with v0.1-RC3 took about 3 seconds a seed at 256, 6 at 512, 10 at 1024 and 19 at 2048. Builds
  of `main` after v0.1-RC3 check the memory faster: about 2 seconds at 256 and about 6 at 2048. A big tree or more work takes
  longer. Raise `--budget-secs` to match: with v0.1-RC3, the default 60 seconds holds only about three seeds at 2048.
- **A full disk can look like a bug.** The root is a RAM disk, so a program that writes too much sees "no space left on device"
  and may fail for that reason alone. `fsync` does nothing on a RAM disk, so bugs that need a sudden power cut cannot be found.
- **One CPU core**, so bugs that need two cores running at the same moment cannot be found. Loopback networking only,
  everything owned by root, a trial of 100 seconds at most (more only with `HAIRSPRING_DHYVE_MAX_TRIAL_SECS`), hard links counted in full.
- **A program that makes the guest run out of memory** ends the trial as inconclusive, not as a failure.
- **`branch_limit`** (1,000,000,000 to 4,294,967,296; the default is 4,000,000,000) ends a trial that uses it all as
  inconclusive. Raise it only if your trials end that way.
- **A program that takes long to start** (a server, say) can be saved once it is ready with `checkpoint_at = "ready"`, so that
  every seed carries on from there. Experimental; tried with one small Java web server on one machine. See
  [Save the program once it is ready](../../docs/experimental-dhyve-backend.md#save-the-program-once-it-is-ready).

**F. Write a check.** The program is the test (see "What counts as a failure"). Make it do the work and the comparison. Run
the code you care about with several threads, compare the result with what it must be, and exit 1 (or print a line that
starts `HAIRSPRING_VIOLATION:`) when they differ. `lost-update.c` in the kit is the smallest example: it compares a counter with
the number of increments and exits 1 when updates were lost. A program that only crashes on the bug also works, because a
signal is a failure too. A program that hangs is inconclusive, and that isn't a finding.

**G. Read the result.**

- `PASSED` means the seeds you ran gave no failure. It does **not** mean the program is correct or that the bug is absent.
  Try more seeds.
- `FAILED` with a seed means that seed failed. Run it alone to see it again (step 14). The same seed repeats only with the same
  guest image, kernel, program and Hairspring build.
- `INCONCLUSIVE` (exit status 3) means some seeds gave no answer: a hang, an output that could not be used, a host error, or
  the budget ran out.
- A **bundle** is a record of what the run was made from and how it ended. It names the program's files by hash and doesn't hold them.

## Removing everything

To take it all out again (the last two commands are standard FreeBSD and were not run as part of this path): as the
administrator, `sh dhyve-module.sh unload` (step 16), then `dhyve-host-remove.sh` (see "Removing it again" below); then
`pw userdel -n NAME -r` removes the account and its home folder, and `rm -r /root/hs-root` removes root's copy. If you added the
`hw.apic.x2apic_mode` line to `/boot/loader.conf`, the remover tells you about it and leaves it: delete it yourself, and reboot.

## What has and has not been tried

- **Tried:** one Intel Xeon machine, FreeBSD 15.2-RELEASE. The build, set-up, load, image, settings, doctor, sweep, repeat,
  restart and unload steps, with the ordinary steps done by an account that is not in `wheel`, has no `sudo` and no password,
  and the administrator steps done from another login. The FreeBSD source and the two Ubuntu packages were really downloaded.
  The FreeBSD program, the guest kit and the Hairspring source were copied to the machine, not downloaded, because no release
  had them at the time. The example ran as a different build of the same source, with its own configuration file. One restart was done with
  the module loaded; after it the module was loaded again, `hairspring doctor` was ok, and a failing seed and a passing seed gave
  the same results as before the restart. An earlier run used an account in `wheel` with `sudo`.
- **Followed from the public release:** a second run on a machine with a new ordinary account and the public v0.1-RC3 downloads
  (the FreeBSD program, the guest kit and the source archive, with their checksums). It used the copy of this page inside v0.1-RC3,
  not this page, and it did not include the restart step. It used its own folders (`--prefix` and
  `--state`), because that machine already had an earlier set-up. The steps we could run worked: the downloads and their checks,
  the source and the patch, the build, root's own copy and its check, the install, the load, the guest image, the settings file,
  `hairspring doctor`, the sweep in step 13 (which found failing seeds) and the repeat in step 14. The unload (step 16) worked,
  and so did a second load, a repeat of the same failing seed after it and a second unload; the machine was then as before apart
  from the new account and folders the walk made. We haven't done the restart step in that run, and the commands corrected since
  (steps 3, 7, 8, 13 and 14) haven't been run on FreeBSD in their new form.
- **Not tried:** the restart step of the public-release walk; removal beyond a dry run; the page on a clean machine with the default folders; the set-up with `/boot/loader.conf` and a restart done as
  step 7 now describes; other Intel CPU models; **AMD (not tried)**; FreeBSD other than 15.2-RELEASE (14.x, 15.0 and 15.1 are
  refused); building `hairspring` on FreeBSD itself.
- That shows these steps ran on that machine. It says nothing about any program.
- Exit codes, the same in every script in `packaging/dhyve`: 0 done; 1 a check failed or a step was refused; 2 bad command line;
  3 (`dhyve-host-setup.sh` only) the steps finished but x2APIC is not active yet, so add the line, reboot and run it again;
  4 this machine is not one the scripts are for (not Intel x86-64 FreeBSD 15.2-RELEASE); 130 stopped by a signal.
  `get_guest_image.sh` has its own: 1 declined, 2 refused, 3 a check failed, 4 a download failed, 5 a write failed.
- The scripts in `packaging/dhyve` are POSIX `sh`. Each one refuses, with a plain sentence, on anything that is not Intel x86-64
  FreeBSD 15.2-RELEASE. The running kernel (`freebsd-version -r`) decides.

## Licence and credit

The patch is Copyright (c) 2026 dhyve contributors for their files and Spicule Inc. for our changes, over FreeBSD's own files;
it is **our port, not the dhyve authors' release**, they have not reviewed it, and it must not be called dhyve. Licences
and credit: [THIRD-PARTY.md](THIRD-PARTY.md); the patch itself: [patches/README.md](patches/README.md).

## Words used here

- **Host** and **guest**: the FreeBSD machine, and the small Linux virtual machine your program runs in.
- **bhyve**: FreeBSD's own hypervisor. **dhyve**: a fork of it, made to repeat runs; the patch here is our port of it.
- **VT-x, EPT, unrestricted guest**: Intel CPU features that hardware virtualisation needs. Step 7 checks them.
- **x2APIC**: a mode of the CPU's interrupt controller. The module needs it on, which takes one line in `/boot/loader.conf` and a reboot.
- **Kernel module** (`vmm.ko`): code loaded into the running FreeBSD kernel. **`wheel`**: the group whose members may become root with `su`.
- **State folder** (`/var/db/hs-dhyve`): where checkpoints and logs are kept. **Pin**: a SHA-256 hash that a file must match.
- **Guest image**: the guest's kernel and initial RAM disk (step 10). **Guest kit**: an archive of the guest's own programs and an example program.
- **Seed**: a number that picks the random choices of one run. **Sweep**: one command that runs many seeds.
- **Prepare**: before the first trial, the run boots the guest, stops it and takes a checkpoint; each `hairspring test` command does this again.
- **Bundle**: a record of what a failing run was made from and how it ended (see step 13).
- **Inconclusive, unusable, infra** (in a sweep summary): a hang or a run out of time; output that could not be used; an error in the host.

## If something goes wrong

Open an issue at https://github.com/spiculedata/hairspring/issues. Say which step it was, and attach (collect these as the ordinary account, never as root): the whole output of the
command that failed; `freebsd-version -kru` and `uname -a`; the output of `dhyve-host-check.sh --loaded --state /var/db/hs-dhyve`
and of `hairspring doctor --backend dhyve`; `~/hs/build/build.manifest`; `/opt/hs-dhyve/install.manifest`; the `dhyve input`
line of the run; and, for a failing seed, the bundle file from `.hairspring/bundles`. These hold paths, hashes and versions, no
passwords. Do not attach anything else from the machine.

## Reference: what each script does

The numbers below are the scripts' own order; the path above is the order to follow. The first three run as an ordinary user. Each script prints what it does and what it checked; each stops at the first problem.
Scripts that run as root set their own `PATH` and ignore the caller's `ENV`, `CDPATH` and `TMPDIR`.

1. **`dhyve-make-tree.sh [--src-txz FILE] PIN TREE [PATCHDIR]`** (`PIN` is `dhyve.pin`; `TREE` is the unpacked `src/usr/src`; `PATCHDIR` defaults
   to `packaging/dhyve/patches`). Stops at once, changing nothing, if the pin holds no patch hash. Otherwise it finds
   the patch by its hash, checks that the paths the patch names (old and new names) are exactly the paths the pin lists (it
   refuses a rename, a copy, a mode other than 0644, an absolute path and `..`) and that no symbolic link is on the way to any of
   them, checks that every file the patch modifies has the hash of the 15.2-RELEASE source and that no file it
   adds is there, applies the patch to a scratch copy of those files (no fuzz, no merge) and checks the hash of every file the
   patch changes or adds, and only then applies it to `TREE` and checks again. Changes: the files the patch names under `TREE`,
   and a `TREE.manifest` file beside it. Nothing is deleted. With `--src-txz FILE` it checks the archive's SHA-256 against the pin;
   without it, it says that it did not. It also says, in its output and in step 2's, that it does **not** check the release files
   the patch leaves alone but the build compiles (`lib/libuvmem`, `lib/libvmmapi`, `usr.sbin/bhyve`, `usr.sbin/bhyvectl`,
   `sys/modules/vmm` and the kernel sources they use): their hashes are not pinned, so unpack `src.txz` yourself from an archive
   whose hash you checked. A second run finds the tree already made and changes nothing.
2. **`dhyve-build.sh TREE OUT`**. Builds `libuvmem.so.1`, `libvmmapi.so.7`, `bhyve`, `bhyvectl` and `vmm.ko` with the base compiler
   (`bhyve` links `libuvmem`, so it is built first). Changes: files
   under `OUT` and `OUT-obj` (both must not exist or be empty). It installs nothing and refuses to run as root. It checks the
   hash of every patched file before the build and again after it (the tree is not a git checkout, so a stray extra file is
   not seen), and runs `make` with a fixed
   environment (nothing you exported, such as `MAKEFLAGS`, `CC` or `CFLAGS`, reaches it). The programs and libraries are
   compiled with the kernel headers of the patched tree, not with those in `/usr/include`. The script checks this twice:
   before anything is compiled (`... would be compiled with ... Nothing was compiled.`), and after each part, from the
   compiler's own lists of the headers it used (`... was compiled with ...; the build is not usable`). Either message stops
   the build. The lists are in `OUT/logs`. It prints each hash and says MATCH or
   DIFFERENT against the hashes we recorded; a difference is reported and is not an error, because a different compiler or
   patch level can change the bytes. It records the compiler, `freebsd-version` and `kern.version` in `OUT/build.manifest`.
3. **`dhyve-host-check.sh [--state DIR]`**. Read only. Prints PASS, FAIL or NOTE for: VT-x with EPT and unrestricted guest in
   the boot messages, `hw.apic.x2apic_mode` equal to 1, `hw.splitlock_force` equal to 0 (see `dhyve-module.sh` below), at least 4 CPUs, `hwpmc` and `vmm` not loaded, no boot-time load of
   either (in `loader.conf` or `loader.conf.local`), the fixed program paths the backend uses, and free space. With `--loaded` it
   also says who owns `/dev/vmmctl`.
4. **`dhyve-host-setup.sh --user NAME --from OUT`**, as root. Lists every change, then asks before each one; only `y`, `yes`
   and their capitals mean yes, and an empty answer or end of input means no. `--dry-run` lists them and changes nothing (and
   needs no root). It never reboots, never touches firmware settings and never loads a module. Running it twice changes nothing
   the second time. A signal at a prompt stops it cleanly with exit status 130. The changes:
   - never writes, copies or replaces `/boot/loader.conf`. The module needs `hw.apic.x2apic_mode=1`, which **changes the
     interrupt controller mode of the whole machine at every boot, with or without our module**. If it is active
     (`sysctl hw.apic.x2apic_mode` is 1) the script says nothing about it. If not, it prints the exact line to add, names
     the file, says a reboot is needed, does the steps below (none of which needs x2APIC) and then stops with exit status 3 and
     "run this script again after the reboot". If the line is already in the loader files but not yet active it says only
     that a reboot is needed; a value other than 1 in `loader.conf`, `loader.conf.local` or `loader.conf.d` is reported
     for you to change. **Have console or rescue access before you reboot**: a wrong `loader.conf` can stop the machine
     booting, and a copy of the file kept beforehand is the way back;
   - copies the build output into a root-only scratch directory, hashes that copy against `build.manifest`, and installs the
     copy (never the build directory, which you can write to) as root-owned, mode 0555 or 0444 files under `/opt/hs-dhyve`
     (`--prefix` changes it), with `/opt/hs-dhyve/install.manifest` holding their hashes and a `dir` line for each directory this run created (a directory that was already there is not named, so removal never takes it). A link in the build output is refused.
     It refuses if any directory at or above the prefix is not owned by root or can be written by others, and checks every target
     before the first write: a file that exists and is not ours (not the build's own bytes, and not what a valid
     `install.manifest` of ours lists for it) is a refusal that names it, with nothing changed; so is an `install.manifest`
     that this script did not write. A rerun, or an upgrade over our own unchanged files, still works: our own unchanged files are replaced, and nothing else is. Each directory is
     recorded in `install.manifest`: each directory, file hash and the state directory is recorded before it is made, and files are written under a temporary name and renamed, so after a kill `dhyve-host-remove.sh` alone cleans up (run `dhyve-module.sh unload` first if a module was loaded), with two exceptions, each of which it names with what to do. A kill while a file is being written can leave one half-written file named `INS@` followed by letters: delete it, then run the remover again. A kill between making the prefix directory and writing the record leaves a prefix with no record, which you remove yourself with `rmdir`. The same parent check applies to `--state` before anything is created there;
   - creates the state directory `/var/db/hs-dhyve` (`--state`), owned by `NAME`, mode 0700, and records it in `install.manifest` as `state DIR`. A state directory that was already there is not recorded;
   - if an earlier version of these scripts wrote `/usr/local/etc/sudoers.d/hairspring-dhyve`, reports it and, if you say yes,
     moves it to a numbered backup name beside it. This version needs no sudo rule.
5. *(not a root step: `guest/dhyve/get_guest_image.sh` makes the guest kernel and initial RAM disk, see step 10 of the path)*
6. **`dhyve-write-env.sh --prefix DIR --state DIR --kernel FILE --initrd FILE --out FILE [--core N] [--stamp S]`**. Writes the
   settings file the backend reads. The three pins are computed from the files on this machine, never copied from ours: the
   SHA-256 of `bhyve`, of `bhyvectl`, and of the library directory's manifest (one `<sha256>  <name>` line per file, sorted by
   name). It refuses links, missing files (including `libuvmem.so.1` or `libvmmapi.so.7` missing from the library directory), a core outside 1 to 3 and paths with spaces or odd characters. `--core` is the host core the VM is pinned to. Changes: the one
   output file, which is never overwritten if it differs. Load it with `. FILE`.
7. **`dhyve-module.sh load --user NAME`** (and `unload`), as root. `load` refuses, changing nothing, if the stock `vmm` or
   `hwpmc` is loaded, if a virtual machine exists, if `hw.apic.x2apic_mode` is not 1, if the module or any directory above
   it (the prefix's `bin` included) is not root-owned, if the module's hash differs from `install.manifest`, if
   `/var/run/bhyve` exists and is not a root-owned directory that nobody else can write to, if it cannot read
   `kern.boot_id`, or if `hw.splitlock_force` is not 0 (with split-lock exceptions on, a guest's behaviour would depend on the
   processor; the message gives the `sysctl` command that sets it, and the script never sets it). If that OID does not exist,
   it is accepted on this release and refused from FreeBSD 15.2 on. Then it works in this order:
   - writes `PREFIX/module.state` (phase `loading`): what `/dev/vmmctl` and `/var/run/bhyve` are to be put back to, the
     account, the boot id and the module's path;
   - runs `kldload` on the installed file, and checks that `/dev/vmmctl` is `root:wheel` mode 0660;
   - makes `/var/run/bhyve` (created if absent) owned by `NAME` with mode 0700 and `/dev/vmmctl` owned by `NAME` with mode 0600;
   - changes the record to phase `loaded`.

   If any step fails, or INT, TERM or HUP arrives, it puts both paths back, unloads the module and removes the record. It
   unloads a module only if its own `kldload` succeeded or `kldstat -v` shows the path it loaded from; a stock `vmm` that
   someone else loaded just before is left loaded. If one of those undo steps itself fails, it carries on with the rest,
   keeps the record and says so. `unload` acts only on a module
   it can show is ours: a vmm module is loaded, `kern.boot_id` equals the one in the record, and `kldstat -v` shows the
   module's path as the one in the record. Anything else and it unloads nothing. It also refuses, changing nothing, if there
   is no record, if the record is incomplete or not root-owned, if a virtual machine exists, or if either path is not as
   the load left it. Otherwise it marks the record `unloading`, runs `kldunload`, puts both paths back as recorded, removes
   `/var/run/bhyve` if the load made it, and removes the record. Both actions say "Nothing was changed" only when that is
   true. Nothing writes `loader.conf` or `rc.conf`: the module is never loaded at boot and has to be loaded again after every
   reboot.
8. *(no script: a first test is `hairspring test` as the account, with the settings file loaded; see step 13 of the path)*

Then `dhyve-host-check.sh --loaded --state DIR`, and `hairspring doctor --backend dhyve` with the settings loaded.

## What the record does

The record is written before `kldload` and kept until everything is back, so a stop at any point, even `kill -9`, leaves
something the next run can explain. `kern.boot_id` is 16 random bytes, new at each boot and not changed by a clock step or a
time zone change (`kern.boottime` is, which is why it is not used). Both actions read it with `sysctl -b` and stop, changing
nothing, if they cannot read exactly 16 bytes.

What the next run finds, and does:

- **The record is stale**: the module is not loaded (a reboot, or someone unloaded it by hand), or the boot id differs. `load`
  and `unload` say so, put each path back only if it is as recorded or as the load left it (otherwise they stop and name it,
  changing nothing), and remove the record. `unload` then ends, without touching any module that is loaded; `load` goes on.
- **The record is from this boot and the module is ours** but the run stopped part way (phase `loading`, `loaded` or
  `unloading`): `load` refuses and says an earlier run was interrupted; `unload` finishes the job.
- **A different vmm module is loaded** (another path, or kldstat shows none): both refuse and touch nothing. Unload that
  module yourself, then run `unload` to put the paths back.

## Removing it again

**`dhyve-host-remove.sh [--dry-run] [--prefix DIR] [--state DIR] [--remove-state]`**, as root, undoes `dhyve-host-setup.sh`. It lists every
change and asks about each, like `dhyve-host-setup.sh`, and makes none until every answer is in and every check that can fail has been made
(the files, then the state directory); `--dry-run` lists them and changes nothing (and needs no root). It refuses while a
vmm module is loaded or while `PREFIX/module.state` exists: run `dhyve-module.sh unload` first. It applies the same path and
ownership checks as `dhyve-host-setup.sh` (a prefix, parent, directory or manifest that is a link, is not root's or can be written by others
is refused before anything changes). It changes:

- With no `install.manifest` it removes nothing at all, not even an empty prefix, and says what to check by hand
  (`--prefix /mnt` never removes `/mnt`). With one:
- the five files named in `install.manifest`, and only each one that is a root-owned plain file whose SHA-256 still matches
  the manifest. A file that has changed, a link, a file someone else owns, and anything else in the directories, is left.
  Then the directories the manifest names (`dir img`, `dir lib`, `dir bin`), each only if it is empty (`rmdir`; nothing is
  removed recursively), then `install.manifest` itself, only when all five files are gone, and last the prefix (`dir .`) if
  it is named and empty. The manifest goes late on purpose: if the run is interrupted, running it again can still read it
  and finish. `dhyve-host-setup.sh` names a directory only if it created that directory itself, so a prefix that was already there (an
  empty `/mnt`, say) is never named and is never removed. A manifest line naming any other file is refused.
- a file with exactly our bytes that you had put there yourself before `dhyve-host-setup.sh` is deleted too: the check is the SHA-256, so the remover cannot tell it from ours.
- with `--remove-state`, the state directory, only if it is empty and `install.manifest` records that `dhyve-host-setup.sh` made it (read when the run starts, so do it in the run that removes the files; once the manifest is gone the directory is left and reported). Without the flag it is left, and the script says so. It never
  deletes what is inside: that is `NAME`'s data, and root does not walk through a directory `NAME` can change. Empty it as
  `NAME`, then run the script again.
- `/boot/loader.conf` is never written, copied or replaced. Any `hw.apic.x2apic_mode` line in `loader.conf`,
  `loader.conf.local` or `loader.conf.d` (an older setup also added a comment line above it) is printed as found, with its
  line number. The remover says that the setting stays in force until the line is removed and the machine rebooted, and
  does not call it harmless. It cannot know whether you had the line for another reason, so it says: if you added it for
  Hairspring, delete it yourself (keep a copy first, and have console or rescue access before the reboot).

It finishes by listing what it left in place. If TERM, INT or HUP stops it part way it says that it is half done and that running it again finishes the job. It does not put back a sudoers drop-in that `dhyve-host-setup.sh` moved aside, and it never
reboots. When nothing is left it says "all done". Running it again, with nothing left to remove, changes nothing.

How the patch is made, what the machine runs showed, and how the scripts are tested are in [docs/dhyve-internals.md](../../docs/dhyve-internals.md#for-maintainers-of-the-dhyve-kit).
