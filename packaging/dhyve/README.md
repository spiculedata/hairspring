# Setting up a machine for the dhyve backend

## Experimental, not covered by the support matrix, no results published

This page takes you from a bare-metal Intel machine running FreeBSD 15.2-RELEASE to a first run of an example program with a
planted race, in which some seeds may fail, on the experimental dhyve backend (see `docs/experimental-dhyve-backend.md` for what
the backend does and does not do). Nothing here is covered by `docs/support-matrix.md`, and a run on a machine set up this way
backs no claim about any language or program.

You need two logins: an **administrator** login (root, with `su`, or `sudo` if you have installed it) and one **ordinary
account** that will run Hairspring. Each step below says which one. The ordinary account is called `NAME` here. Use a
dedicated account on a machine that nobody else uses (see "What the module load gives away").

Release files: no release that includes the FreeBSD files exists yet. The addresses below use `TAG` for the release's
tag; they work from the first release that includes FreeBSD files, and not before.

## Before you start

| Step | Who | What it takes |
|---|---|---|
| 2 Download the release files and the source archive | ordinary user | the FreeBSD program about 36 MB; the guest kit 74,297 bytes; the source archive (size not measured) |
| 5 Download the FreeBSD source | ordinary user | `src.txz`, 229,020,428 bytes; about 8 GiB free in your home folder for source, build and image; the administrator's copy in `/root` needs a few MB more |
| 5 Unpack and patch the source | ordinary user | under 2 minutes on the test machine |
| 6 Build | ordinary user | about 2 to 3 minutes |
| 10 Guest image | ordinary user | two downloads from Ubuntu's archive, 16,039,826 and 1,008,874 bytes; about a minute |
| 13 and 14 Runs | ordinary user | one seed alone takes about 2 to 3 minutes; a sweep of 50 seeds took 5 minutes |
| State folder | administrator | at least 2 GiB free under `/var/db/hs-dhyve` (`dhyve-host-check.sh --state` checks it); a target with `memory_mib` above 768 needs more: twice its memory plus 272 MiB plus its image, about 2.5 GiB at 1024 and 4.8 GiB at 2048 (`--state DIR --memory MIB` checks it) |

Times are from one run on one Intel Xeon machine with a fast link; yours will differ. A single seed is slow because of the
**prepare**: before the first trial, the run boots the guest, stops it and takes a checkpoint, and every `hairspring test`
command does this again (it keeps nothing between commands). That is most of the 2 to 3 minutes, and the run prints nothing
while it waits. After the prepare, each seed takes about three seconds, so a sweep of many seeds costs one prepare.

## What has and has not been tried

- **Tried:** one Intel Xeon machine, FreeBSD 15.2-RELEASE. The build, set-up, load, image, settings, doctor, sweep, repeat,
  restart and unload steps, with the ordinary steps done by an account that is not in `wheel`, has no `sudo` and no password,
  and the administrator steps done from another login. The FreeBSD source and the two Ubuntu packages were really downloaded.
  The FreeBSD program, the guest kit and the Hairspring source were copied to the machine, not downloaded, because no release has
  them yet. The example ran as a different build of the same source, with its own configuration file. One restart was done with
  the module loaded; after it the module was loaded again, `hairspring doctor` was ok, and a failing seed and a passing seed gave
  the same results as before the restart. An earlier run used an account in `wheel` with `sudo`.
- **Not tried:** the source archive's download and root's check of it (steps 2, 3 and 8); the copy-and-check commands of step 8 on the machine; the `lost-update` program and
  `hairspring.toml` as this kit ships them; other Intel CPU models; **AMD (not tried)**; FreeBSD other than 15.2-RELEASE (14.x,
  15.0 and 15.1 are refused); downloading the FreeBSD program and the kit from a release; building `hairspring` on FreeBSD itself.
- That shows these steps ran on that machine. It says nothing about any program.
- The patch is Copyright (c) 2026 dhyve contributors for their files and Spicule Inc. for our changes, over FreeBSD's own files;
  it is **our port, not the dhyve authors' release**, they have not reviewed it, and it must not be called dhyve. Licences
  and credit: `THIRD-PARTY.md`.
