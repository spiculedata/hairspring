"""Each example has a buggy and a fixed version: the buggy one is found, the fixed one stays quiet, and the failure
file replays in a fresh process."""

import json
import os
import tempfile
import unittest

from hairspring.explore import explore_cancel, explore_seeds
from hairspring.explore._cli import load_scenario

from .explore_support import EXAMPLES_DIR, cli

# example -> how it is searched: ("cancel", task) or ("seeds", None), and how many seeds.
EXAMPLES = {
    "lost_wakeup": ("cancel", "holder", 3),
    "closed_connection": ("seeds", None, 50),
    "cache_poison": ("cancel", "first", 3),
    "map_entry": ("seeds", None, 50),
}


def search(name: str, variant: str):  # type: ignore[no-untyped-def]
    mode, task, seeds = EXAMPLES[name]
    scenario, _source = load_scenario(os.path.join(EXAMPLES_DIR, f"{name}.py:{variant}"))
    if mode == "cancel":
        return explore_cancel(scenario, task, range(seeds))
    return explore_seeds(scenario, range(seeds))


class ExampleTests(unittest.TestCase):
    def test_every_buggy_example_is_found(self) -> None:
        for name in EXAMPLES:
            with self.subTest(name):
                self.assertEqual(search(name, "buggy").outcome, "violation")

    def test_every_fixed_example_stays_quiet_over_the_same_search(self) -> None:
        for name in EXAMPLES:
            with self.subTest(name):
                result = search(name, "fixed")
                self.assertEqual(result.outcome, "pass", result.detail)
                self.assertGreater(result.runs, 0)

    def test_the_fixed_examples_with_named_tasks_survive_the_other_search_too(self) -> None:
        for name, task in (("lost_wakeup", "waiter"), ("cache_poison", "second")):
            scenario, _ = load_scenario(os.path.join(EXAMPLES_DIR, f"{name}.py:fixed"))
            with self.subTest(name):
                self.assertEqual(explore_cancel(scenario, task, range(3)).outcome, "pass")
                self.assertEqual(explore_seeds(scenario, range(30)).outcome, "pass")

    def test_the_failures_are_the_expected_kinds(self) -> None:
        kinds = {name: search(name, "buggy").failing.failure.kind for name in EXAMPLES}  # type: ignore[union-attr]
        self.assertEqual(
            kinds,
            {
                "lost_wakeup": "deadlock",
                "closed_connection": "deadlock",
                "cache_poison": "deadlock",
                "map_entry": "property",
            },
        )


class ExampleCommandLineTests(unittest.TestCase):
    def test_buggy_then_replay_then_fixed_through_the_command_line(self) -> None:
        for name, (mode, task, seeds) in EXAMPLES.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as tmp:
                out = os.path.join(tmp, "failure.json")
                flags = ["--cancel", task, "--seeds", "3"] if mode == "cancel" else ["--seeds", str(seeds)]
                path = os.path.join(EXAMPLES_DIR, f"{name}.py")
                found = cli([f"{path}:buggy", *flags, "--out", out], tmp)
                self.assertEqual(found.returncode, 1, found.stdout + found.stderr)
                with open(out, encoding="utf-8") as raw:
                    self.assertTrue(json.load(raw)["choices"] is not None)
                again = cli(["--replay", out], tmp)
                self.assertEqual(again.returncode, 1, again.stdout + again.stderr)
                self.assertIn("reproduced", again.stdout)
                quiet = cli([f"{path}:fixed", *flags], tmp)
                self.assertEqual(quiet.returncode, 0, quiet.stdout + quiet.stderr)


if __name__ == "__main__":
    unittest.main()
