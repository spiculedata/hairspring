# Setting up a machine for the dhyve backend

## Experimental, not covered by the support matrix, no results published

These scripts take a bare-metal Intel machine running FreeBSD 15.2-RELEASE to the point where the experimental dhyve backend
can be tried (see `docs/experimental-dhyve-backend.md`). Nothing here is covered by `docs/support-matrix.md`, and a run on a
machine set up this way backs no claim about any language or program.

- **What is here.** The patch that takes the FreeBSD 15.2-RELEASE source to our port of dhyve (`patches/dhyve-port.patch`),
  and scripts to apply it, build the five files, check the machine, install them, write the settings file, load and unload the
  module, and take it all out again. Licences and credit: `THIRD-PARTY.md`.
- **What has been tried.** One Intel Xeon machine, FreeBSD 15.2-RELEASE, with an account that is in `wheel`
  and has `sudo` (used only for the steps that need root). On it, in order: the patch applied to an unpacked `src.txz`, the build,
  set-up (twice), a refusal when a foreign file was in the way, the settings file, loading the module, `hairspring doctor`, one
  short sweep of a test program, unloading it, loading it again, and the removal, after which the files, modes, owners, loaded
  modules and loader files were as before, except for an empty `/opt`, our test folder and the system's logs. That shows these steps ran on that machine. It says nothing about any program.
- **What has not been tried.** A real restart (the stale-record paths are tested against fake commands only); an account that
  is not in `wheel`; any other Intel CPU model; **AMD (not tried)**; FreeBSD other than 15.2-RELEASE (14.x, 15.0 and 15.1 are
  refused); building `hairspring` on FreeBSD itself.
- **What you must bring.** A `hairspring` binary built for FreeBSD, which is not published yet. The guest kernel and initial
  RAM disk are made on your machine by `guest/dhyve/get_guest_image.sh`, which downloads two files from Ubuntu's package archive
  and needs a small kit of ours; the kit and the FreeBSD binary will come with the first release that has them, which does not
  exist yet. See "What you need" below.
- The patch is Copyright (c) 2026 dhyve contributors for their files and Spicule Inc. for our changes, over FreeBSD's own files;
  it is **our port, not the dhyve authors' release**, they have not reviewed it, and it must not be called dhyve.
- Exit codes, the same in every script: 0 done; 1 a check failed or a step was refused; 2 bad command line; 3
  (`dhyve-host-setup.sh` only) the steps finished but x2APIC is not active yet, so add the line, reboot and run it again;
  4 this machine is not one the scripts are for (not Intel x86-64 FreeBSD 15.2-RELEASE); 130 stopped by a signal.
- The scripts are POSIX `sh`. Each one refuses, with a plain sentence, on anything that is not Intel x86-64 FreeBSD
  15.2-RELEASE (the release is named once, as `DH_RELEASE` in `dhyve-lib.sh`; `dhyve-make-tree.sh` is the exception: it only needs `patch` and a SHA-256 tool, so it runs anywhere). The running kernel
  (`freebsd-version -r`) decides; if the installed kernel (`-k`) differs, the scripts say so.
- The tests run the scripts against fake commands on a Mac or a FreeBSD machine (see Tests); that does not show anything works
  on FreeBSD. What was run on a real machine is under "What has been tried" above.

## What you need

- A bare-metal Intel machine with VT-x, EPT and unrestricted guest, at least 4 logical CPUs, and a few GiB free. No nesting.
- FreeBSD 15.2-RELEASE installed, root for steps 4 and 7, and a **dedicated** ordinary account that will run Hairspring. Use a
  machine that nobody else uses (see "What step 7 gives away").
- The base system's `cc`, `make` and `patch`, and `fetch` and `tar`. No package is needed for steps 1 to 4, 6 and 7.
- The FreeBSD 15.2-RELEASE source, `src.txz`, from the FreeBSD release site. Check its SHA-256 against the `src.txz` line of
  the release `MANIFEST` and against `SRC_TXZ_SHA256` in `dhyve.pin` (they are the same value), then
  `mkdir src && tar -xf src.txz -C src`. The tree is `src/usr/src`. The archive is the whole release source, so the download is
  large, but there is no repository to clone and no release tag to look up.

- **A Linux guest kernel and initial RAM disk.** `guest/dhyve/get_guest_image.sh --out DIR --kit KITDIR` makes both as the
  ordinary account, with base tools only: it shows the Ubuntu `linux-image-6.17.0-42-generic` and `busybox-static` packages it
  will download (name, source, size, licence GPL-2.0), asks, checks size and SHA-256 before opening anything, and builds the
  image in `DIR/image` (see `docs/experimental-dhyve-backend.md`). The kit (our `hsctl3`, `hs-launch` and init scripts) is built
  by a release job and will be attached to the first release that has it, which does not exist yet; until then
  `guest/dhyve/build_kit.sh` builds it where Docker is available. The script has been run on one FreeBSD 15.2 machine, as an
  ordinary account, with its real downloads from Ubuntu's archive (our kit was given with `--kit`; downloading the kit from a release has not been tried, as no release has it yet), twice from new, and the image it built equalled the pinned hash. Short test runs with that image ran on the same machine. Nothing here has been tried with any other kernel or RAM disk. Give the two paths to step 6.
- **A `hairspring` built for FreeBSD with the `dhyve` feature** (`cargo build -p hairspring-cli --features dhyve`, see
  `docs/experimental-dhyve-backend.md`). No FreeBSD binary is published yet: the release workflow has a job that builds one, and it
  will be attached to the first release that has it, which does not exist yet. Ours were cross-built from another operating system,
  against a FreeBSD sysroot; we have not built it on a FreeBSD machine itself, so whether `cargo` there works unchanged is
  not known. The machine needs no Rust toolchain for steps 1 to 7.