- Exit codes, the same in every script in `packaging/dhyve`: 0 done; 1 a check failed or a step was refused; 2 bad command line;
  3 (`dhyve-host-setup.sh` only) the steps finished but x2APIC is not active yet, so add the line, reboot and run it again;
  4 this machine is not one the scripts are for (not Intel x86-64 FreeBSD 15.2-RELEASE); 130 stopped by a signal.
  `get_guest_image.sh` has its own: 1 declined, 2 refused, 3 a check failed, 4 a download failed, 5 a write failed.
- The scripts in `packaging/dhyve` are POSIX `sh`. Each one refuses, with a plain sentence, on anything that is not Intel x86-64
  FreeBSD 15.2-RELEASE. The running kernel (`freebsd-version -r`) decides.
- The machine needs: a bare-metal Intel CPU with VT-x, EPT and unrestricted guest, at least 4 logical CPUs, no nesting, and
  the base system's `cc`, `make`, `patch`, `fetch` and `tar`. No package and no Rust toolchain is needed.

## The path, step by step

Every command is `sh`. Each block says above it who runs it. Replace `TAG` and `NAME`. Each script prints what it did and
stops at the first problem.

**Open a root shell first** (`su -`, or `sudo -i` if you have `sudo`), then type `sh`, and do every administrator step in
that one shell. `sudo` before single commands does not work for these steps: the `cd` and `umask` would be lost.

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
the first word of the `.sha256` file:

```
for f in hairspring-freebsd-x86_64 hairspring-dhyve-guest-kit.tar.gz hairspring-src.tar.gz; do
  want=$(cut -d' ' -f1 $f.sha256)
  if [ -n "$want" ] && [ "$(sha256 -q $f)" = "$want" ]; then echo "OK $f"; else echo "DIFFERENT $f"; fi
done
sha256 -q hairspring-src.tar.gz
```

All three must say `OK`. Write down the number the last command prints: the administrator compares it in step 8.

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

Put the `PATH` line in `~/.profile` too, or repeat it in each new shell. The kit holds the guest's programs and an example
(`lost-update`, `lost-update.c` and `hairspring.toml`, used in step 13). The source holds the scripts, under
`~/hs/hairspring/packaging/dhyve` and `~/hs/hairspring/guest/dhyve`.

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

The two numbers must be equal. `dhyve-make-tree.sh` checks the archive again against `SRC_TXZ_SHA256` in `dhyve.pin`, checks
the patch and every file it changes, and applies it. Near the end it prints `ok: patched ...; every file matches the pin`. Its last lines say that it does **not** check the release files
the patch leaves alone: that is why the archive's hash matters.

**6. Build. (ordinary user)** The build installs nothing and refuses to run as root.

```
cd ~/hs/hairspring/packaging/dhyve
sh dhyve-build.sh ~/hs/src/usr/src ~/hs/build
```

It prints the compiler and each file's hash, and `MATCH the recorded hash` or `DIFFERENT` for each of the five files. A
difference is not an error here, but the administrator will not install a file that differs (step 8).

**7. Check the machine. (ordinary user)** Read only. Give no `--state` yet: the state folder does not exist before step 8,
and the option then fails with `is not a directory`.

```
cd ~/hs/hairspring/packaging/dhyve
sh dhyve-host-check.sh
```

Every line should say `PASS`, except `NOTE  state  free space not checked (give --state DIR)`, which is what you get with no
`--state`. A `FAIL` names what to fix. A `FAIL` on `vt-x` is a firmware setting (VT-x, and EPT where the firmware has it, must be
on); nothing here changes it. If `x2apic` fails, read step 4 of the reference below first: it needs a line in `/boot/loader.conf`
and a reboot.

**8. Make a root-owned copy, check it, install. (administrator, in the root shell)** The scripts that root runs, and the files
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
for f in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
  if [ -f /home/NAME/hs/build/$f ] && [ ! -L /home/NAME/hs/build/$f ]; then cp /home/NAME/hs/build/$f build/$f; else echo "COPY FAILED $f"; fi
