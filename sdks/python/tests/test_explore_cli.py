"""The command line: exit codes, failure files, replay refusals and the fixed hash seed."""

import json
import os
import unittest

from .explore_support import Workdir, cli

BUGGY = """
import asyncio
import hairspring as hs

async def racy():
    counter = {"v": 0}
    async def bump():
        seen = counter["v"]
        await asyncio.sleep(0)
        counter["v"] = seen + 1
    await asyncio.gather(bump(), bump())
    hs.always(counter["v"] == 2, "cli.counter", "both counted")

async def fine():
    await asyncio.sleep(1)

async def endless():
    while True:
        await asyncio.sleep(0)

async def refuses():
    import time
    time.sleep(0.01)

async def spins():
    while True:
        pass

async def fifo():
    seen = []
    loop = asyncio.get_running_loop()
    loop.call_soon(seen.append, 1)
    loop.call_soon(seen.append, 2)
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    assert seen == [1, 2], seen

async def show_hash():
    print("HASH", hash("hairspring-seed-check"))
"""

FIXED = BUGGY.replace(
    'seen = counter["v"]\n        await asyncio.sleep(0)\n        counter["v"] = seen + 1', 'counter["v"] += 1'
)


class CommandLineTests(unittest.TestCase):
    def setUp(self) -> None:
        self.work = Workdir()
        self.addCleanup(self.work.cleanup)
        self.file = self.work.write("scn.py", BUGGY)
        self.out = os.path.join(self.work.path, "failure.json")

    def run_cli(self, *args: str):  # type: ignore[no-untyped-def]
        return cli(list(args), self.work.path)

    def test_a_pass_exits_0_and_says_it_is_not_proof(self) -> None:
        done = self.run_cli("scn:fine", "--seeds", "5")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("does not show the program is correct", done.stdout)

    def test_a_violation_exits_1_and_writes_one_file(self) -> None:
        done = self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        with open(self.out, encoding="utf-8") as raw:
            data = json.load(raw)
        self.assertEqual(data["scenario"], "scn:racy")
        self.assertEqual(data["failure"]["key"], "property:cli.counter")
        self.assertEqual(len(data["source_sha256"]), 64)
        self.assertRegex(data["python"], r"^3\.\d+\.\d+$")
        self.assertIn("--replay", done.stdout)

    def test_the_default_file_goes_under_dot_hairspring(self) -> None:
        done = self.run_cli("scn:racy", "--seeds", "30")
        self.assertEqual(done.returncode, 1)
        found = [f for f in os.listdir(os.path.join(self.work.path, ".hairspring", "asyncio")) if f.endswith(".json")]
        self.assertEqual(len(found), 1)

    def test_a_single_seed_runs_only_that_seed(self) -> None:
        done = self.run_cli("scn:fine", "--seed", "4")
        self.assertIn("no violation in 1 runs", done.stdout)

    def test_a_cap_exits_3(self) -> None:
        done = self.run_cli("scn:endless", "--seeds", "2", "--max-steps", "300")
        self.assertEqual(done.returncode, 3, done.stdout + done.stderr)
        self.assertIn("inconclusive", done.stdout)

    def test_a_task_that_never_awaits_exits_3_after_the_wall_clock_limit(self) -> None:
        done = self.run_cli("scn:spins", "--seeds", "1", "--max-wall", "0.3")
        self.assertEqual(done.returncode, 3, done.stdout + done.stderr)
        self.assertIn("wall-clock", done.stdout)

    def test_the_default_order_is_quiet_on_a_correct_program_and_the_shuffle_says_it_may_be_impossible(self) -> None:
        quiet = self.run_cli("scn:fifo", "--seeds", "100")
        self.assertEqual(quiet.returncode, 0, quiet.stdout + quiet.stderr)
        shuffled = self.run_cli("scn:fifo", "--seeds", "100", "--order", "free", "--out", self.out)
        self.assertEqual(shuffled.returncode, 1, shuffled.stdout + shuffled.stderr)
        self.assertIn("may be impossible on a real loop", shuffled.stdout)
        again = self.run_cli("--replay", self.out)
        self.assertEqual(again.returncode, 1)
        self.assertIn("may be impossible on a real loop", again.stdout)

    def test_the_removed_source_order_is_rejected(self) -> None:
        self.assertEqual(self.run_cli("scn:fine", "--order", "source").returncode, 2)

    def test_errors_exit_2(self) -> None:
        self.assertEqual(self.run_cli("scn:refuses", "--seeds", "1").returncode, 2)
        self.assertEqual(self.run_cli("scn:missing").returncode, 2)
        self.assertEqual(self.run_cli("nope_module:x").returncode, 2)
        self.assertEqual(self.run_cli("scn").returncode, 2)
        self.assertEqual(self.run_cli().returncode, 2)
        self.assertEqual(self.run_cli("scn:fine", "--cancel", "ghost", "--seeds", "1").returncode, 2)

    def test_a_replay_reproduces_and_exits_1(self) -> None:
        self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        done = self.run_cli("--replay", self.out)
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("reproduced", done.stdout)

    def test_a_changed_program_is_refused_then_not_reproduced_when_allowed(self) -> None:
        self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        self.work.write("scn.py", FIXED)
        refused = self.run_cli("--replay", self.out)
        self.assertEqual(refused.returncode, 2)
        self.assertIn("source hash", refused.stderr)
        allowed = self.run_cli("--replay", self.out, "--allow-change")
        self.assertEqual(allowed.returncode, 3, allowed.stdout + allowed.stderr)

    def test_a_different_python_is_refused_and_can_be_allowed(self) -> None:
        self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        with open(self.out, encoding="utf-8") as raw:
            data = json.load(raw)
        data["python"] = "3.0.1"
        with open(self.out, "w", encoding="utf-8") as out:
            json.dump(data, out)
        refused = self.run_cli("--replay", self.out)
        self.assertEqual(refused.returncode, 2)
        self.assertIn("python version: recorded 3.0.1", refused.stderr)
        allowed = self.run_cli("--replay", self.out, "--allow-change")
        self.assertIn("environment differs", allowed.stdout)
        self.assertEqual(allowed.returncode, 1)

    def test_a_replay_that_leaves_the_recorded_run_exits_2(self) -> None:
        self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        with open(self.out, encoding="utf-8") as raw:
            data = json.load(raw)
        data["trace"][1] = "0.000000 task Other"
        with open(self.out, "w", encoding="utf-8") as out:
            json.dump(data, out)
        done = self.run_cli("--replay", self.out)
        self.assertEqual(done.returncode, 2)
        self.assertIn("diverged", done.stderr)

    def test_the_determinism_check_passes_and_names_a_difference(self) -> None:
        self.assertEqual(self.run_cli("scn:racy", "--check-determinism", "--seeds", "5").returncode, 0)
        self.work.write(
            "bad.py",
            "import asyncio\nn = [0]\nasync def s():\n    n[0] += 1\n    await asyncio.gather(asyncio.sleep(n[0]), asyncio.sleep(0))\n",
        )
        done = self.run_cli("bad:s", "--check-determinism", "--seeds", "1")
        self.assertEqual(done.returncode, 2)
        self.assertIn("first difference at step", done.stderr)

    def test_hash_randomisation_is_fixed_by_restarting(self) -> None:
        seen = {self.run_cli("scn:show_hash", "--seed", "0").stdout.split("HASH ")[1].split()[0] for _ in range(3)}
        self.assertEqual(len(seen), 1)

    def test_standard_output_of_the_sdk_is_quiet(self) -> None:
        done = self.run_cli("scn:fine", "--seeds", "1")
        self.assertNotIn("HAIRSPRING_EVENT", done.stdout + done.stderr)


if __name__ == "__main__":
    unittest.main()
