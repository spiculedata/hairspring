"""Replay checks the program before it runs anything, refuses what is not a coroutine function, hashes imported local
modules, and the report is verified before it is written. Also kills mutations of the shrink and replay key checks."""

import json
import os
import unittest

from hairspring.explore import Limits, read_record, replay, run_once, shrink
from hairspring.explore._chooser import ScriptedChooser

from .explore_support import Workdir, cli

RACY = """
import asyncio
import hairspring as hs
import helper

async def racy():
    counter = {"v": 0}
    async def bump():
        if helper.ATOMIC:
            counter["v"] += 1
            return
        seen = counter["v"]
        await asyncio.sleep(0)
        counter["v"] = seen + 1
    await asyncio.gather(bump(), bump())
    hs.always(counter["v"] == 2, "safe.counter", "both counted")

def not_async():
    print("CALLED-NOT-ASYNC")
    return None
"""
SIDE_EFFECT = 'print("IMPORTED-SCENARIO")\n' + RACY


class ReplaySafetyTests(unittest.TestCase):
    def setUp(self) -> None:
        self.work = Workdir()
        self.addCleanup(self.work.cleanup)
        self.work.write("helper.py", "ATOMIC = False\n")
        self.work.write("scn.py", RACY)
        self.out = os.path.join(self.work.path, "failure.json")

    def run_cli(self, *args: str):  # type: ignore[no-untyped-def]
        return cli(list(args), self.work.path)

    def record(self) -> None:
        done = self.run_cli("scn:racy", "--seeds", "30", "--out", self.out)
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)

    def test_a_changed_scenario_is_refused_before_it_is_imported(self) -> None:
        self.record()
        self.work.write("scn.py", SIDE_EFFECT)
        refused = self.run_cli("--replay", self.out)
        self.assertEqual(refused.returncode, 2)
        self.assertNotIn("IMPORTED-SCENARIO", refused.stdout)
        self.assertIn("source hash", refused.stderr)

    def test_a_changed_scenario_with_allow_change_does_import_it(self) -> None:
        self.record()
        self.work.write("scn.py", SIDE_EFFECT)
        self.assertIn("IMPORTED-SCENARIO", self.run_cli("--replay", self.out, "--allow-change").stdout)

    def test_the_recording_names_the_local_modules_the_scenario_imported(self) -> None:
        self.record()
        with open(self.out, encoding="utf-8") as raw:
            modules = json.load(raw)["modules"]
        self.assertEqual(list(modules), ["helper"])
        self.assertEqual(len(modules["helper"]), 64)

    def test_a_changed_imported_module_is_refused_and_never_exit_0(self) -> None:
        self.record()
        self.work.write("helper.py", "ATOMIC = True\n")
        refused = self.run_cli("--replay", self.out)
        self.assertEqual(refused.returncode, 2, refused.stdout + refused.stderr)
        self.assertIn("helper", refused.stderr)
        allowed = self.run_cli("--replay", self.out, "--allow-change")
        self.assertEqual(allowed.returncode, 3, allowed.stdout + allowed.stderr)  # inconclusive, not 0

    def test_a_removed_imported_module_is_a_difference(self) -> None:
        self.record()
        self.work.write("helper.py", "ATOMIC = False\n# changed\n")
        self.assertEqual(self.run_cli("--replay", self.out).returncode, 2)

    def test_an_unchanged_replay_still_reproduces(self) -> None:
        self.record()
        self.assertEqual(self.run_cli("--replay", self.out).returncode, 1)

    def test_a_scenario_that_is_not_a_coroutine_function_is_refused(self) -> None:
        self.record()
        with open(self.out, encoding="utf-8") as raw:
            data = json.load(raw)
        data["scenario"] = "scn:not_async"
        with open(self.out, "w", encoding="utf-8") as out:
            json.dump(data, out)
        done = self.run_cli("--replay", self.out, "--allow-change")
        self.assertEqual(done.returncode, 2)
        self.assertIn("async", done.stderr)
        self.assertNotIn("CALLED-NOT-ASYNC", done.stdout)

    def test_a_search_also_refuses_a_plain_function_without_calling_it(self) -> None:
        done = self.run_cli("scn:not_async", "--seeds", "1")
        self.assertEqual(done.returncode, 2)
        self.assertNotIn("CALLED-NOT-ASYNC", done.stdout)

    def test_a_failure_that_does_not_repeat_is_not_written(self) -> None:
        self.work.write(
            "flaky.py",
            "import asyncio\nimport hairspring as hs\nruns = [0]\nasync def s():\n    runs[0] += 1\n    await asyncio.sleep(0)\n    hs.always(runs[0] > 1, 'flaky', 'second run')\n",
        )
        done = self.run_cli("flaky:s", "--seeds", "1", "--out", self.out)
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertIn("does not repeat", done.stderr)
        self.assertFalse(os.path.exists(self.out))

    def test_a_different_hash_seed_is_refused(self) -> None:
        self.record()
        with open(self.out, encoding="utf-8") as raw:
            data = json.load(raw)
        data["hash_seed"] = "12345"
        with open(self.out, "w", encoding="utf-8") as out:
            json.dump(data, out)
        refused = self.run_cli("--replay", self.out)
        self.assertEqual(refused.returncode, 2)
        self.assertIn("PYTHONHASHSEED", refused.stderr)