done
awk '$1 == "BUILT" { print "sha256", $2, $3 }' hairspring/packaging/dhyve/dhyve.pin > build/build.manifest
for f in bin/bhyve bin/bhyvectl bin/vmm.ko lib/libvmmapi.so.7 lib/libuvmem.so.1; do
  h=$(awk -v n="${f##*/}" '$1 == "BUILT" && $3 == n { print $2 }' hairspring/packaging/dhyve/dhyve.pin)
  s=$(sha256 -q "build/$f" 2>/dev/null)
  if [ -n "$h" ] && [ -f "build/$f" ] && [ ! -L "build/$f" ] && [ "$s" = "$h" ]; then echo "SAME $f"; else echo "DIFFERENT $f"; fi
done
```
<!-- root-check:end -->

All five lines must say `SAME`. If any says `DIFFERENT`, or `COPY FAILED` appears, stop and do not install: `vmm.ko` goes
into the kernel. Open an issue (see "If something goes wrong").
Otherwise install, from root's copy, never from the ordinary account's folder:

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-host-setup.sh --dry-run --user NAME --from /root/hs-root/build
sh dhyve-host-setup.sh --user NAME --from /root/hs-root/build
```

The dry run lists the changes and makes none. The real run lists them again and asks `Apply step 'install'? [y/N]` and
`Apply step 'state'? [y/N]`; answer `y` to each. It ends with a `Next:` line that lists the later scripts in another order than
this page: follow this page's order. It has made `/opt/hs-dhyve` (root-owned) and `/var/db/hs-dhyve` (owned by `NAME`). A second
run says `nothing to change`. If it exits with status 3, x2APIC is not on yet: add the line it prints to `/boot/loader.conf`
(keep a copy first, and have console or rescue access), reboot, and run it again.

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

It lists the two files (name, address, size, licence) and the kit, then asks `Download these files? [y/N]`. Anything but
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

The file has ten `export` lines (the two programs, the library folder, the state folder, the kernel, the RAM disk, the core
and three SHA-256 pins). **Load it in every shell** before `hairspring doctor` or `hairspring test`:

```
. ~/hs/env.sh
```

**12. Check with Hairspring. (ordinary user)**

```
hairspring doctor --backend dhyve
```

With the module loaded it prints one line for each prerequisite (`os`, `cpu`, `module`, `bhyve`, `bhyvectl`, `access` and
`leftovers` say `ok`; `module kind`, `space` and `nmi` are `note` lines) and ends with
`result: ok: prerequisites met; this backend is experimental and its results are unproven. No virtual machine was started, so this does not show that dhyve runs correctly here`
and exit status 0. With the module not loaded it says `FAIL` on `module` and `access`, then `CANNOT RUN`, and exits 4.

**13. First run. (ordinary user)** The kit holds a small Linux program, `lost-update`, with a planted race, its source
(`lost-update.c`) and a ready `hairspring.toml`. Hairspring reads `hairspring.toml` from the current folder (`--config` names
another file), and `rootfs` in it is the folder that holds the program. Make that folder, and run from the folder that holds
the file:

```
mkdir ~/hs/try && cd ~/hs/try
cp ~/hs/kit/hairspring.toml .
mkdir rootfs && cp ~/hs/kit/lost-update rootfs/
. ~/hs/env.sh
hairspring test lost-update --sweep --seeds 1001..1051 --budget-secs 400
```

The run prints `hairspring: sweeping lost-update (seeds 1001..1051)` and nothing else on screen while it prepares (about two
minutes); a `dhyve input NNNNNNNNNNNN` line and the notice that starts `Experimental. In this guest image the seed chooses ...`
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
  bundle written: .hairspring/bundles/lost-update-XXXXXXXX.hairspring  (run again with: hairspring test lost-update --sweep --seeds 1003..1004)
