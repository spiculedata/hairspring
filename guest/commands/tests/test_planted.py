#!/usr/bin/env python3
"""Whether hs-run finds bugs that one fixed order of the same commands misses. Usage: test_planted.py PATH_TO_HS_RUN [SEEDS]

It runs on real processes and real time, so a seed can end otherwise the next time: only the counts are looked at."""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SHOP = f"python3 -I {HERE}/planted/shop.py"


def env(folder, shop):
    return {**os.environ, "SHOP_DB": os.path.join(folder, "db"), "SHOP": shop}


def fixed_order():
    """What a test in a pipeline does: each command once, in a sensible order."""
    with tempfile.TemporaryDirectory() as d:
        line = " && ".join(f"{SHOP} {w}" for w in ("new", "sell", "count", "cancel", "sell", "check"))
        return subprocess.run(["/bin/sh", "-c", line], env=env(d, "buggy"), capture_output=True).returncode


def mixed(hs_run, seed, shop, sales_only):
    with tempfile.TemporaryDirectory() as d:
        args = ["--for", "700ms", "--first", f"{SHOP} new", "--finally", f"{SHOP} check", "--parallel", f"{SHOP} sell"]
        if not sales_only:
            args += ["--width", "1", "--parallel", f"{SHOP} cancel", "--parallel", f"{SHOP} count"]
        p = subprocess.run([hs_run, *args], env={**env(d, shop), "HAIRSPRING_SEED": str(seed)}, capture_output=True, text=True)
        assert p.returncode in (0, 1), p.stderr
        assert p.returncode == 0 or "error: " in p.stderr, p.stdout
        return p.returncode


def main():
    hs_run, seeds = os.path.abspath(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 20
    print("fixed order, buggy shop: exit", fixed := fixed_order())
    ok = fixed == 0
    for name, sales_only in (("two cancels in a row, one lane", False), ("two sales side by side", True)):
        for shop in ("buggy", "fixed"):
            found = sum(mixed(hs_run, s, shop, sales_only) for s in range(1, seeds + 1))
            print(f"{name}, {shop} shop: {found} of {seeds} seeds failed")
            ok &= found > 0 if shop == "buggy" else found == 0
    sys.exit(0 if ok else 1)


main()