## The steps, in order

Run steps 1 to 3 as an ordinary user. Each script prints what it does and what it checked; each stops at the first problem.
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
   the boot messages, `hw.apic.x2apic_mode` equal to 1, `hw.splitlock_force` equal to 0 (see step 7), at least 4 CPUs, `hwpmc` and `vmm` not loaded, no boot-time load of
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
5. *(not a root step: `guest/dhyve/get_guest_image.sh` makes the guest kernel and initial RAM disk, see "What you need")*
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
8. *(no script: a first test is `hairspring test` as the account, with the settings file loaded; see `docs/experimental-dhyve-backend.md`)*

Then `dhyve-host-check.sh --loaded`, and `hairspring doctor --backend dhyve` with the settings loaded.

## What step 7 gives away

The design is that `bhyve` and `bhyvectl` run as `NAME` itself, with no `sudo`. **That is not what the backend does yet** (see
the top of this file). It should work because, in the source this fork is built from, `/dev/vmmctl` is `root:wheel` mode 0660,
the privilege check there restricts only jails, and each VM device belongs to the user who created it. That comes from
reading the source; it has to be proved on the FreeBSD machine (see below).

The cost: **`NAME` can use the kernel `vmm` interface directly**, and so can any program running as `NAME`. That is kernel
attack surface, and the dhyve module is a modified one that has had no security review. Use a dedicated account on a machine
that nobody else uses or logs in to. This is not a setup for a shared machine.

Also: `NAME` owns the state directory, so a bug in the backend can damage only what `NAME` can already damage. The aim is
that nothing runs as root after step 7.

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

**`dhyve-host-remove.sh [--dry-run] [--prefix DIR] [--state DIR] [--remove-state]`**, as root, undoes step 4. It lists every
change and asks about each, like step 4, and makes none until every answer is in and every check that can fail has been made
(the files, then the state directory); `--dry-run` lists them and changes nothing (and needs no root). It refuses while a
vmm module is loaded or while `PREFIX/module.state` exists: run `dhyve-module.sh unload` first. It applies the same path and
ownership checks as step 4 (a prefix, parent, directory or manifest that is a link, is not root's or can be written by others
is refused before anything changes). It changes:

- With no `install.manifest` it removes nothing at all, not even an empty prefix, and says what to check by hand
  (`--prefix /mnt` never removes `/mnt`). With one:
- the five files named in `install.manifest`, and only each one that is a root-owned plain file whose SHA-256 still matches
  the manifest. A file that has changed, a link, a file someone else owns, and anything else in the directories, is left.
  Then the directories the manifest names (`dir img`, `dir lib`, `dir bin`), each only if it is empty (`rmdir`; nothing is
  removed recursively), then `install.manifest` itself, only when all five files are gone, and last the prefix (`dir .`) if
  it is named and empty. The manifest goes late on purpose: if the run is interrupted, running it again can still read it
  and finish. Step 4 names a directory only if it created that directory itself, so a prefix that was already there (an
  empty `/mnt`, say) is never named and is never removed. A manifest line naming any other file is refused.
- a file with exactly our bytes that you had put there yourself before step 4 is deleted too: the check is the SHA-256, so the remover cannot tell it from ours.
- with `--remove-state`, the state directory, only if it is empty and `install.manifest` records that step 4 made it (read when the run starts, so do it in the run that removes the files; once the manifest is gone the directory is left and reported). Without the flag it is left, and the script says so. It never
  deletes what is inside: that is `NAME`'s data, and root does not walk through a directory `NAME` can change. Empty it as
  `NAME`, then run the script again.
- `/boot/loader.conf` is never written, copied or replaced. Any `hw.apic.x2apic_mode` line in `loader.conf`,
  `loader.conf.local` or `loader.conf.d` (an older setup also added a comment line above it) is printed as found, with its
  line number. The remover says that the setting stays in force until the line is removed and the machine rebooted, and
  does not call it harmless. It cannot know whether you had the line for another reason, so it says: if you added it for
  Hairspring, delete it yourself (keep a copy first, and have console or rescue access before the reboot).

It finishes by listing what it left in place. If TERM, INT or HUP stops it part way it says that it is half done and that running it again finishes the job. It does not put back a sudoers drop-in that step 4 moved aside, and it never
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

## What the machine run showed

On one machine (see "What has been tried") the order was: `dhyve-host-check.sh`, `dhyve-host-setup.sh --dry-run`, the real
`dhyve-host-setup.sh` (twice; the second run changed nothing), `dhyve-write-env.sh`, `dhyve-module.sh load --user NAME`,
`hairspring doctor --backend dhyve`, one short sweep as `NAME` (not root), `dhyve-module.sh unload`, load and unload again,
`dhyve-host-remove.sh`, and a comparison of the machine with a record taken before. `NAME` ran `bhyve` and `bhyvectl` without
`sudo`. A restart, an account outside `wheel` and AMD were not tried.

## Tests

`sh packaging/dhyve/test/test-dhyve.sh` runs all of the above with fake commands on `PATH` and temporary roots. It needs git,
patch and a SHA-256 tool, makes its own synthetic source trees, patches and repositories, and touches nothing outside its temporary directory. `TEST_SH` picks
the shell (`sh`, `dash` and `bash` all pass), and `PARTS` runs some parts only (`tree`, `host`, `module`, `remove`). A shell
started in the background ignores SIGINT, so the INT rows of the interrupted-run tests are skipped there, with a note. It does not show that anything works on FreeBSD.