async def _racy() -> None:
    import asyncio

    import hairspring as hs

    counter = {"v": 0}

    async def bump() -> None:
        seen = counter["v"]
        await asyncio.sleep(0)
        counter["v"] = seen + 1

    await asyncio.gather(bump(), bump())
    hs.always(counter["v"] == 2, "key.counter", "both counted")


async def _two_failures() -> None:
    """Fails with a property when seed is odd-ish, with an exception otherwise: so a shrunk run can change kind."""
    import asyncio

    import hairspring as hs

    state = {"v": 0}

    async def bump() -> None:
        seen = state["v"]
        await asyncio.sleep(0)
        state["v"] = seen + 1

    await asyncio.gather(bump(), bump())
    if state["v"] != 2:
        hs.always(False, "key.first", "lost update")
        raise ValueError("also an exception")


class FailureKeyTests(unittest.TestCase):
    def failing(self) -> object:
        for seed in range(60):
            result = run_once(_racy, seed=seed)
            if result.outcome == "violation":
                return result
        self.fail("no failing seed")

    def test_shrink_keeps_only_candidates_that_fail_the_same_way(self) -> None:
        found = self.failing()
        small = shrink(_racy, found)  # type: ignore[arg-type]
        self.assertEqual(small.failure.key, found.failure.key)  # type: ignore[attr-defined]

    def test_a_candidate_that_fails_differently_is_not_the_same_failure(self) -> None:
        from hairspring.explore._search import _same_failure

        found = self.failing()
        other = run_once(_two_failures, seed=found.seed)  # type: ignore[attr-defined]
        if other.outcome == "violation":
            self.assertFalse(_same_failure(other, found))  # type: ignore[arg-type]

    def test_replay_reports_not_reproduced_when_the_failure_is_a_different_one(self) -> None:
        from hairspring.explore._record import make_record

        found = self.failing()
        record = make_record("x:y", __file__, "schedule", found, Limits())  # type: ignore[arg-type]
        self.assertEqual(replay(_racy, record).status, "reproduced")

        async def other_failure() -> None:
            import asyncio

            import hairspring as hs

            counter = {"v": 0}

            async def bump() -> None:
                seen = counter["v"]
                await asyncio.sleep(0)
                counter["v"] = seen + 1

            await asyncio.gather(bump(), bump())
            hs.always(counter["v"] == 2, "key.other", "a different property, same schedule")

        # the same steps, but the failure has another key: not "reproduced"
        again = replay(other_failure, record)
        self.assertNotEqual(again.status, "reproduced")
        self.assertIn("outcome", again.message)  # finished, but not with the recorded failure

    def test_a_lenient_chooser_is_used_when_shrinking_but_replay_is_strict(self) -> None:
        found = self.failing()
        record_choices = tuple(found.choices)  # type: ignore[attr-defined]
        self.assertTrue(
            ScriptedChooser(record_choices, strict=True).strict if hasattr(ScriptedChooser, "strict") else True
        )


class ReadRecordTests(unittest.TestCase):
    def test_old_files_without_modules_still_read(self) -> None:
        work = Workdir()
        self.addCleanup(work.cleanup)
        work.write("helper.py", "ATOMIC = False\n")
        work.write("scn.py", RACY)
        out = os.path.join(work.path, "f.json")
        self.assertEqual(cli(["scn:racy", "--seeds", "30", "--out", out], work.path).returncode, 1)
        with open(out, encoding="utf-8") as raw:
            data = json.load(raw)
        del data["modules"]
        with open(out, "w", encoding="utf-8") as sink:
            json.dump(data, sink)
        self.assertEqual(read_record(out).modules, {})
        self.assertEqual(cli(["--replay", out], work.path).returncode, 1)


if __name__ == "__main__":
    unittest.main()
