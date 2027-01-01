#!/usr/bin/env python3
"""One command, or one file read out, in a machine that was saved while its program ran, in a real kernel under QEMU, for FUNCTION
ONLY (see qemu_branch.py, whose machine this uses). Needs an image built with `build_image.sh --branch-points --test-programs`; when it was
built with --compose too, the same in one service of several. --base: the base archive, for its busybox.
  qemu_ask.py --image-dir DIR --kernel VMLINUZ --cc MUSL_CC --scratch NEW_DIR [--qemu QEMU]"""
import argparse
import base64
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "tools"))
import cpio_newc  # noqa: E402
import qemu_boot  # noqa: E402
import composekit  # noqa: E402
import qemu_branch  # noqa: E402

GUEST = os.path.dirname(HERE)
PLAIN = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._/:=,@+-"
BIG = bytes(range(256)) * 16  # 4,096 bytes of every value: more than one line
CASE = "hs-ask-case"


def word(text):
    return "".join(chr(b) if b in PLAIN else "%%%02X" % b for b in text.encode())


def request(run=None, copy=None, ms=5000, limit=65536, service=None):
    lines = ["hs-ask 1"] + (["service %d" % service] if service is not None else []) + (["run"] + ["arg " + word(a) for a in run] if run else ["copy " + word(copy)])
    lines += ["time %d" % ms, "output %d" % limit, "end", ""]
    return "\n".join(lines).encode().ljust(8192)


def build(a, program):
    subprocess.run([a.cc, "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-static", "-D_GNU_SOURCE", "-o", program,
                    os.path.join(GUEST, "programs", "hs_ask_case.c")], check=True)


def initrd_of(a):
    files = [("data/big", BIG, 0o644), ("data/empty", b"", 0o644), ("data/odd name%", b"odd\n", 0o600)]
    links = [("data/link", "big"), ("by-link", "data")]
    root = qemu_boot.make_target(a.scratch, "ask", a.image_dir, ["/bin/" + CASE, "run"], cwd="/data",
                                 env=("PATH=/nowhere:/bin", "COLOUR=blue"), files=files, links=links)
    os.makedirs(os.path.join(root, "hs", "root", "bin"), exist_ok=True)
    build(a, os.path.join(root, "hs", "root", "bin", CASE))
    with open(os.path.join(root, "hs", "branch"), "w") as f:
        f.write("seed\n")
    qemu_boot.hstree.write_tree_file(root)
    target = os.path.join(a.scratch, "ask.cpio")
    subprocess.run([sys.executable, "-B", os.path.join(GUEST, "tools", "cpio_newc.py"), "write", root, target, "--policy", "canonical"],
                   check=True, capture_output=True)
    initrd = os.path.join(a.scratch, "ask-initrd.cpio")
    with open(initrd, "wb") as out:
        for part in (os.path.join(a.image_dir, "initrd.cpio"), target):
            with open(part, "rb") as f:
                out.write(f.read())
    return initrd


def asker(a, check, machines, initrd, save, memory="256M", faults=None):
    def ask(name, wanted, field=None, **req):
        """Restores the save with the request and checks each pattern against the console."""
        folder = os.path.join(a.scratch, "%s-m%d" % (os.path.basename(save), len(machines)))
        machines.append(qemu_branch.Machine(a, folder, initrd, 42, 1, save, memory, field or request(**req), faults))
        text = machines[-1].go_on().finish()
        for pattern in wanted:
            check("%s: %s" % (name, pattern), re.search(pattern, text, re.M), text)
        check(name + ": one last line, and no exit of the program",
              len(re.findall(r"^HS_ASK_(?:END|FAIL) ", text, re.M)) == 1 and "HS_EXIT" not in text, text)
        return text

    return ask


