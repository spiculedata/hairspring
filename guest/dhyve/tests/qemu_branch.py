#!/usr/bin/env python3
"""The launcher's second look at its seed, in a real kernel under QEMU, for FUNCTION ONLY: a machine is saved while the
program runs (QEMU's own migration to a file) and is started again from there with the same or another number in opt/hs/look. QEMU's time is not
deterministic, so nothing here says that two runs on the real machine are equal; the machine tests show that. Only compose_case runs with
a steady time and without RDRAND (STEADY), so that its numbers can be compared to the end.

Needs an image built with `build_image.sh --branch-points --test-programs`. When it was built with --compose too, two services of a
Compose plan are saved and started again in the same way.
  qemu_branch.py --image-dir DIR --kernel VMLINUZ --cc MUSL_CC --scratch NEW_DIR [--qemu QEMU]"""
import argparse
import json
import os
import re
import socket
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import composekit  # noqa: E402
import qemu_boot  # noqa: E402

GUEST = os.path.dirname(HERE)
BOOT_SECONDS = 180
FAULTS_FIELD = 4096
SAVE_AFTER = "tick 40 "
# Linux mixes the time-stamp counter, the times of interrupts and RDRAND into its random numbers again and again: every second or so at
# first, later less often. QEMU takes the first two from the computer's clock and RDRAND from its random source, so each copy of a save
# would go its own way from the next time on. Here time follows the count of instructions and there is no RDRAND.
CPU = "IvyBridge-v1,-vme,-x2apic,-tsc-deadline"
STEADY = ["-icount", "shift=2,sleep=off", "-rtc", "base=2026-01-01,clock=vm"]


class Machine:
    """One QEMU with a control socket. It is stopped by its own handle."""

    def __init__(self, a, folder, initrd, seed, look, incoming=None, memory="256M", ask=None, faults=None, date=None, steady=False):
        os.makedirs(folder)
        self.serial = os.path.join(folder, "serial.txt")
        # A socket's path is short, so it is named from inside its folder.
        fw = {"runner": 1, "seed": seed, "job": seed, "trigger": 0, "look": look}
        argv = [a.qemu, "-machine", "pc-q35-8.2", "-cpu", CPU + (",-rdrand" if steady else ""), "-smp", "1", "-m", memory,
                "-accel", "tcg,thread=single", "-nic", "none", "-display", "none", "-monitor", "none", "-no-reboot",
                "-serial", "file:serial.txt", "-qmp", "unix:qmp,server=on,wait=off"]
        for k, v in fw.items():
            argv += ["-fw_cfg", "name=opt/hs/%s,string=%020d" % (k, v)]
        argv += ["-fw_cfg", "name=opt/hs/plan,string=" + "-" * 64, "-fw_cfg", "name=opt/hs/override,string=" + qemu_boot.OVERRIDE]
        if ask is not None:
            with open(os.path.join(folder, "ask"), "wb") as f:
                f.write(ask)
            argv += ["-fw_cfg", "name=opt/hs/ask,file=ask"]
        if faults is not None:
            with open(os.path.join(folder, "faults"), "wb") as f:
                f.write(faults.encode().ljust(FAULTS_FIELD))
            argv += ["-fw_cfg", "name=opt/hs/faults,file=faults"]
        argv += ["-kernel", a.kernel, "-initrd", initrd, "-append", qemu_boot.CMDLINE]
        if date:
            argv += ["-rtc", "base=" + date]
        if steady:
            argv += STEADY
        if incoming:
            argv += ["-incoming", "file:" + incoming]
        self.err = open(os.path.join(folder, "qemu.err"), "wb")
        self.p = subprocess.Popen(argv, cwd=folder, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=self.err)
        self.folder = folder

    def text(self):
        with open(self.serial, "rb") as f:
            return f.read().decode("latin-1").replace("\r\n", "\n")

    def wait_for(self, part):
        end = time.monotonic() + BOOT_SECONDS
        while time.monotonic() < end:
            if os.path.exists(self.serial) and part in self.text():
                return
            if self.p.poll() is not None:
                break
            time.sleep(0.05)
        raise SystemExit("never saw %r:\n%s" % (part, self.text()[-2000:]))

    def ask(self, *commands):
        """Gives the commands in turn and returns the last answer."""
        old = os.getcwd()
        os.chdir(self.folder)
        try:
            s = socket.socket(socket.AF_UNIX)
            end = time.monotonic() + BOOT_SECONDS
            while True:
                try:
                    s.connect("qmp")
                    break
                except OSError:
                    if time.monotonic() > end:
                        raise
                    time.sleep(0.05)
        finally:
            os.chdir(old)
        with s, s.makefile("rw") as f:
            f.readline()
            answer = None
            for name, args in (("qmp_capabilities", {}),) + commands:
                f.write(json.dumps({"execute": name, "arguments": args}) + "\n")
                f.flush()
                while True:
                    reply = json.loads(f.readline())
                    if "error" in reply:
                        raise SystemExit(reply["error"])
                    if "return" in reply:
                        answer = reply["return"]
                        break
            return answer

    def wait_status(self, name, wanted):
        end = time.monotonic() + BOOT_SECONDS
        while time.monotonic() < end:
            status = self.ask((name, {})).get("status")
            if status == wanted:
                return
            time.sleep(0.1)
        raise SystemExit("%s is %s, not %s" % (name, status, wanted))

    def save(self, path, quit=True):
        """A machine that does not quit can go on, as if it had not been saved."""
        self.ask(("stop", {}), ("migrate", {"uri": "file:" + path}))
        self.wait_status("query-migrate", "completed")
        if not quit:
            return
        self.ask(("quit", {}))
        self.p.wait(timeout=30)

    def go_on(self):
        """A machine that was stopped when it was saved is stopped when it is restored."""
        self.wait_status("query-status", "paused")
        self.ask(("cont", {}))
        return self

    def finish(self):
        self.p.wait(timeout=BOOT_SECONDS)
        return self.text()

    def stop(self):
        if self.p.poll() is None:
            self.p.kill()
            self.p.wait()
        self.err.close()


