#!/usr/bin/env python3
"""One command, or one file read out, in a machine that was saved while its program ran, in a real kernel under QEMU, for FUNCTION
ONLY (see qemu_branch.py, whose machine this uses). Needs an image built with `build_image.sh --branch-points --test-programs`.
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
import qemu_boot  # noqa: E402
import qemu_branch  # noqa: E402

GUEST = os.path.dirname(HERE)
PLAIN = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._/:=,@+-"
BIG = bytes(range(256)) * 16  # 4,096 bytes of every value: more than one line
CASE = "hs-ask-case"


def word(text):
    return "".join(chr(b) if b in PLAIN else "%%%02X" % b for b in text.encode())


def request(run=None, copy=None, ms=5000, limit=65536):
    lines = ["hs-ask 1"] + (["run"] + ["arg " + word(a) for a in run] if run else ["copy " + word(copy)])
    lines += ["time %d" % ms, "output %d" % limit, "end", ""]
    return "\n".join(lines).encode().ljust(8192)


def initrd_of(a):
    files = [("data/big", BIG, 0o644), ("data/empty", b"", 0o644), ("data/odd name%", b"odd\n", 0o600)]
    links = [("data/link", "big"), ("by-link", "data")]
    root = qemu_boot.make_target(a.scratch, "ask", a.image_dir, ["/bin/" + CASE, "run"], cwd="/data",
                                 env=("PATH=/nowhere:/bin", "COLOUR=blue"), files=files, links=links)
    os.makedirs(os.path.join(root, "hs", "root", "bin"), exist_ok=True)
    subprocess.run([a.cc, "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-static", "-D_GNU_SOURCE", "-o",
                    os.path.join(root, "hs", "root", "bin", CASE), os.path.join(GUEST, "programs", "hs_ask_case.c")], check=True)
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


def main():
    p = argparse.ArgumentParser()
    for name in ("image-dir", "kernel", "cc", "scratch"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--qemu", default="qemu-system-x86_64")
    a = p.parse_args()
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

    def ask(name, wanted, field=None, **req):
        """Restores the save with the request and checks each pattern against the console."""
        machines.append(qemu_branch.Machine(a, os.path.join(a.scratch, "m%d" % len(machines)), initrd, 42, 1, save, ask=field or request(**req)))
        text = machines[-1].go_on().finish()
        for pattern in wanted:
            check("%s: %s" % (name, pattern), re.search(pattern, text, re.M), text)
        check(name + ": one last line, and no exit of the program",
              len(re.findall(r"^HS_ASK_(?:END|FAIL) ", text, re.M)) == 1 and "HS_EXIT" not in text, text)
        return text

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
    finally:
        for m in machines:
            m.stop()
    print("%d failed" % len(failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
