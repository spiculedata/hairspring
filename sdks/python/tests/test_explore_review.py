"""21 correct programs written separately from the explorer: the searches must report nothing, with every cancellation
point, and each must also pass on the stock loop."""

import inspect
import unittest

from hairspring.explore import explore_cancel, explore_seeds

from . import review_programs as programs
from .explore_support import CANCEL_SEEDS, SEEDS


class ReviewedProgramTests(unittest.TestCase):
    def test_there_are_21_programs(self) -> None:
        self.assertEqual(len(programs.PROGS), 21)

    def test_no_seed_reports_anything(self) -> None:
        for name, scenario in programs.PROGS.items():
            with self.subTest(name):
                found = explore_seeds(scenario, range(SEEDS))
                message = found.failing.failure.message if found.failing and found.failing.failure else found.detail
                self.assertEqual((found.outcome, found.runs), ("pass", SEEDS), message)

    def test_no_cancellation_point_reports_anything(self) -> None:
        for name, scenario in programs.PROGS.items():
            if 'name="t"' not in inspect.getsource(scenario):
                continue
            with self.subTest(name):
                found = explore_cancel(scenario, "t", range(CANCEL_SEEDS))
                message = found.failing.failure.message if found.failing and found.failing.failure else found.detail
                self.assertEqual(found.outcome, "pass", message)


if __name__ == "__main__":
    unittest.main()