```

The bundle shown is the lowest failing seed's, and a `bundle written` line follows for each failing seed. If no seed failed,
the first line is `PASSED  lost-update  (N steps, 50 trials, T ms)`, then the `sweep:` line, a `hits:` line and no `failing seeds:`
line. Every seed that is not in the failing list passed. The exit status is 0 when every seed passed, 1 when a seed failed, 2
on an error or a refusal before anything started, and 3 when the run gave no answer for some seed (a hang, a host error, or the
budget ran out before the range was done: `INCONCLUSIVE`). A pass shows that these seeds gave no failure; it does not show that
the program is correct, and a failure says nothing about how often the backend finds bugs.

If no seed failed, widen the range, for example `--seeds 1001..1201 --budget-secs 800`. If the run is refused, read the reason
first; see "If a run is refused" in `docs/experimental-dhyve-backend.md`.

**14. Repeat a failing seed. (ordinary user)** Take one seed from your own failing list and run it alone. It prepares again, so
it takes the 2 to 3 minutes of one seed:

```
cd ~/hs/try
. ~/hs/env.sh
hairspring test lost-update --sweep --seeds 1003..1004
```

It should fail again (`FAILED  lost-update (dhyve)`, `exit code 1`, the bundle text, and one `bundle written` line), with the
same `dhyve input` line. A seed repeats only with the same guest image, kernel, program, Hairspring build and settings: do not
carry a seed to another image or build.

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
hairspring test lost-update --sweep --seeds 1003..1004
```

The failing seed and a passing seed gave the same results as before the restart. If you removed root's copy, make it again,
with the checks, as in step 8.

**16. Unload. (administrator, in the root shell)**

```
cd /root/hs-root/hairspring/packaging/dhyve
sh dhyve-module.sh unload
```

It prints `unloaded vmm and put /dev/vmmctl and /var/run/bhyve back`. The installed files, the state folder and the account
stay. To take them out, see "Removing it again".

## If something goes wrong

Open an issue at https://github.com/spiculedata/hairspring/issues. Say which step it was, and attach (collect these as the ordinary account, never as root): the whole output of the
command that failed; `freebsd-version -kru` and `uname -a`; the output of `dhyve-host-check.sh --loaded --state /var/db/hs-dhyve`
and of `hairspring doctor --backend dhyve`; `~/hs/build/build.manifest`; `/opt/hs-dhyve/install.manifest`; the `dhyve input`
line of the run; and, for a failing seed, the bundle file from `.hairspring/bundles`. These hold paths, hashes and versions, no
passwords. Do not attach anything else from the machine.

## What the module load gives away

The design is that `bhyve` and `bhyvectl` run as `NAME` itself, with no `sudo`. That works because, in the source this fork is
built from, `/dev/vmmctl` is `root:wheel` mode 0660, the privilege check there restricts only jails, and each VM device belongs
to the user who created it. It ran that way on the test machine, as an account outside `wheel`.

The cost: **`NAME` can use the kernel `vmm` interface directly**, and so can any program running as `NAME`. That is kernel
attack surface, and the dhyve module is a modified one that has had no security review. Use a dedicated account on a machine
that nobody else uses or logs in to. This is not a setup for a shared machine.

Also: `NAME` owns the state directory, so a bug in the backend can damage only what `NAME` can already damage. The aim is
that nothing runs as root after the load.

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
   environment (nothing you exported, such as `MAKEFLAGS`, `CC` or `CFLAGS`, reaches it). It prints each hash and says MATCH or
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
   name). It refuses links, missing files (including `libuvmem.so.1` or `libvmmapi.so.7` missing from the library directory), a core outside 1 to 3 and paths with spaces or odd characters. Changes: the one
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

## Maintainers: making the patch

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

## What the machine runs showed

On one machine (see "What has and has not been tried"), an earlier run used an account in `wheel` with `sudo`: the check, the dry
run, the real set-up (twice; the second run changed nothing), the settings file, the load, `hairspring doctor`, one short
sweep as `NAME` (not root), unload, load and unload again, the removal, and a comparison of the machine with a record taken
before. A later run did the path above from an account that is not in `wheel`, with the administrator steps done from another
login, and one restart with the module loaded. `NAME` ran `bhyve` and `bhyvectl` without `sudo`. AMD was not tried.

## Tests

`sh packaging/dhyve/test/test-dhyve.sh` runs all of the above with fake commands on `PATH` and temporary roots. It needs git,
patch and a SHA-256 tool, makes its own synthetic source trees, patches and repositories, and touches nothing outside its temporary directory. `TEST_SH` picks
the shell (`sh`, `dash` and `bash` all pass), and `PARTS` runs some parts only (`tree`, `host`, `module`, `remove`). A shell
started in the background ignores SIGINT, so the INT rows of the interrupted-run tests are skipped there, with a note. It does not show that anything works on FreeBSD.