def case(a, mode, check):
    root = qemu_boot.make_target(a.scratch, mode, a.image_dir, ["/hs-branch-case", mode], ready=a.ready_text if mode == "ready" else None)
    program = os.path.join(root, "hs", "root", "hs-branch-case")
    build(a, program)
    with open(os.path.join(root, "hs", "branch"), "w") as f:
        f.write("seed\n")
    qemu_boot.hstree.write_tree_file(root)
    target = os.path.join(a.scratch, mode + ".cpio")
    subprocess.run([sys.executable, "-B", os.path.join(GUEST, "tools", "cpio_newc.py"), "write", root, target, "--policy", "canonical"],
                   check=True, capture_output=True)
    initrd = os.path.join(a.scratch, mode + "-initrd.cpio")
    with open(initrd, "wb") as out:
        for part in (os.path.join(a.image_dir, "initrd.cpio"), target):
            with open(part, "rb") as f:
                out.write(f.read())
    save = os.path.join(a.scratch, mode + ".save")
    machines = []

    def machine(name, seed, look, incoming=None):
        machines.append(Machine(a, os.path.join(a.scratch, mode + "-" + name), initrd, seed, look, incoming))
        return machines[-1]

    try:
        first = machine("first", 42, 0)
        first.wait_for(SAVE_AFTER)
        first.save(save)
        check(mode, "nothing is said before the save", "HS_BRANCH" not in first.text())
        check(mode, "the file held the seed", file_seeds(first.text())[-1:] == ["42"])
        for name, seed, look in (("unchanged", 42, 0), ("same seed", 42, 1), ("other", 77, 1), ("largest", 2**64 - 1, 2**64 - 1)):
            text = machine(name.replace(" ", "-"), seed, look, save).go_on().finish()
            said = re.findall(r"^HS_BRANCH .*$", text, re.M)
            check(mode, name + ": the program ran to its end", "tick 199 " in text and "HS_EXIT 0 0" in text)
            check(mode, name + ": it did not start again", "HS_READY" not in text and "HS_JOB" not in text and "tick 0 " not in text)
            check(mode, name + ": said " + repr(said), said == ([] if look == 0 else ["HS_BRANCH %d" % seed]))
            check(mode, name + ": the file has the seed now given", file_seeds(text) == ([] if seed == 42 else [str(seed)]))
            if mode == "ready":
                check(mode, name + ": the program was given the seed", "program seed %d\n" % seed in text)
    finally:
        for m in machines:
            m.stop()


