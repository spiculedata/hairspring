# guest/dhyve: the guest side of the experimental dhyve backend

For maintainers. If you want to run a program of your own, read [the reference](../../docs/experimental-dhyve-backend.md)
instead; how the backend works inside is in [dhyve-internals.md](../../docs/dhyve-internals.md).

Experimental. Not covered by the support matrix. This folder is the guest side only: the program that starts the user's
program inside the VM, the init that calls it, and the build and tests for them. Nothing here is a binary.

## Parts

| Path | What it is |
|---|---|
| `src/hs_launch.c` | `hs-launch`, one static musl program. `check`, `run [--off LIST] <seed>` and `ready-run [--off LIST]` (ready mode, experimental). |
| `src/hs_console.c`, `src/hs_pump.c` | The launcher's console lines and output cap, and the reading of the program's pipes. |
| `src/hs_ready.c`, `src/hs_fields.c` | Ready mode: the mode file, the `ready` word, the two named pipes and the seed text; the fw_cfg fields a restore reads. See [ready mode](../../docs/dhyve-internals.md). |
| `src/hs_ready_run.c`, `src/hs_oom.c`, `src/hs_entropy.h` | Ready mode's waiting and what follows a restore (split out of `hs_launch.c`), the guest's memory-kill count, and the entropy step the ordinary run and ready mode share. |
| `src/hs_autogroup.c` | Turns scheduler autogroups off before the program starts, and reads the setting back. |
| `src/hs_rng.c` | One SplitMix64 stream per seed: 32 entropy bytes, a start phase, then change points. Pure C. |
| `src/hs_frame.c` | Output framing and escaping, and a reference decoder. Pure C. |
| `src/hs_args.c` | Parsing of the data files and the program's environment. Pure C. |
| `src/hs_root.c` | `chroot` first, then the mounts (`/dev` with `shm` and `pts` of their own), and the loopback interface up. `hs-launch check` also resizes the root RAM disk to 60% of the memory (`hs_root_resize`). |
| `src/hs_preempt.c` | Seeded preemption and demotion of threads. Can be left out of the build. |
| `src/hs_faults.c`, `src/hs_fault_run.c`, `src/hs_fault_do.c` | The reader of a fault schedule, when each fault is due (both pure C), and the doing. Only in the Compose image: `hs-supervise` carries out `restart`, `pause` and `cut`, and refuses the other kinds so far. See [Fault schedules](../../docs/dhyve-internals.md#fault-schedules-experimental). |
| `src/hsctl3_core.c`, `src/hsctl3_real.c` | `hsctl3` (fw_cfg reads and the hypercalls) and its real hardware operations, which `hs-launch` also uses in ready mode. |
| `init/init.sh` | The generic init. |
| `build_image.sh` | Builds the base image: a base initrd plus one appended archive (init and `hs-launch`). |
| `src/hs_supervise.c` | `hs-supervise`, one static musl program for targets of `kind = "compose"` (experimental): starts the services of a Compose project in one guest. It is in an image of its own only, see below. |
| `src/hs_plan.c`, `src/hs_compose.c` | Its reading of the plan, and its rules without Linux calls: start order, restarts, shares of the output, memory kills. Pure C. |
| `src/hs_box.c`, `src/hs_filter.c` | What each service is put in: namespaces, mounts, `/dev`, capabilities and the system call filter. |
| `src/hs_net.c`, `src/hs_copy.c` | The bridges, addresses and link cuts, over netlink; the copy of an image's folder into a new volume. |
| `compose.sh` | What `hs-supervise` is built from and which kernel modules go beside it; read by the two build scripts. |
| `programs/` | Test programs: `hs_case.c` (one case per name), `hs_ready_case.c` (ready mode and the scheduler setting), `hs_compose_case.c` and `hs_go_case.go` (services of a Compose guest) and `lost_update.c` (two threads, never reads the seed). |
| `tools/` | `cpio_newc.py`, the small deterministic newc archive writer the image build uses. |
| `tests/` | Host unit tests, init model tests, build tests, the QEMU boot script and the end-to-end test. |

## Size of the guest

The host starts the guest with the memory the target asks for (`memory_mib`, 256 to 3072; see [the reference](../../docs/experimental-dhyve-backend.md),
"The guest's memory"). The guest does not read it: the RAM disk (`size=60%`) and `/dev/shm` (`size=25%`) are shares of whatever
memory the kernel has, and the tree limit is checked by the host before the archive is built and again by the guest against
`hs/tree`. When the host adds `etc/hosts`, `etc/passwd` or `etc/group` to the tree it counts them in `hs/tree`, so the guest's
recount (`tests/test_tree.c`, with the `etc` line in `tests/tree_fixtures.txt`) agrees.

## What a seed changes

1. The guest's random numbers: 32 seed-derived bytes are added to the kernel pool, then the generator is reseeded.
2. The start phase: a seeded count of branches is burnt before the program starts.
3. Where threads are preempted: the launcher runs `SCHED_FIFO`; at seeded intervals it puts back what it demoted and
   may demote one user thread to `SCHED_IDLE` until the next point.

All three come from one stream. Each can be turned off for tests with `hs-launch run --off rng,phase,preempt|all`.
Items 1 and 2 are "1a" and item 3 is "1b"; `build_image.sh --features 1a|1b|both` builds either alone; the default is `both`. `--launch-off LIST` builds a test-only control image (the launcher with those mechanisms off), recorded in `MANIFEST.txt` and printed on the console as `HS_IMAGE ... off=LIST`. The newc writer is `tools/cpio_newc.py`, used by default.
A program that reads none of them and is not preempted differently runs the same way every time. One CPU: bugs that
need two threads running at the same instant cannot appear. Direct use of the RDRAND instruction returns the same
values in every trial.

## Data files in the per-target archive

`hs/argv` and `hs/env`: NUL-terminated strings, in order. `hs/cwd`: one absolute path with a closing NUL. `hs/root/**`:
the user's tree, which becomes `/` for the program. No shell text is generated. At most 128 KiB for the three files
together; NUL or an empty name is refused; env entries need `NAME=`.

## Console lines

Unframed: `HS_RUNNER`, `HS_USER_GUEST 1`, `HS_READY`, `HS_JOB`, `HS_LAUNCH_FAIL <stage> <errno>`, `HS_CUT`, `HS_OOM`
and the one `HS_EXIT <code> <signal>`, last. `HS_EXIT <code> 0` is an exit, `HS_EXIT 0 <signal>` a death by signal.
Framed: `O <text>` and `E <text>` for the program's stdout and stderr; `O+`/`E+` when the line continues in the next frame
of the same tag. At most 2,000 encoded bytes of text per frame. Escapes: `\\`, `\xNN` for bytes outside 0x20 to 0x7e
(tab excepted), and `\x5f` for the underscore of any `HS_READY`. An escape is never split across frames.
Output is cut after 512 KiB of console bytes: `HS_CUT`, and the rest is discarded. With several services (below) the 512 KiB are shared out and reports are kept after a cut; see `docs/dhyve-internals.md`.

## Several services in one guest

Experimental, not covered by the support matrix, no results published. `build_image.sh --compose MODULES` also writes
`initrd-compose.cpio`: the ordinary image followed by one more archive with `hs-supervise`, the name `hs-launch` as a link to it, and
six kernel modules. The ordinary `initrd.cpio` has the same bytes with and without the option. How the supervisor works, what it
prints and what it does not do is in [dhyve-internals.md](../../docs/dhyve-internals.md), "Several services in one guest".

## Tests

- `tests/run_unit.sh [CC]`: framing, escaping, the stream, the plan, the data files, ready mode's word, pipes and fields, the autogroup setting, the second look at the seed, the request for a command, the plan, rules and copying of `hs-supervise`, and the fault schedule's reader and clock (`tests/fault_fixtures.txt` is shared with the host's tests). Plain C11; macOS and Linux. CI runs it on Ubuntu 24.04 with GCC and clang.
- `python3 -B tests/test_init.py` and `tests/test_hsframe.py`: init logic against fakes; the reference decoder.
- `tests/test_build.sh BASE CPIO_TOOL CC SCRATCH`: clean compile in all feature sets; byte-equal rebuilds.
- `tests/qemu_boot.py`: boots the built image in QEMU for function only. It says nothing about dhyve.
- `tests/qemu_branch.py`: an image built with `--branch-points` (experimental) is saved in QEMU while its program runs and started again with the same seed and with others; the launcher takes a new seed once and says `HS_BRANCH <seed>`. With an image that was built with `--compose` too, the same for the supervisor and two services. Same limits as `qemu_boot.py`.
- `tests/qemu_ask.py`: the same kind of image runs one command, or reads one file out, when the restored machine was asked to; with `--compose` and `--base` also in one named service of several (`src/hs_ask.h`, `src/hs_ask_run.h`; experimental). Same limits as `qemu_boot.py`.
- `tests/qemu_ready_docs.py`: takes the wrapper script out of `docs/experimental-dhyve-backend.md` and runs it in QEMU with the stand-ins in `programs/doc_demo.c`, and runs `programs/ready_server.c` over several seeds; so that a change to the document that breaks the script is noticed. Same limits as `qemu_boot.py`.
- `tests/qemu_faults.py`: the faults that the supervisor carries out by a schedule, in QEMU with images made by hand. Function only, like the others.
- `python3 -B tests/test_cpio_newc.py`: the archive writer, a pinned digest, and (with `HS_REFERENCE_CPIO_TOOL`) byte equality with the earlier tool.
- `tests/qemu_e2e.py`: builds a per-target image with the Rust code (`dhyve-user-tool`), boots it in QEMU and judges the real console with the Rust judge. Needs `HS_E2E_BASE`, `HS_E2E_KERNEL`, `HS_E2E_CC` and `qemu-system-x86_64`; skips with a message when any is missing.
- `sh tests/test_get_guest_image.sh`: the download script with stand-in archives and a stand-in `fetch`, with and without `--compose`.
- `tests/qemu_compose.py --image-dir DIR --kernel FILE --base BASE.cpio --scratch DIR [--only CASE,...]`: boots `initrd-compose.cpio` (built with `--test-programs --compose`) with several services in each case. `--postgres FILE` adds a case with a real database, `--java FILE,...` and `--go GO` one each with Java and Go. It shows that something works, never that it repeats.
- `tests/qemu_pack.py`: boots a file that `hairspring compose pack` wrote, once for each seed. `dhyve-user-tool` builds the image and judges the console. Same limits.
- `sh tests/test_kit_example.sh [CC]`: the kit's files, two equal builds, and the Compose kit beside it.
