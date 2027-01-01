#!/usr/bin/env python3
"""The launcher's second look at its seed, in a real kernel under QEMU, for FUNCTION ONLY: a machine is saved while the
program runs (QEMU's own migration to a file) and is started again from there with the same or another number in opt/hs/look. QEMU's time is not deterministic, so nothing here says that two runs are equal; the machine tests show that.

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


class Machine:
    """One QEMU with a control socket. It is stopped by its own handle."""

    def __init__(self, a, folder, initrd, seed, look, incoming=None, memory="256M", ask=None, faults=None):
        os.makedirs(folder)
        self.serial = os.path.join(folder, "serial.txt")
        # A socket's path is short, so it is named from inside its folder.
        fw = {"runner": 1, "seed": seed, "job": seed, "trigger": 0, "look": look}
        argv = [a.qemu, "-machine", "pc-q35-8.2", "-cpu", "IvyBridge-v1,-vme,-x2apic,-tsc-deadline", "-smp", "1", "-m", memory,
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

    def save(self, path):
        self.ask(("stop", {}), ("migrate", {"uri": "file:" + path}))
        self.wait_status("query-migrate", "completed")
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
    """Two services that each print random bytes of the kernel all the time. After the save the numbers go on as they would have
    when the machine is given nothing new, and both services get others when it is."""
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
        machines.append(Machine(a, os.path.join(a.scratch, "compose-" + name.replace(" ", "-")), initrd, seed, look, incoming, "512M"))
        return machines[-1]

    def numbers(text, n):
        return [l.split()[2] for l in composekit.Console(text).of(n) if l.startswith("tick ")]

    def ok(what, right):
        check("compose", what, right)

    try:
        first = machine("first", 42, 0)
        first.wait_for("O1 " + SAVE_AFTER)
        first.save(save)
        ok("nothing is said before the save", "HS_BRANCH" not in first.text())
        ok("the disk is full", "O1 disk full\n" in first.text())
        ok("the file held 0 and then the seed", [file_seeds(first.text(), n) for n in (0, 1)] == [["0", "42"], ["42"]])
        after = {}
        for name, seed, look in (("unchanged", 42, 0), ("unchanged again", 42, 0), ("same seed", 42, 1), ("other", 77, 1)):
            text = machine(name, seed, look, save).go_on().finish()
            c = composekit.Console(text)
            said = c.our("HS_BRANCH")
            after[name] = [numbers(text, n) for n in (0, 1)]
            ok(name + ": the test ran to its end", c.our()[-1:] == ["HS_EXIT 0 0"] and "O1 tick 199 " in text)
            ok(name + ": nothing started again", not c.our("HS_READY") and not c.our("HS_JOB") and not c.our("HS_SVC 0") and not c.our("HS_SVC 1"))
            ok(name + ": the file has the seed now given in both", [file_seeds(text, n) for n in (0, 1)] == [[] if seed == 42 else [str(seed)]] * 2)
            ok(name + ": said " + repr(said), said == ([] if look == 0 else ["HS_BRANCH %d" % seed]))
        # The two services take turns at one source, so the numbers of both are looked at together. A few may differ when the turns do.
        first_ten = {name: set(both[0][:10] + both[1][:10]) for name, both in after.items()}
        shared = len(first_ten["unchanged"] & first_ten["unchanged again"])
        ok("the numbers go on as before when nothing is new (%d of 20)" % shared, shared >= 10)
        known = {x for name in ("unchanged", "unchanged again", "same seed") for s in after[name] for x in s}
        for n, who in ((0, "side"), (1, "test")):
            mine = after["other"][n]
            old = len([x for x in mine if x in known])
            ok("%s: other numbers with the other seed (%d of %d are old)" % (who, old, len(mine)), len(mine) > 100 and old <= 2)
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
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