def file_seeds(text, service=""):
    """What the program found in /run/hairspring/seed, each time that it changed."""
    return re.findall(r"^O%s file (\d+)$" % service, text, re.M)


def build(a, program):
    subprocess.run([a.cc, "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-static", "-D_GNU_SOURCE", "-o", program,
                    os.path.join(GUEST, "programs", "hs_branch_case.c")], check=True)


def compose_case(a, check):
    """Two services that each print random bytes of the kernel all the time. After the save the numbers go on as they do in the machine
    that was saved when nothing new is given, and both services get others when it is. The second copy finds another seed, but not the
    number that tells it to take one: a guest that takes it all the same, or starts its numbers again by itself, draws others."""
    program = os.path.join(a.scratch, "hs-branch-case")
    build(a, program)
    with open(program, "rb") as f:
        image = composekit.Tree().file("x", f.read(), 0o755).dir("tmp", 0o1777).dir("etc")
    run = ["/x", "plain", "100000"]  # to the end of the test: the disk takes a while to fill
    fills = ["/x", "full"]  # the seed's file has to be replaced then too
    text = composekit.plan([], [composekit.service("side", run), composekit.service("check", fills, test=True)])
    initrd = os.path.join(a.scratch, "compose-initrd.cpio")
    with open(initrd, "wb") as out, open(os.path.join(a.image_dir, "initrd-compose.cpio"), "rb") as f:
        out.write(f.read())
        out.write(composekit.archive(text, [image], branch="seed\n"))
    save = os.path.join(a.scratch, "compose.save")
    machines = []

    def machine(name, seed, look, incoming=None):
        machines.append(Machine(a, os.path.join(a.scratch, "compose-" + name.replace(" ", "-")), initrd, seed, look, incoming, "512M", steady=True))
        return machines[-1]

    def numbers(text, n):
        return [l.split()[2] for l in composekit.Console(text).of(n) if l.startswith("tick ")]

    def ok(what, right):
        check("compose", what, right)

    try:
        first = machine("first", 42, 0)
        first.wait_for("O1 " + SAVE_AFTER)
        first.save(save, quit=False)
        ok("nothing is said before the save", "HS_BRANCH" not in first.text())
        ok("the disk is full", "O1 disk full\n" in first.text())
        ok("the file held 0 and then the seed", [file_seeds(first.text(), n) for n in (0, 1)] == [["0", "42"], ["42"]])
        first.ask(("cont", {}))
        text = first.finish()
        never = [numbers(text, n) for n in (0, 1)]
        after = {}
        for name, seed, look in (("unchanged", 42, 0), ("seed not told", 77, 0), ("same seed", 42, 1), ("other", 77, 1)):
            text = machine(name, seed, look, save).go_on().finish()
            c = composekit.Console(text)
            said = c.our("HS_BRANCH")
            after[name] = [numbers(text, n) for n in (0, 1)]
            ok(name + ": the test ran to its end", c.our()[-1:] == ["HS_EXIT 0 0"] and "O1 tick 199 " in text)
            ok(name + ": nothing started again", not c.our("HS_READY") and not c.our("HS_JOB") and not c.our("HS_SVC 0") and not c.our("HS_SVC 1"))
            ok(name + ": the file has the seed now given in both", [file_seeds(text, n) for n in (0, 1)] == [[] if seed == 42 or look == 0 else [str(seed)]] * 2)
            ok(name + ": said " + repr(said), said == ([] if look == 0 else ["HS_BRANCH %d" % seed]))
        for n, who in ((0, "side"), (1, "test")):
            for name in ("unchanged", "seed not told"):
                mine = after[name][n]
                want = never[n][-len(mine):]  # from the save on
                same = next((i for i, (x, y) in enumerate(zip(mine, want)) if x != y), min(len(mine), len(want)))
                ok("%s: %s: the numbers of the machine that was saved, to the end (%d of %d)" % (who, name, same, len(mine)), mine == want and len(mine) > 100)
        known = {x for name in ("unchanged", "seed not told", "same seed") for s in after[name] for x in s}
        for n, who in ((0, "side"), (1, "test")):
            mine = after["other"][n]
            old = len([x for x in mine if x in known])
            ok("%s: other numbers with the other seed (%d of %d are old)" % (who, old, len(mine)), len(mine) > 100 and old <= 2)
    finally:
        for m in machines:
            m.stop()


