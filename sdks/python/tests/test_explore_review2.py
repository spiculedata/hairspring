"""Twenty-eight programs written separately from the explorer. Twenty-seven are correct and must report nothing over
the seeds and at every cancellation point of each named task. `stream_early_exit` has a real bug (a single cancel that
arrives while an async generator is closing leaves it unclosed): it must be found, and the same bug must show on the
stock loop."""

import asyncio
import contextlib
import unittest

from hairspring.explore import explore_cancel, explore_seeds

from . import review_programs_2 as programs
from .explore_support import CANCEL_SEEDS, SEEDS
from .stock_loop import run_on_stock_loop

BUGGY = "stream_early_exit"


def _detail(found: object) -> str:
    failing = getattr(found, "failing", None)
    if failing is not None and failing.failure is not None:
        return failing.failure.message
    return getattr(found, "detail", "")


class SecondReviewTests(unittest.TestCase):
    def test_there_are_28_programs(self) -> None:
        self.assertEqual(len(programs.P), 28)

    def test_no_seed_reports_anything_in_a_correct_program(self) -> None:
        for name, (scenario, _targets) in programs.P.items():
            if name == BUGGY:
                continue
            with self.subTest(name):
                found = explore_seeds(scenario, range(SEEDS))
                self.assertEqual((found.outcome, found.runs), ("pass", SEEDS), _detail(found))

    def test_no_cancellation_point_reports_anything_in_a_correct_program(self) -> None:
        for name, (scenario, targets) in programs.P.items():
            if name == BUGGY:
                continue
            for target in targets:
                with self.subTest(f"{name}:{target}"):
                    found = explore_cancel(scenario, target, range(CANCEL_SEEDS))
                    self.assertEqual(found.outcome, "pass", _detail(found))

    def test_the_program_with_a_real_bug_is_found_by_the_cancel_search(self) -> None:
        scenario, targets = programs.P[BUGGY]
        found = explore_cancel(scenario, targets[0], range(CANCEL_SEEDS))
        self.assertEqual(found.outcome, "violation", _detail(found))
        self.assertIn("always failed: st", _detail(found))

    def test_the_same_bug_shows_on_the_stock_loop_with_one_cancel(self) -> None:
        closed: list[int] = []
        holder: dict[str, asyncio.Task[None]] = {}

        async def rows():  # type: ignore[no-untyped-def]
            try:
                yield 1
            finally:
                asyncio.get_running_loop().call_soon(holder["t"].cancel)  # the single canceller, mid clean-up
                await asyncio.sleep(0)
                closed.append(1)

        async def reader() -> None:
            async with contextlib.aclosing(rows()) as source:
                async for _ in source:
                    break

        async def scenario() -> None:
            holder["t"] = asyncio.create_task(reader())
            await asyncio.gather(holder["t"], return_exceptions=True)

        run_on_stock_loop(scenario)
        self.assertEqual(closed, [])  # the generator's clean-up never finished


if __name__ == "__main__":
    unittest.main()