def several(a, check, machines):
    """The same in one of several services: its files, its user, its environment and nothing of the others."""
    with open(a.base, "rb") as f:
        busybox = [e["body"] for e in cpio_newc.read_entries(f.read()) if e["name"] == "bin/busybox"][0]
    case = os.path.join(a.scratch, CASE)
    build(a, case)
    with open(case, "rb") as f:
        image = composekit.busybox_image(busybox, ("bin/" + CASE, f.read()))
    image.file("data/mine", BIG).link("data/link", "mine")
    run = [CASE, "run"]
    text = composekit.plan(["net"], [
        composekit.service("db", run, user=(1000, 1000), env=["COLOUR=blue"], cwd="/data", hostname="db-1", nets=[0], memory=32 << 20),
        composekit.service("job", ["true"]),
        composekit.service("check", ["sh", "-c", "echo of the test > /tmp/own; exec %s run" % CASE], test=True, nets=[0], after=[(1, "completed")]),
    ])
    initrd = os.path.join(a.scratch, "several-initrd.cpio")
    with open(initrd, "wb") as out, open(os.path.join(a.image_dir, "initrd-compose.cpio"), "rb") as f:
        out.write(f.read())
        out.write(composekit.archive(text, [image], branch="seed\n"))
    save = os.path.join(a.scratch, "several.save")
    first = qemu_branch.Machine(a, os.path.join(a.scratch, "several-first"), initrd, 42, 0, memory="512M")
    machines.append(first)
    first.wait_for("O2 tick 40 ")
    first.save(save)
    ask = asker(a, check, machines, initrd, save, "512M")
    db = {"service": 0}
    text = ask("db: say", [r"^HS_BRANCH 42$", r"^HS_ASK_OF 3$", r"^A0 sees count \d+$", r"^B0 to stderr", r"^HS_ASK_END 0 0 \d+ 0 0$"], run=[CASE, "say"], **db)
    ask("db: user", [r"^A0 1000$"], run=["id", "-u"], **db)
    ask("db: environment and folder", [r"^A0 blue in /data$"], run=[CASE, "env", "COLOUR"], **db)
    ask("db: host name", [r"^A0 db-1$"], run=["hostname"], **db)
    text = ask("db: processes", [r"^A0 +1 .*hs-ask-case run$"], run=["ps"], **db)
    check("db: processes: none of the others", "of the test" not in text and "supervise" not in text, text)
    text = ask("db: network", [r"10\.77\.0\.2"], run=["ip", "addr"], **db)
    ask("db: limits", [r"^A0 33554432$", r"^A0 0::/$"], run=["cat", "/sys/fs/cgroup/memory.max", "/proc/self/cgroup"], **db)
    text = ask("db: too much memory", [r"^HS_ASK_END 0 9 0 0 0$"], run=["dd", "if=/dev/zero", "of=/dev/null", "bs=100M", "count=1"], **db)
    check("db: too much memory: the others live", "HS_OOM" not in text, text)
    ask("db: no mounts", [r"^HS_ASK_END 1 0 "], run=["mount", "-t", "tmpfs", "x", "/tmp"], **db)
    text = ask("db: too long", [r"^A0 waiting$", r"^HS_ASK_END 0 9 8 0 1$"], run=[CASE, "wait"], ms=1000, **db)
    check("db: too long: every service went on beside it", all(len(re.findall(r"^O%d tick" % n, text, re.M)) > 3 for n in (0, 2)), text)
    ask("db: a fork bomb", [r"^HS_ASK_END 0 9 0 0 1$"], run=[CASE, "bomb"], ms=500, **db)
    ask("db: an I/O port", [r"^HS_ASK_END 0 11 0 0 0$"], run=[CASE, "port"], **db)
    ask("db: no such program", [r"^HS_ASK_FAIL exec 2$"], run=["nothing"], **db)
    ask("the test service", [r"^A2 of the test$"], run=["cat", "/tmp/own"], service=2)
    text = ask("db: a file", [r"^HS_ASK_END 0 0 %d 0 0$" % len(BIG)], copy="/data/mine", **db)
    check("db: a file: the same bytes", b"".join(map(base64.b64decode, re.findall(r"^F (.*)$", text, re.M))) == BIG, text)
    for name, req, said in (("of another service", dict(copy="/tmp/own", **db), "open 2"), ("a link", dict(copy="/data/link", **db), "type 40"),
                            ("out of the box", dict(copy="/proc/1/root/data/mine", **db), "open 40"),
                            ("of the supervisor", dict(copy="/hs/plan.txt", **db), "open 2"),
                            ("a service that has ended", dict(copy="/data/mine", service=1), "gone 3"),
                            ("a command in one that has ended", dict(run=["true"], service=1), "gone 3"),
                            ("no such service", dict(run=["true"], service=3), "service 22"), ("no service named", dict(run=["true"]), "service 22")):
        ask("several: " + name, [r"^HS_ASK_FAIL %s$" % said], **req)