# How much too early, in ms, a moment of the window can look when it is counted from the time of the `go` line: the guest reads the clock for
# the start of the window, and once more, a little later, for that line.
EARLY_MS = 1


def schedule(start, *faults):
    """faults: (kind, service, start ms, length ms, amount)."""
    lines = ["fault %d %s %s - %d %d %d 0" % (n + 1, kind, service, at * 10**6, long * 10**6, amount) for n, (kind, service, at, long, amount) in enumerate(faults)]
    return "\n".join(["hs-faults 1", "run 8000000000 " + start] + lines + ["end %d" % len(faults)]) + "\n"


def faults_case(a, check):
    """A machine that is saved while a service is paused by a fault, and goes on with another seed and that seed's faults: the pause ends
    when it was to end, what had not begun never comes, and of the new ones those that are still to come do."""
    program = os.path.join(a.scratch, "hs-branch-case-faults")
    build(a, program)
    with open(program, "rb") as f:
        image = composekit.Tree().file("x", f.read(), 0o755).dir("tmp", 0o1777).dir("etc")
    text = composekit.plan([], [composekit.service("side", ["/x", "plain", "100000"]), composekit.service("check", ["/x", "plain"], test=True)])
    initrd = os.path.join(a.scratch, "faults-initrd.cpio")
    with open(initrd, "wb") as out, open(os.path.join(a.image_dir, "initrd-compose.cpio"), "rb") as f:
        out.write(f.read())
        out.write(composekit.archive(text, [image], branch="seed\n", faults="schedule\n"))
    machines = []

    def machine(name, seed, look, faults, incoming=None, date=None):
        machines.append(Machine(a, os.path.join(a.scratch, "faults-" + name), initrd, seed, look, incoming, "512M", faults=faults, date=date))
        return machines[-1]

    def ok(what, right):
        check("faults", what, right)

    old = (("pause", 0, 1500, 1024, 0), ("clock", "-", 6000, 500, 100000))
    new = (("clock", "-", 100, 500, 7000), ("clock", "-", 4000, 500, 5000), ("pause", 0, 5000, 300, 0))

    def events(text):
        return [e for e in composekit.Console(text).events() if e[2] not in ("start", "healthy")]

    def words(found):
        return [(e[2], e[4]) for e in found]

    try:
        save = os.path.join(a.scratch, "faults.save")
        first = machine("first", 42, 0, schedule("test", *old))
        first.wait_for(" pause 0 on:1\n")
        first.save(save)
        before = events(first.text())
        ok("it was saved while the service was paused", words(before) == [("go", "-"), ("pause", "on:1")])
        began = before[0][1]
        runs = {"unchanged": (42, 0, old, [("resume", "off:1"), ("clock", "on:2"), ("clock", "off:2"), ("over", "-")]),
                "other": (77, 1, new, [("resume", "off:1"), ("clock", "on:3"), ("clock", "off:3"), ("pause", "on:4"), ("resume", "off:4"), ("over", "-")])}
        for name, (seed, look, faults, wanted) in runs.items():
            text = machine(name, seed, look, schedule("test", *faults), save).go_on().finish()
            found = events(text)
            taken = [e for e in found if e[2] == "branch"]
            rest = [e for e in found if e[2] != "branch"]
            ok(name + ": the trial ran to its end", "HS_EXIT 0 0" in text)
            ok(name + ": the events go on from the save's", [e[0] for e in before + found] == list(range(before[0][0], before[0][0] + len(before + found))))
            ok(name + ": did " + repr(words(rest)), words(rest) == wanted)
            if look == 0:
                ok(name + ": took no new faults", not taken)
                continue
            said = re.fullmatch(r"seed:77,at:(\d+)", taken[0][4]) if len(taken) == 1 else None
            ok(name + ": said once that it took the new ones: " + repr(words(taken)), said is not None)
            late = taken[0][1] - began - int(said.group(1)) if said else -1
            ok(name + ": at the moment it says (%d us before the line)" % (late // 1000), said is not None and -EARLY_MS * 10**6 <= late < 10**9)
            at = [(e[1] - began) / 10**6 for e in rest]
            due = [1500 + 1024, 4000, 4500, 5000, 5300, 8000]
            ok(name + ": each at its time: " + repr(at), len(at) == len(due) and all(d - EARLY_MS <= t < d + 1000 for t, d in zip(at, due)))
        # The time for faults has not begun: all of them are the new seed's, and here the test never asks.
        asked = os.path.join(a.scratch, "asked.save")
        first = machine("asked-first", 42, 0, schedule("asked", *old))
        first.wait_for("O1 tick 20 ")
        first.save(asked)
        text = machine("asked", 77, 1, schedule("asked", *new), asked).go_on().finish()
        ok("before the time for faults: " + repr(words(events(text))), words(events(text)) == [("branch", "seed:77,at:-")] and "HS_EXIT 0 0" in text)
        # A clock fault of the new seed is checked while one of the old seed is on: both count from the right time. At 01:30 on the first day
        # of 1970 the clock can go back an hour, and not an hour from an hour back.
        first = machine("clock-first", 42, 0, schedule("test", ("clock", "-", 500, 1024, -3600000)), date="1970-01-01T01:30:00")
        first.wait_for(" clock - on:1\n")
        clock = os.path.join(a.scratch, "clock.save")
        first.save(clock)
        later = schedule("test", ("clock", "-", 5000, 500, -3600000))
        text = machine("clock", 77, 1, later, clock, date="1970-01-01T01:30:00").go_on().finish()
        did = [e for e in words(events(text)) if e[0] == "clock"]
        ok("a clock fault after one that was on: " + repr(did), did == [("clock", "off:1"), ("clock", "on:2"), ("clock", "off:2")] and "HS_LAUNCH_FAIL" not in text)
        # Another window is not what the host ever gives.
        text = machine("window", 77, 1, schedule("test", *new), asked).go_on().finish()
        ok("another window stops the run", "HS_LAUNCH_FAIL faults-next 0" in text and "HS_EXIT" not in text)
    finally:
        for m in machines:
            m.stop()


def main():
    p = argparse.ArgumentParser()
    for name in ("image-dir", "kernel", "cc", "scratch"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--qemu", default="qemu-system-x86_64")
    a = p.parse_args()
    a.scratch, a.image_dir, a.kernel = map(os.path.abspath, (a.scratch, a.image_dir, a.kernel))
    a.ready_text = "pipe\n"
    os.makedirs(a.scratch)
    failed = []

    def check(mode, what, ok):
        print("%s %s: %s" % ("ok  " if ok else "FAIL", mode, what), flush=True)
        if not ok:
            failed.append(what)

    for mode in ("plain", "ready"):
        case(a, mode, check)
    if os.path.exists(os.path.join(a.image_dir, "initrd-compose.cpio")):
        compose_case(a, check)
        faults_case(a, check)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
