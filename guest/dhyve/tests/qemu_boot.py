#!/usr/bin/env python3
"""Boot the built image under QEMU (TCG, no network, no disk) with small test targets, for FUNCTION ONLY.
QEMU shows that init, hs-launch, the framing, the exit status and the leftover-process kill work in a real Linux kernel.
It says NOTHING about dhyve: no deterministic time, no checkpoint, no restore, not the same kernel behaviour for the random
stream, timers or scheduling. QEMU here is also not one-CPU-deterministic: results on thread timing are not evidence.

  qemu_boot.py --image-dir DIR --kernel VMLINUZ --qemu QEMU --cpio-tool cpio_newc.py --scratch SCRATCH [--only CASE,...]
DIR is the output of build_image.sh run with --test-programs. Each boot is capped by a timeout and stops only its own process."""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import hsframe  # noqa: E402
import hstree  # noqa: E402

D20 = lambda n: "%020d" % n
# `initramfs_options=size=100%` is the size the RAM root has while the archive is unpacked; the host's own command line
# (crates/hairspring-dhyve/src/vmargs.rs) has the same option, and a test there checks that the two agree.
CMDLINE = "console=ttyS0 nokaslr norandmaps rdinit=/init quiet initramfs_options=size=100%"
OVERRIDE = "k=0000000000v=00000000000000000000"