def held(a, check, machines):
    """A service that a fault holds still at the saved moment: no command is put in its cgroup, where it would stand still too. A file is
    read from outside it."""
    with open(a.base, "rb") as f:
        busybox = [e["body"] for e in cpio_newc.read_entries(f.read()) if e["name"] == "bin/busybox"][0]
    text = composekit.plan([], [
        composekit.service("db", ["sh", "-c", "echo mine > /tmp/own; while :; do sleep 1; done"]),
        composekit.service("check", ["sh", "-c", "while :; do sleep 1; done"], test=True),
    ])
    initrd = os.path.join(a.scratch, "held-initrd.cpio")
    with open(initrd, "wb") as out, open(os.path.join(a.image_dir, "initrd-compose.cpio"), "rb") as f:
        out.write(f.read())
        out.write(composekit.archive(text, [composekit.busybox_image(busybox)], branch="seed\n", faults="schedule\n"))
    faults = "hs-faults 1\nrun 60000000000 test\nfault 1 pause 0 - 1500000000 1024000000 0 0\nend 1\n"
    save = os.path.join(a.scratch, "held.save")
    first = qemu_branch.Machine(a, os.path.join(a.scratch, "held-first"), initrd, 42, 0, memory="512M", faults=faults)
    machines.append(first)
    first.wait_for(" pause 0 on:1")
    first.save(save)
    ask = asker(a, check, machines, initrd, save, "512M", faults)
    ask("held: a command", [r"^HS_ASK_FAIL held 16$"], run=["true"], service=0)
    ask("held: a command in another service", [r"^HS_ASK_END 0 0 0 0 0$"], run=["true"], service=1)
    # The command's machine is asked before it reads any faults: a schedule that could not be used doesn't keep it from answering.
    first_asked = asker(a, check, machines, initrd, save, "512M", "nothing\n")
    text = first_asked("held: it answers before it takes the new seed's faults", [r"^HS_ASK_END 0 0 0 0 0$"], run=["true"], service=1)
    check("held: it took none", "faults" not in text and " branch " not in text, text)
    ask("held: a file", [r"^F bWluZQo=$", r"^HS_ASK_END 0 0 5 0 0$"], copy="/tmp/own", service=0)


