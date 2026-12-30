#!/usr/bin/env python3
"""Runs, in QEMU, what docs/experimental-dhyve-backend.md tells a user to run in ready mode, so that a change to the text that
breaks it does not go unnoticed. FOR FUNCTION ONLY, as qemu_boot.py is: QEMU says nothing about dhyve, a checkpoint or a restore.

  qemu_ready_docs.py --image-dir DIR --kernel VMLINUZ --qemu QEMU --cpio-tool cpio_newc.py --scratch SCRATCH
                     --cc x86_64-linux-musl-gcc --busybox STATIC_BUSYBOX [--only CASE,...]
DIR is the output of build_image.sh run with --test-programs.
  docs_script_runs        the wrapper script from the document, with doc_demo.c in place of `myserver` and `myclient`, runs
                          to the end: the program says ready, is saved, reads its seed and the client gets an answer
  docs_script_server_ends the same script with a server that ends at once stops with its own message and the launcher's
                          "ended before ready" error, in seconds and not at the time cap
  ready_server_example    guest/dhyve/programs/ready_server.c, over EXAMPLE_SEEDS seeds: some lose an update and some do not (about one in four does in QEMU; the run fails if all 12 agree)"""
import argparse
import json
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import qemu_boot as qb  # noqa: E402

GUEST = os.path.dirname(HERE)
DOCS = os.path.join(GUEST, "..", "..", "docs", "experimental-dhyve-backend.md")
EXAMPLE_SEEDS = int(os.environ.get("HS_EXAMPLE_SEEDS", "12"))
APPLETS = ("sh", "grep", "sleep", "kill")
CASES = {}


def case(fn):
    CASES[fn.__name__] = fn
    return fn


def script_from_docs():
    """The wrapper script: the first `sh` block after the heading 'A server you cannot change' that says ready."""
    with open(DOCS, encoding="utf-8") as f:
        text = f.read()
    after = text[text.index("**A server you cannot change.**"):]
    for block in re.findall(r"```sh\n(.*?)```", after, re.S):
        if "/dev/hs/ready" in block:
            return block
    raise SystemExit("no wrapper script in the document")


def compile_program(a, source, out, extra=()):
    subprocess.run([a.cc, "-static", "-O2", "-o", out, os.path.join(GUEST, "programs", source), *extra], check=True, capture_output=True)
    return out


def read(path):
    with open(path, "rb") as f:
        return f.read()


def script_target(a, name, script, **kw):
    demo = compile_program(a, "doc_demo.c", os.path.join(a.scratch, "doc-demo"))
    files = [("bin/busybox", read(a.busybox), 0o755), ("doc-demo", read(demo), 0o755), ("run-test.sh", script.encode(), 0o755)]
    links = [("bin/" + n, "busybox") for n in APPLETS]
    return qb.run_simple(a, name, ["/bin/sh", "/run-test.sh"], ready="pipe\n", files=files, links=links, **kw)


def as_run(script):
    return script.replace("/usr/local/bin/myserver", "/doc-demo server").replace("/usr/local/bin/myclient", "/doc-demo client")


@case
def docs_script_runs(a):
    r = script_target(a, "docs-ok", as_run(script_from_docs()), seed=42)
    lines = r["text"].split("\n")
    pre, un, out, err, _ = r["parts"]
    ok = ("HS_READY" in lines and out == [b"client seed=42 answer=1"] and "HS_SEED_READ 1" in lines and un[-1] == "HS_EXIT 0 0"
          and not qb.fail_lines(r["text"]) and not r["timed_out"])
    return ok, dict(r, out=out)


@case
def docs_script_server_ends(a):
    r = script_target(a, "docs-die", as_run(script_from_docs()).replace("/doc-demo server", "/doc-demo die"), timeout=60)
    lines = r["text"].split("\n")
    ok = (not r["timed_out"] and "HS_READY" not in lines and "O the server ended" in lines
          and qb.fail_lines(r["text"]) == ["HS_LAUNCH_FAIL ended-before-ready 1"])
    return ok, r


@case
def ready_server_example(a):
    exe = compile_program(a, "ready_server.c", os.path.join(a.scratch, "ready-server"), ["-pthread"] + os.environ.get("HS_EXAMPLE_CFLAGS", "").split())
    codes = {}
    for seed in range(1, EXAMPLE_SEEDS + 1):
        r = qb.run_simple(a, "example-%d" % seed, ["/ready-server"], ready="pipe\n", files=[("ready-server", read(exe), 0o755)], seed=seed,
                          timeout=180)
        un = r["parts"][1]
        codes[seed] = un[-1] if un else "none"
    lost = [s for s, c in codes.items() if c == "HS_EXIT 1 0"]
    kept = [s for s, c in codes.items() if c == "HS_EXIT 0 0"]
    return bool(lost) and bool(kept) and len(lost) + len(kept) == len(codes), {"values": codes}


def main():
    ap = argparse.ArgumentParser()
    for k in ("image-dir", "kernel", "qemu", "cpio-tool", "scratch", "cc", "busybox"):
        ap.add_argument("--" + k, required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    for k in ("image_dir", "kernel", "qemu", "cpio_tool", "scratch", "busybox"):
        setattr(a, k, os.path.abspath(getattr(a, k)))
    os.makedirs(a.scratch, exist_ok=True)
    bad = 0
    for n in [n for n in CASES if not a.only or n in a.only.split(",")]:
        try:
            ok, r = CASES[n](a)
        except Exception as e:
            ok, r = False, {"error": repr(e)}
        bad += 0 if ok else 1
        info = {k: v for k, v in r.items() if k in ("rc", "timed_out", "wall_s", "values", "error", "out", "dir")}
        print(("PASS " if ok else "FAIL ") + n, json.dumps(info, default=str), flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
