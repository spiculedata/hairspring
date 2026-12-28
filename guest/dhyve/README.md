# guest/dhyve: running a user's own Linux program on the experimental dhyve backend

Experimental. Not covered by the support matrix. This folder is the guest side only: the program that starts the user's
program inside the VM, the init that calls it, and the build and tests for them. Nothing here is a binary.

## Parts

| Path | What it is |
|---|---|
| `src/hs_launch.c` | `hs-launch`, one static musl program. `check` and `run [--off LIST] <seed>`. |
| `src/hs_rng.c` | One SplitMix64 stream per seed: 32 entropy bytes, a start phase, then change points. Pure C. |
| `src/hs_frame.c` | Output framing and escaping, and a reference decoder. Pure C. |
| `src/hs_args.c` | Parsing of the data files and the program's environment. Pure C. |
| `src/hs_root.c` | `chroot` first, then the mounts. |
| `src/hs_preempt.c` | Seeded preemption and demotion of threads. Can be left out of the build. |
| `init/init.sh` | The generic init. |
| `build_image.sh` | Builds the base image: a base initrd plus one appended archive (init and `hs-launch`). |
| `programs/` | Test programs: `hs_case.c` (one case per name) and `lost_update.c` (two threads, never reads the seed). |
| `tools/` | `cpio_newc.py`, the small deterministic newc archive writer the image build uses. |
| `tests/` | Host unit tests, init model tests, build tests, the QEMU boot script and the end-to-end test. |

## What a seed changes

1. The guest's random numbers: 32 seed-derived bytes are added to the kernel pool, then the generator is reseeded.
2. The start phase: a seeded count of branches is burnt before the program starts.
3. Where threads are preempted: the launcher runs `SCHED_FIFO`; at seeded intervals it puts back what it demoted and
   may demote one user thread to `SCHED_IDLE` until the next point.

All three come from one stream. Each can be turned off for tests with `hs-launch run --off rng,phase,preempt|all`.
Items 1 and 2 are "1a" and item 3 is "1b"; `build_image.sh --features 1a|1b|both` builds either alone; the default is `1a`, because seeded preemption has not been shown to work on FreeBSD yet. `--launch-off LIST` builds a test-only control image (the launcher with those mechanisms off), recorded in `MANIFEST.txt` and printed on the console as `HS_IMAGE ... off=LIST`. The newc writer is `tools/cpio_newc.py`, used by default.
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
Output is cut after 512 KiB of console bytes: `HS_CUT`, and the rest is discarded.

## Tests

- `tests/run_unit.sh [CC]`: framing, escaping, the stream, the plan, the data files. Plain C11; macOS and Linux.
- `python3 -B tests/test_init.py` and `tests/test_hsframe.py`: init logic against fakes; the reference decoder.
- `tests/test_build.sh BASE CPIO_TOOL CC SCRATCH`: clean compile in all feature sets; byte-equal rebuilds.
- `tests/qemu_boot.py`: boots the built image in QEMU for function only. It says nothing about dhyve.
- `python3 -B tests/test_cpio_newc.py`: the archive writer, a pinned digest, and (with `HS_REFERENCE_CPIO_TOOL`) byte equality with the earlier tool.
- `tests/qemu_e2e.py`: builds a per-target image with the Rust code (`dhyve-user-tool`), boots it in QEMU and judges the real console with the Rust judge. Needs `HS_E2E_BASE`, `HS_E2E_KERNEL`, `HS_E2E_CC` and `qemu-system-x86_64`; skips with a message when any is missing.