def main():
    p = argparse.ArgumentParser()
    for name in ("image-dir", "kernel", "cc", "scratch"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--qemu", default="qemu-system-x86_64")
    p.add_argument("--base")
    a = p.parse_args()
    if a.base:
        a.base = os.path.abspath(a.base)
    a.scratch, a.image_dir, a.kernel = map(os.path.abspath, (a.scratch, a.image_dir, a.kernel))
    os.makedirs(a.scratch)
    initrd = initrd_of(a)
    save = os.path.join(a.scratch, "ask.save")
    machines = []
    failed = []

    def check(what, ok, text=""):
        print("%s %s" % ("ok  " if ok else "FAIL", what), flush=True)
        if not ok:
            failed.append(what)
            print(text[-1500:], flush=True)

    ask = asker(a, check, machines, initrd, save)

    try:
        first = qemu_branch.Machine(a, os.path.join(a.scratch, "first"), initrd, 42, 0)
        first.wait_for("tick 40 ")
        first.save(save)

        text = ask("say", [r"^HS_BRANCH 42$", r"^A no newline$", r"^B to stderr \\x1b\[31m$", r"^HS_ASK_END 0 0 \d+ 0 0$"], run=[CASE, "say"])
        seen = re.search(r"^A sees count (\d+)$", text, re.M)
        check("say: it saw the program's own file", seen and 38 <= int(seen.group(1)) <= 60, text)
        ask("exit code", [r"^HS_ASK_END 7 0 0 0 0$"], run=["/bin/" + CASE, "exit", "7"])
        ask("signal", [r"^HS_ASK_END 0 15 0 0 0$"], run=[CASE, "die"])
        text = ask("too much output", [r"^HS_ASK_END 9 0 1000 1 0$"], run=[CASE, "flood", "300000"], limit=1000)
        check("too much output: no more than the limit", sum(len(m) for m in re.findall(r"^A (x*)$", text, re.M)) <= 1000, text)
        text = ask("too long", [r"^A waiting$", r"^HS_ASK_END 0 9 8 0 1$"], run=[CASE, "wait"], ms=1000)
        check("too long: the program went on beside it", len(re.findall(r"^O tick", text, re.M)) > 5, text)
        ask("a child left behind", [r"^A left one$", r"^HS_ASK_END 0 0 9 0 0$"], run=[CASE, "leave"])
        ask("a fork bomb", [r"^HS_ASK_END 0 9 0 0 1$"], run=[CASE, "bomb"], ms=500)
        text = ask("an I/O port", [r"^HS_ASK_END 0 11 0 0 0$"], run=[CASE, "port"])
        check("an I/O port: refused", "wrote" not in text, text)
        ask("scheduling", [r"^A policy 0$"], run=[CASE, "sched"])
        ask("environment and folder", [r"^A blue in /data$"], run=[CASE, "env", "COLOUR"])
        ask("odd arguments", [r"^A \[a b%\]$", r"^A \[\]$", r"^A \[\\xc3\\xa9\]$"], run=[CASE, "args", "a b%", "", "\u00e9"])
        ask("no such program", [r"^HS_ASK_FAIL exec 2$"], run=["nothing"])
        ask("a service, where there is none", [r"^HS_ASK_FAIL service 22$"], run=[CASE, "say"], service=0)
        ask("a broken request", [r"^HS_ASK_FAIL request 22$"], field=b"hs-ask 1\nrun\n".ljust(8192))

        for name, path, data in (("a file", "/data/big", BIG), ("an empty file", "/data/empty", b""), ("an odd name", "/data/odd name%", b"odd\n"),
                                 ("through a link on the way", "/by-link/big", BIG)):
            text = ask(name, [r"^HS_ASK_END 0 0 %d 0 0$" % len(data)], copy=path)
            got = b"".join(base64.b64decode(m, validate=True) for m in re.findall(r"^F (.*)$", text, re.M))
            check(name + ": the same bytes", got == data, text)
        ask("a file of exactly the limit", [r"^HS_ASK_END 0 0 4096 0 0$"], copy="/data/big", limit=4096)
        for name, path, limit, said in (
                ("a file over the limit", "/data/big", 4095, "size 27"), ("a link", "/data/link", 65536, "type 40"),
                ("a folder", "/data", 65536, "type 21"), ("a device", "/dev/zero", 65536, "type 22"),
                ("nothing there", "/data/none", 65536, "open 2"), ("out of the root", "/proc/1/root/init", 65536, "open 40"),
                ("a file that says it is empty", "/proc/cpuinfo", 100, "size 27")):
            text = ask(name, [r"^HS_ASK_FAIL %s$" % said], copy=path, limit=limit)
            check(name + ": nothing came", not re.search(r"^F ", text, re.M), text)
        if os.path.exists(os.path.join(a.image_dir, "initrd-compose.cpio")):
            several(a, check, machines)
            held(a, check, machines)
        else:
            print("not run: several services (the image was built without --compose)")
    finally:
        for m in machines:
            m.stop()
    print("%d failed" % len(failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