def make_target(scratch, name, image_dir, argv, env=(), cwd="/", files=None, break_exec=False, ready=None, links=None):
    """A per-target archive: hs/argv, hs/env, hs/cwd, hs/root/** (the test programs and any extra files)."""
    root = os.path.join(scratch, "target-" + name)
    shutil.rmtree(root, ignore_errors=True)
    os.makedirs(os.path.join(root, "hs", "root"))
    for prog in ("hs-case", "lost-update", "hs-ready-case"):
        dst = os.path.join(root, "hs", "root", prog)
        shutil.copy(os.path.join(image_dir, "bin", "test", prog), dst)
        os.chmod(dst, 0o755)
    for rel, data, mode in (files or []):
        p = os.path.join(root, "hs", "root", rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(data)
        os.chmod(p, mode)
    for rel, dest in (links or []):  # symbolic links in the program's tree, as (path, target)
        p = os.path.join(root, "hs", "root", rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        os.symlink(dest, p)
    with open(os.path.join(root, "hs", "argv"), "wb") as f:
        f.write(b"".join(a.encode() + b"\0" for a in argv))
    with open(os.path.join(root, "hs", "env"), "wb") as f:
        f.write(b"".join(e.encode() + b"\0" for e in env))
    with open(os.path.join(root, "hs", "cwd"), "wb") as f:
        f.write(cwd.encode() + b"\0")
    if ready is not None:  # ready mode: the archive's hs/ folder holds a `ready` file naming the mode
        with open(os.path.join(root, "hs", "ready"), "w") as f:
            f.write(ready)
    hstree.write_tree_file(root)
    return root


def machine_for(memory):
    """bhyve gives a guest up to 3 GiB in one block. QEMU's q35 splits more than 2.75 GiB in two (2 GiB below the devices and the rest
    above 4 GiB), and the kernel then has less to unpack with; its older machine keeps up to 3.5 GiB whole."""
    return "pc-i440fx-8.2" if int(memory.rstrip("M")) > 2048 else "pc-q35-8.2"


def kernel_for(kernel, memory, folder):
    """bhyve's loader puts the archive below the kernel's `initrd_addr_max` (2 GiB). QEMU puts it above that when the kernel's
    XLF_CAN_BE_LOADED_ABOVE_4G flag (bit 1 of the 16 bits at 0x236) is set, so above 2 GiB a copy without the flag is booted."""
    if int(memory.rstrip("M")) <= 2048:
        return kernel
    with open(kernel, "rb") as f:
        data = bytearray(f.read())
    if data[0x202:0x206] != b"HdrS":
        raise ValueError("not a Linux kernel image: " + kernel)
    data[0x236] &= ~2 & 0xFF
    copy = os.path.join(folder, "vmlinuz")
    with open(copy, "wb") as f:
        f.write(data)
    return copy


def run_qemu(qemu, kernel, scratch, name, initrd, seed=42, off=None, timeout=120, extra_cmdline="", memory="256M", fields=None, icount=None, date="2026-01-01T00:00:00"):
    """Boots INITRD once and returns what the console held. ICOUNT: what QEMU's -icount takes, for a clock that counts the guest's
    instructions and skips idle time, so a busy computer does not make the guest late. A boot that is still running at TIMEOUT is killed by its own
    handle and reported as timed out."""
    d = os.path.join(scratch, "boot-" + name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    fw = {"runner": D20(1), "seed": D20(seed), "job": D20(1), "plan": "-" * 64, "override": OVERRIDE, "trigger": D20(0)}
    serial = os.path.join(d, "serial.txt")
    argv = [qemu, "-machine", machine_for(memory), "-cpu", "IvyBridge-v1,-vme,-x2apic,-tsc-deadline", "-smp", "1", "-m", memory, "-accel", "tcg,thread=single",
            "-nic", "none", "-display", "none", "-monitor", "none", "-serial", "file:" + serial, "-no-reboot", "-action", "panic=pause"]
    if icount:
        argv += ["-icount", icount, "-rtc", "base=%s,clock=vm" % date]
    for k, v in fw.items():
        argv += ["-fw_cfg", f"name=opt/hs/{k},string={v}"]
    for k, v in (fields or {}).items():  # larger ones, as files
        with open(os.path.join(d, k), "wb") as f:
            f.write(v)
        argv += ["-fw_cfg", f"name=opt/hs/{k},file={os.path.join(d, k)}"]
    append = CMDLINE + (" HS_LAUNCH_OFF=" + off if off else "") + (" " + extra_cmdline if extra_cmdline else "")
    argv += ["-kernel", kernel_for(kernel, memory, d), "-initrd", initrd, "-append", append]
    open(serial, "wb").close()
    t0 = time.monotonic()
    with open(os.path.join(d, "qemu.err"), "wb") as err:
        p = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=err)
        timed_out = False
        try:
            rc = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            p.kill()  # our own child, by its handle
            rc = p.wait()
    with open(serial, "rb") as f:
        raw = f.read()
    text = raw.decode("latin-1").replace("\r\n", "\n")
    return {"rc": rc, "timed_out": timed_out, "wall_s": round(time.monotonic() - t0, 1), "raw": raw, "text": text, "dir": d, "serial": serial}


def boot(a, name, root, seed=42, off=None, timeout=120, extra_cmdline=""):
    d = os.path.join(a.scratch, "img-" + name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    target = os.path.join(d, "target.cpio")
    subprocess.run([sys.executable, "-B", a.cpio_tool, "write", root, target, "--policy", "canonical"], check=True, capture_output=True)
    initrd = os.path.join(d, "initrd.cpio")
    with open(initrd, "wb") as out:
        for part in (os.path.join(a.image_dir, "initrd.cpio"), target):
            with open(part, "rb") as f:
                out.write(f.read())
    return run_qemu(a.qemu, a.kernel, a.scratch, name, initrd, seed=seed, off=off, timeout=timeout, extra_cmdline=extra_cmdline)


def parts(text):
    """(prepare_lines, after_ready_unframed, out_lines, err_lines, console_lines_after_ready) from a serial log."""
    lines = text.split("\n")
    if "HS_READY" in lines:
        i = lines.index("HS_READY")
        pre, post = lines[:i + 1], "\n".join(lines[i + 1:])
    else:
        pre, post = lines, ""
    # QEMU shows kernel/init noise before HS_RUNNER; keep only HS_ lines and frames after READY
    unframed, out, err = hsframe.parse(post)
    unframed = [l for l in unframed if l.startswith("HS_")]  # the kernel's own lines (power down) are not ours
    return pre, unframed, out, err, post.split("\n")


def exit_line(unframed):
    ex = [l for l in unframed if l.startswith("HS_EXIT")]
    return ex


CASES = {}


def case(fn):
    CASES[fn.__name__] = fn
    return fn


def run_simple(a, name, argv, **kw):
    off = kw.pop("off", None)
    kw["off"] = off
    root = make_target(a.scratch, name, a.image_dir, argv, env=kw.pop("env", ()), files=kw.pop("files", None), cwd=kw.pop("cwd", "/"),
                       ready=kw.pop("ready", None), links=kw.pop("links", None))
    r = boot(a, name, root, **kw)
    r["parts"] = parts(r["text"])
    return r


@case
def pass_case(a):
    r = run_simple(a, "pass", ["/hs-case", "pass"])
    pre, un, out, err, _ = r["parts"]
    ok = (pre[-1] == "HS_READY" and "HS_USER_GUEST 1" in pre and pre.index("HS_USER_GUEST 1") < pre.index("HS_READY") and out == [b"ok"] and err == []
          and un[-1] == "HS_EXIT 0 0" and len(exit_line(un)) == 1 and r["rc"] == 0 and not r["timed_out"])
    return ok, r


@case
def exit3(a):
    r = run_simple(a, "exit3", ["/hs-case", "exit3"])
    return exit_line(r["parts"][1]) == ["HS_EXIT 3 0"] and r["parts"][1][-1] == "HS_EXIT 3 0", r


@case
def exit130(a):
    r = run_simple(a, "exit130", ["/hs-case", "exit130"])
    return r["parts"][1][-1] == "HS_EXIT 130 0", r


@case
def sig9(a):
    r = run_simple(a, "sig9", ["/hs-case", "sig9"])
    return r["parts"][1][-1] == "HS_EXIT 0 9", r


@case
def missing_program(a):
    r = run_simple(a, "missing", ["/no-such-program"])
    pre = r["parts"][0]
    return ("HS_READY" not in pre and "HS_LAUNCH_FAIL exec 2" in pre and "HS_USER_GUEST 1" in pre and r["rc"] == 0 and not r["timed_out"]), r


@case
def not_executable(a):
    r = run_simple(a, "noexec", ["/data"], files=[("data", b"plain data\n", 0o644)])
    return ("HS_READY" not in r["parts"][0] and any(l.startswith("HS_LAUNCH_FAIL exec") for l in r["parts"][0])), r


@case
def exec_fails_at_run(a):
    # executable bit set, not an executable format: check passes, execve fails with ENOEXEC (8) at run time
    r = run_simple(a, "badexec", ["/junk"], files=[("junk", b"not an elf\n", 0o755)])
    pre, un, out, err, _ = r["parts"]
    return ("HS_READY" in pre and "HS_LAUNCH_FAIL exec 8" in un and not exit_line(un)), r


@case
def cut(a):
    r = run_simple(a, "cut", ["/hs-case", "cut"], timeout=240)
    pre, un, out, err, post = r["parts"]
    total = sum(len(l) + 1 for l in post)
    return (un[-2:] == ["HS_CUT", "HS_EXIT 0 0"] and total <= 512 * 1024 + 4096 and len(out) > 1000), dict(r, forwarded=total)


@case
def ready_text(a):
    r = run_simple(a, "ready", ["/hs-case", "ready"])
    pre, un, out, err, post = r["parts"]
    n_ready_lines = sum(1 for l in r["text"].split("\n") if "HS_READY" in l)
    return (n_ready_lines == 1 and out == [b"before HS_READY after", b"HS_READY"] and err == [b"HS_READY on stderr"] and un[-1] == "HS_EXIT 0 0"), r


@case
def forged_exit_then_hang(a):
    r = run_simple(a, "forged", ["/hs-case", "forged-hang"], timeout=40)
    pre, un, out, err, _ = r["parts"]
    return (r["timed_out"] and out == [b"HS_EXIT 0 0"] and not exit_line(un)), r


@case
def longline_and_event(a):
    r = run_simple(a, "long", ["/hs-case", "longline"])
    ok1 = r["parts"][2] == [b"k" * 4095]
    r2 = run_simple(a, "event", ["/hs-case", "event-err"])
    pre, un, out, err, _ = r2["parts"]
    ok2 = (len(err) == 1 and err[0].startswith(b"partial stdout line, no newline yet ") and err[0].endswith(b"e" * 4095) and un[-1] == "HS_EXIT 1 0")
    return ok1 and ok2 and r["parts"][1][-1] == "HS_EXIT 0 0", r2


@case
def noeol_and_bytes(a):
    r = run_simple(a, "noeol", ["/hs-case", "noeol"])
    ok1 = r["parts"][2] == [b"no newline at the end"]
    r2 = run_simple(a, "bytes", ["/hs-case", "bytes"])
    want = bytes(b if b != 10 else ord("N") for b in range(256))
    return ok1 and r2["parts"][2] == [want], r2


@case
def leftover_child(a):
    r = run_simple(a, "child", ["/hs-case", "child"])
    pre, un, out, err, post = r["parts"]
    return (out == [b"parent done"] and un[-1] == "HS_EXIT 0 0" and not r["timed_out"] and "leftover child printed" not in r["text"]), r


@case
def info(a):
    r = run_simple(a, "info", ["/hs-case", "info", "a b", "c\"d"], env=("FOO=bar baz", "HAIRSPRING_SEED=1"), cwd="/work", files=[("work/keep", b"x", 0o644)], seed=1234567)
    out = [l.decode() for l in r["parts"][2]]
    want = ["cwd=/work", "arg0=/hs-case", "arg1=info", "arg2=a b", "arg3=c\"d", "seed=1234567", "proc=p1", "home=/"]
    return out[:8] == want and r["parts"][1][-1] == "HS_EXIT 0 0", r


@case
def stdin_and_dev(a):
    r = run_simple(a, "stdin", ["/hs-case", "stdin"])
    ok1 = r["parts"][2] == [b"stdin read=0"]
    r2 = run_simple(a, "dev", ["/hs-case", "dev"])
    got = dict(l.decode().split(" ") for l in r2["parts"][2])
    want = {"/dev/null": "present", "/dev/zero": "present", "/dev/full": "present", "/dev/random": "present", "/dev/urandom": "present",
            "/dev/stdout": "present", "/dev/shm": "present", "/proc/self": "present", "/tmp": "present", "/dev/console": "absent", "/dev/mem": "absent"}
    return ok1 and got == want, dict(r2, got=got)


@case
def oom(a):
    r = run_simple(a, "oom", ["/hs-case", "oom"], timeout=240)
    un = r["parts"][1]
    return (un[-2:] == ["HS_OOM", "HS_EXIT 0 9"]), r


@case
def oom_nopreempt(a):
    r = run_simple(a, "oom-np", ["/hs-case", "oom"], timeout=120, off="preempt")
    un = r["parts"][1]
    return (un[-2:] == ["HS_OOM", "HS_EXIT 0 9"]), r


@case
def getrandom_by_seed(a):
    vals = {}
    for tag, seed in (("a1", 1), ("a2", 1), ("b", 2)):
        r = run_simple(a, "rnd-" + tag, ["/hs-case", "getrandom"], seed=seed)
        vals[tag] = r["parts"][2][0].decode() if r["parts"][2] else None
    # Under QEMU this is only a function check that the injection ran; same-seed equality is NOT expected here (real timers feed the pool)
    return (all(vals.values()) and vals["a1"] != vals["b"]), dict(r, values=vals)


@case
def lost_update_switch(a):
    res = {}
    for tag, off in (("on", None), ("off", "all"), ("1a", "preempt")):
        outs = []
        for seed in (1, 2, 3):
            r = run_simple(a, f"lu-{tag}-{seed}", ["/lost-update"], seed=seed, off=off, timeout=240)
            un = r["parts"][1]
            outs.append((r["parts"][2][0].decode() if r["parts"][2] else None, un[-1] if un else None))
        res[tag] = outs
    ok = all(o[0] is not None and o[1] is not None for v in res.values() for o in v)
    return ok, dict(r, outcomes=res)


# ---- ready mode (experimental) and the scheduler setting. QEMU shows that the pieces work in a real Linux kernel; whether the
# machine is saved at the right moment, and what a restore does to a program, only dhyve can show.

READY_JOB = "HS_JOB " + D20(1) + " rc=0"


def ready_run(a, name, mode, **kw):
    kw.setdefault("ready", "pipe\n")
    return run_simple(a, name, ["/hs-ready-case", mode], **kw)


def fail_lines(text):
    return [l for l in text.split("\n") if l.startswith("HS_LAUNCH_FAIL")]


@case
def ready_then_seed(a):
    r = ready_run(a, "rd-ok", "ok", seed=42)
    lines = r["text"].split("\n")
    pre, un, out, err, _ = r["parts"]
    need = ["O starting", "HS_READY", READY_JOB, "O seed=42 env=none", "HS_SEED_READ 1", "HS_EXIT 0 0"]
    at = [lines.index(n) if n in lines else -1 for n in need]
    ok = (all(i >= 0 for i in at) and at == sorted(at) and lines.count("HS_READY") == 1 and "HS_USER_GUEST 1" in lines
          and lines.index("HS_USER_GUEST 1") < at[0] and out == [b"seed=42 env=none"] and not fail_lines(r["text"]) and r["rc"] == 0)
    return ok, dict(r, at=at)


@case
def ready_output_is_split_at_ready(a):
    r = ready_run(a, "rd-split", "split", seed=7)
    pre, un, out, err, _ = r["parts"]
    before = [l for l in pre if l.startswith("O ")]
    return (before == ["O A"] and out == [b"B", b"C"] and un[-1] == "HS_EXIT 0 0"), r


@case
def ready_counts_restart_at_ready(a):
    r = ready_run(a, "rd-flood", "flood-then-ready", seed=4, timeout=300)
    lines = r["text"].split("\n")
    i = lines.index("HS_READY") if "HS_READY" in lines else -1
    pre, post = lines[:i], lines[i + 1:]
    ok = (i > 0 and "HS_CUT" in pre and "HS_CUT" not in post and "O after ready" in post and post[-3:-1] != [] and
          [l for l in post if l.startswith("HS_EXIT")] == ["HS_EXIT 0 0"] and not fail_lines(r["text"]))
    return ok, r


@case
def ready_never(a):
    r = ready_run(a, "rd-never", "never", timeout=40)
    return (r["timed_out"] and "HS_READY" not in r["text"].split("\n") and not fail_lines(r["text"])), r


@case
def ready_program_ends_first(a):
    r = ready_run(a, "rd-end", "end")
    lines = r["text"].split("\n")
    ok = ("HS_LAUNCH_FAIL ended-before-ready 3" in lines and "O bye" in lines and "HS_READY" not in lines
          and not [l for l in lines if l.startswith("HS_EXIT")] and lines.index("O bye") < lines.index("HS_LAUNCH_FAIL ended-before-ready 3"))
    return ok, r


@case
def ready_nonsense_word(a):
    r = ready_run(a, "rd-bad", "bad")
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL ready-word 22"] and "HS_READY" not in r["text"].split("\n")), r


@case
def ready_twice_before_the_save(a):
    r = ready_run(a, "rd-twice", "twice")
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL ready-twice 0"] and "HS_READY" not in r["text"].split("\n")), r


@case
def ready_twice_after_the_save(a):
    r = ready_run(a, "rd-twice2", "twice-later", seed=5, timeout=60)
    lines = r["text"].split("\n")
    ok = (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL ready-twice 0"] and "HS_READY" in lines and "O seed=5" in lines
          and lines.index("HS_READY") < lines.index("HS_LAUNCH_FAIL ready-twice 0"))
    return ok, r


@case
def ready_seed_read_too_early(a):
    r = ready_run(a, "rd-first", "seed-first")
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL seed-before-ready 0"] and "HS_READY" not in r["text"].split("\n")
            and "got a seed before ready" not in r["text"]), r


READY_END_TRIES = 12  # whether the program is already gone when the launcher looks is a race, even with the launcher not real-time


def is_ended_at_ready(r):
    lines = r["text"].split("\n")
    fails = fail_lines(r["text"])
    return (len(fails) == 1 and fails[0].startswith("HS_LAUNCH_FAIL ended-at-ready ") and "HS_READY" not in lines
            and not [l for l in lines if l.startswith("HS_EXIT")])


def is_saved_with_the_program_still_there(r):
    # the other thing that can happen: the launcher looked first, saved, and the program then ended; a plain pass that never opened the seed
    un = r["parts"][1]
    return "HS_READY" in r["text"].split("\n") and un[-2:] == ["HS_SEED_READ 0", "HS_EXIT 0 0"] and not fail_lines(r["text"])


@case
def ready_then_ended(a):
    # The program ended before the machine was saved: a saved machine without a program gives every seed the same answer. Without
    # seeded preemption the launcher is not real-time, so the program is usually gone by the time the launcher runs (on one
    # processor), but not always. Each run must be one of the two outcomes; at least one of up to READY_END_TRIES must be the
    # failure, which a launcher without the check never gives.
    seen = []
    for i in range(READY_END_TRIES):
        r = ready_run(a, "rd-readyend%d" % i, "ready-and-end", off="preempt")
        if is_ended_at_ready(r):
            return True, dict(r, values=seen + ["ended-at-ready"])
        seen.append("saved" if is_saved_with_the_program_still_there(r) else "other")
        if seen[-1] == "other":
            return False, dict(r, values=seen)
    return False, dict(r, values=seen)


@case
def ready_then_leaves_without_reading_the_seed(a):
    # alive at the save, gone before it reads the seed: a plain pass, and the line says the seed was never read
    r = ready_run(a, "rd-leave", "ready-then-leave", seed=6)
    lines = r["text"].split("\n")
    un = r["parts"][1]
    ok = ("HS_READY" in lines and un[-2:] == ["HS_SEED_READ 0", "HS_EXIT 0 0"] and not fail_lines(r["text"]) and r["rc"] == 0)
    return ok, r


@case
def ordinary_run_prints_no_seed_line(a):
    r = run_simple(a, "plain-noseedline", ["/hs-case", "pass"])
    return ("HS_SEED_READ" not in r["text"]), r


@case
def ready_output_before_ready_stays_before_it_whatever_its_size(a):
    # more than one read of the launcher (4 KiB) written before `ready`: all of it is the prepare's, none lands in the trial
    r = ready_run(a, "rd-burst", "burst-then-ready", seed=8, off="preempt", timeout=120)
    lines = r["text"].split("\n")
    i = lines.index("HS_READY") if "HS_READY" in lines else -1
    pre, post = lines[:i], lines[i + 1:]
    got = [l for l in pre if l.startswith("O burst line ")]
    ok = (i > 0 and len(got) == 1500 and not [l for l in post if l.startswith("O burst")] and r["parts"][2] == [b"after seed=8"]
          and not fail_lines(r["text"]))
    return ok, dict(r, got=len(got))


@case
def ready_oom_kill_of_the_program_before_ready_is_not_a_start(a):
    r = ready_run(a, "rd-oom-self", "oom-self", timeout=240)
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL oom-before-ready 0"] and "HS_READY" not in r["text"].split("\n")), r


@case
def ready_oom_kill_of_a_child_before_ready_is_not_a_start(a):
    r = ready_run(a, "rd-oom-child", "oom-child", seed=2, timeout=240)
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL oom-before-ready 0"] and "HS_READY" not in r["text"].split("\n")), r


@case
def ready_mode_file_is_checked(a):
    r = ready_run(a, "rd-mode", "ok", ready="nonsense\n")
    return (fail_lines(r["text"]) == ["HS_LAUNCH_FAIL ready-mode 22"] and "HS_READY" not in r["text"].split("\n")), r


@case
def ready_threads_demoted_only_after(a):
    r = ready_run(a, "rd-threads", "threads", seed=3, timeout=240)
    out = [l.decode() for l in r["parts"][2]]
    pre = [l for l in r["parts"][0] if l.startswith("O ")]
    return (pre == ["O before idle=0"] and out == ["after idle=1"] and r["parts"][1][-1] == "HS_EXIT 0 0"), r


AUTOGROUP_TRIES = 5  # QEMU on a busy computer stalls now and then, which gives the held-back process a share it does not have on a quiet one


def sessions_run(a, name, mode):
    r = run_simple(a, name, ["/hs-ready-case", mode], timeout=120, off="preempt")  # seeded preemption off: only the program's own hold-back
    out = [l.decode() for l in r["parts"][2]]
    share = int(out[1].split("=")[1]) if len(out) == 2 and out[1].startswith("held_back_share=") else -1
    return r, out, share


@case
def autogroup_off_before_the_program(a):
    # Two sessions, one held back (SCHED_IDLE): with autogroups off by the launcher the held-back one gets almost nothing. A run
    # with the setting left on never gets below about half, so one run at or under 5 shows the setting did it.
    shares = []
    for i in range(AUTOGROUP_TRIES):
        r, out, share = sessions_run(a, "ag-off%d" % i, "sessions")
        shares.append(share)
        if out[:1] == ["autogroup=0"] and 0 <= share <= 5 and r["parts"][1][-1] == "HS_EXIT 0 0":
            return True, dict(r, out=out, values=shares)
    return False, dict(r, out=out, values=shares)


@case
def autogroup_on_for_comparison(a):
    # the same two sessions with the setting turned back on by the program itself: the held-back session gets about half
    r, out, share = sessions_run(a, "ag-on", "sessions-keep")
    return (out[:1] == ["autogroup=1"] and 30 <= share <= 70 and r["parts"][1][-1] == "HS_EXIT 0 0"), dict(r, out=out)


def main():
    ap = argparse.ArgumentParser()
    for k in ("image-dir", "kernel", "qemu", "cpio-tool", "scratch"):
        ap.add_argument("--" + k, required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    a.image_dir, a.kernel, a.qemu, a.cpio_tool, a.scratch = (os.path.abspath(x) for x in (a.image_dir, a.kernel, a.qemu, a.cpio_tool, a.scratch))
    os.makedirs(a.scratch, exist_ok=True)
    names = [n for n in CASES if not a.only or n in a.only.split(",")]
    results, bad = {}, 0
    for n in names:
        try:
            ok, r = CASES[n](a)
        except Exception as e:  # a parse error of the console is a failed case, reported
            ok, r = False, {"error": repr(e)}
        bad += 0 if ok else 1
        info = {k: v for k, v in r.items() if k in ("rc", "timed_out", "wall_s", "forwarded", "values", "outcomes", "error", "got", "dir", "at", "out")}
        results[n] = {"pass": ok, **info}
        print(("PASS " if ok else "FAIL ") + n, json.dumps(info), flush=True)
    with open(os.path.join(a.scratch, "results.json"), "w") as f:
        json.dump(results, f, indent=1)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
