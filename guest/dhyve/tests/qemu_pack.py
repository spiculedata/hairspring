#!/usr/bin/env python3
"""A packed Compose project (`hairspring compose pack`) in the real guest image under QEMU, built and judged by the host's own code.
FUNCTION ONLY. It shows that a project starts, that its test runs and what the host makes of the console. It says NOTHING about dhyve,
and nothing about whether a run repeats: there is no save and no restore, each seed is a boot of its own, and the trial goes on after
HS_READY.

  qemu_pack.py --base INITRD-COMPOSE.cpio --kernel VMLINUZ --qemu QEMU --tool DHYVE-USER-TOOL --pack FILE.hspack --scratch SCRATCH
               [--memory-mib N] [--seeds 1,2] [--timeout SECS] [--want KIND,KIND] [--even-clock] [--faults LEVEL]

--tool is `dhyve-user-tool`, built with the `driver` feature of hairspring-dhyve. One line for each seed: the seed, then what the tool
said (`pass`, `violation <reason>`, ...). With --want, one kind for each seed; the exit status is 1 when one differs.
--even-clock: a nanosecond of the guest for each instruction, so that the time limits of a project (health checks, its own requests) don't
run out only because QEMU is slow. --timeout is still the computer's time.
--faults: each seed gets the faults that a run gives it, and the judge asks for them. The clock counts instructions here too."""
import argparse
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import qemu_boot  # noqa: E402
from composekit import Console  # noqa: E402

POWER_OFF = re.compile(r"^\[ *\d+\.\d+\] reboot: ")  # the kernel's last word in QEMU; under dhyve the VM has ended by then


def main():
    ap = argparse.ArgumentParser()
    for k in ("base", "kernel", "qemu", "tool", "pack", "scratch"):
        ap.add_argument("--" + k, required=True)
    ap.add_argument("--memory-mib", type=int, default=1024)
    ap.add_argument("--seeds", default="1")
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--want", default="")
    ap.add_argument("--faults", default="")
    ap.add_argument("--even-clock", action="store_true")
    a = ap.parse_args()
    seeds = [int(s) for s in a.seeds.split(",")]
    want = a.want.split(",") if a.want else [None] * len(seeds)
    if len(want) != len(seeds):
        ap.error("--want needs one kind for each seed")
    os.makedirs(a.scratch, exist_ok=True)
    level = ["--faults", a.faults] if a.faults else []
    initrd = os.path.join(a.scratch, "pack.cpio")
    subprocess.run([a.tool, "build-compose", a.base, initrd, a.pack, "--memory-mib", str(a.memory_mib), *level], check=True)
    wrong = 0
    for seed, kind in zip(seeds, want):
        fields = None
        icount = "shift=0,sleep=off" if a.even_clock else "shift=1,sleep=off" if level else None
        if level:
            field = os.path.join(a.scratch, f"seed-{seed}.faults")
            subprocess.run([a.tool, "faults-compose", a.pack, field, *level, "--seed", str(seed)], check=True)
            with open(field, "rb") as f:
                fields = {"faults": f.read()}
        r = qemu_boot.run_qemu(a.qemu, a.kernel, a.scratch, f"seed-{seed}", initrd, seed=seed, timeout=a.timeout, memory=f"{a.memory_mib}M",
                               fields=fields, icount=icount, off="preempt" if level else None)
        log = os.path.join(a.scratch, f"seed-{seed}.log")
        with open(log, "w", encoding="latin-1", newline="") as f:
            f.write("\n".join(l for l in r["text"].split("\n") if not POWER_OFF.search(l)))
        cap = ["--cap"] if r["timed_out"] else []
        said = subprocess.run([a.tool, "judge-compose", a.pack, log, *cap, *level, "--seed", str(seed)], capture_output=True, text=True)
        answer = (said.stdout or said.stderr).strip()
        wrong += kind is not None and answer.split(" ")[0] != kind
        print(f"seed {seed}: {answer}  [{r['wall_s']} s, ready: {Console(r['text']).ready is not None}, console: {log}]", flush=True)
    os.unlink(initrd)  # large, and made again from the same inputs
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
