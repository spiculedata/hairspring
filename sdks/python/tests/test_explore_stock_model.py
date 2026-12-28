"""The default mode explores only schedules the stock loop could produce: no false alarms in correct programs, and,
with no time passing during callbacks, exactly the stock loop's own order."""

import asyncio
import unittest
from collections.abc import Awaitable, Callable

from hairspring.explore import Limits, explore_cancel, explore_seeds, run_once
from hairspring.explore._chooser import ScriptedChooser

from . import stock_programs as programs
from .stock_loop import run_on_stock_loop

SEEDS = 300
CANCEL_SEEDS = 6


class NoFalseAlarmTests(unittest.TestCase):
    def test_call_soon_order_and_gather_order_hold_in_the_default_mode(self) -> None:
        for scenario in (programs.fifo, programs.queue_order):
            with self.subTest(scenario.__name__):
                self.assertEqual(run_on_stock_loop(scenario), [], "it must pass on the stock loop")
                found = explore_seeds(scenario, range(SEEDS))
                self.assertEqual((found.outcome, found.runs), ("pass", SEEDS))

    def test_the_opt_in_shuffle_does_report_them(self) -> None:
        for scenario in (programs.fifo, programs.queue_order):
            with self.subTest(scenario.__name__):
                self.assertEqual(explore_seeds(scenario, range(SEEDS), Limits(order="free")).outcome, "violation")

    def test_correct_programs_stay_quiet_over_many_seeds(self) -> None:
        for name, (scenario, _target) in programs.SCENARIOS.items():
            with self.subTest(name):
                if name != "external":  # `external` only exists inside the explorer
                    self.assertEqual(run_on_stock_loop(scenario), [], "it must pass on the stock loop")
                found = explore_seeds(scenario, range(SEEDS))
                self.assertEqual((found.outcome, found.runs), ("pass", SEEDS), found.detail)

    def test_correct_programs_stay_quiet_at_every_cancellation_point(self) -> None:
        for name, (scenario, target) in programs.SCENARIOS.items():
            with self.subTest(name):
                found = explore_cancel(scenario, target, range(CANCEL_SEEDS))
                message = found.failing.failure.message if found.failing and found.failing.failure else found.detail
                self.assertEqual(found.outcome, "pass", message)
                self.assertGreater(found.runs, CANCEL_SEEDS, "no suspension point was cancelled")

    def test_the_opt_in_shuffle_runs_the_correct_programs_without_crashing(self) -> None:
        # The shuffle may disagree with a real loop, so its verdicts are not asserted; it must still run to an end.
        for scenario, _target in programs.SCENARIOS.values():
            result = run_once(scenario, seed=1, limits=Limits(order="free"))
            self.assertIn(result.outcome, ("pass", "violation"))


def _program_ordering(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        async def stepper(name: str, n: int) -> None:
            for i in range(n):
                log(f"{name}{i}")
                await asyncio.sleep(0)

        await asyncio.gather(stepper("a", 3), stepper("b", 2), stepper("c", 4))

    return run


def _program_timers(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        loop = asyncio.get_running_loop()
        loop.call_later(0, log, "later0")
        loop.call_later(1, log, "later1-a")
        loop.call_later(1, log, "later1-b")
        loop.call_at(loop.time() + 1, log, "at1")
        loop.call_soon(log, "soon")
        cancelled = loop.call_later(0.5, log, "never")
        cancelled.cancel()
        await asyncio.sleep(2)
        log("end")

    return run


def _program_many_cancelled_timers(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        loop = asyncio.get_running_loop()
        handles = [loop.call_later(1 + (i % 5) * 0.1, log, f"t{i}") for i in range(300)]
        for handle in handles[::2]:
            handle.cancel()
        await asyncio.sleep(3)
        log("end")

    return run


def _program_locks_and_queues(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        lock = asyncio.Lock()
        queue: asyncio.Queue[int] = asyncio.Queue()

        async def worker(i: int) -> None:
            async with lock:
                log(f"in{i}")
                await asyncio.sleep(0.1)
                await queue.put(i)
            log(f"out{i}")

        async def drain() -> None:
            for _ in range(4):
                log(f"got{await queue.get()}")

        await asyncio.gather(drain(), *(worker(i) for i in range(4)))

    return run


def _program_timeout_races(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        async def finishes_at_the_deadline() -> None:
            await asyncio.sleep(1)
            log("work done")

        try:
            await asyncio.wait_for(finishes_at_the_deadline(), 1)
            log("wait_for ok")
        except TimeoutError:
            log("wait_for timed out")
        try:
            async with asyncio.timeout(0.5):
                await asyncio.sleep(0.5)
            log("timeout ok")
        except TimeoutError:
            log("timeout fired")

    return run


def _program_taskgroup_and_cancel(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        async def child(name: str, delay: float) -> None:
            try:
                await asyncio.sleep(delay)
                log(f"{name} done")
            except asyncio.CancelledError:
                log(f"{name} cancelled")
                raise

        async with asyncio.TaskGroup() as group:
            group.create_task(child("x", 0.2))
            slow = group.create_task(child("y", 5))
            await asyncio.sleep(0.3)
            slow.cancel()
        log("group exited")

    return run


def _program_events_and_conditions(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        event = asyncio.Event()
        condition = asyncio.Condition()
        semaphore = asyncio.Semaphore(1)

        async def waiter(i: int) -> None:
            await event.wait()
            log(f"event{i}")
            async with semaphore:
                await asyncio.sleep(0.05)
                log(f"sem{i}")
            async with condition:
                await condition.wait()
                log(f"cond{i}")

        async def trigger() -> None:
            await asyncio.sleep(0.1)
            event.set()
            await asyncio.sleep(1)
            async with condition:
                condition.notify_all()

        await asyncio.gather(trigger(), *(waiter(i) for i in range(3)))

    return run


def _program_shield_and_cancel(log: Callable[[str], None]) -> Callable[[], Awaitable[None]]:
    async def run() -> None:
        async def inner() -> str:
            await asyncio.sleep(0.5)
            log("inner done")
            return "v"

        task = asyncio.ensure_future(inner())

        async def outer() -> None:
            try:
                await asyncio.shield(task)
            except asyncio.CancelledError:
                log("outer cancelled")
                raise

        waiting = asyncio.create_task(outer())
        await asyncio.sleep(0.1)
        waiting.cancel()
        await asyncio.gather(waiting, task, return_exceptions=True)
        log("end")

    return run


DIFFERENTIAL_PROGRAMS = {
    "ordering": _program_ordering,
    "timers": _program_timers,
    "many_cancelled_timers": _program_many_cancelled_timers,
    "locks_and_queues": _program_locks_and_queues,
    "timeout_races": _program_timeout_races,
    "taskgroup_and_cancel": _program_taskgroup_and_cancel,
    "events_and_conditions": _program_events_and_conditions,
    "shield_and_cancel": _program_shield_and_cancel,
}


def _logged(make: Callable[[Callable[[str], None]], Callable[[], Awaitable[None]]]):  # type: ignore[no-untyped-def]
    """The program, plus the list it logs to: entries are (virtual time since start, label)."""
    entries: list[tuple[float, str]] = []

    async def scenario() -> None:
        loop = asyncio.get_running_loop()
        start = loop.time()

        def log(label: str) -> None:
            entries.append((round(loop.time() - start, 9), label))

        await make(log)()

    return scenario, entries


class DifferentialTests(unittest.TestCase):
    def test_with_no_time_passing_in_callbacks_the_order_equals_the_stock_loops(self) -> None:
        for name, make in DIFFERENTIAL_PROGRAMS.items():
            with self.subTest(name):
                stock_scenario, stock_entries = _logged(make)
                self.assertEqual(run_on_stock_loop(stock_scenario), [])
                ours_scenario, ours_entries = _logged(make)
                result = run_once(ours_scenario, seed=0, chooser=ScriptedChooser([], strict=False))
                self.assertEqual(result.outcome, "pass", result.detail)
                self.assertTrue(stock_entries)
                self.assertEqual(ours_entries, stock_entries)

    def test_every_seed_gives_the_same_labels_in_order_when_nothing_is_time_dependent(self) -> None:
        # `ordering` has no timers, so a step that takes time cannot change the order either.
        stock_scenario, stock_entries = _logged(_program_ordering)
        run_on_stock_loop(stock_scenario)
        for seed in range(60):
            scenario, entries = _logged(_program_ordering)
            self.assertEqual(run_once(scenario, seed=seed).outcome, "pass")
            self.assertEqual([label for _t, label in entries], [label for _t, label in stock_entries], f"seed {seed}")

    def test_a_timer_never_fires_early_for_any_seed(self) -> None:
        for seed in range(100):
            woke: list[float] = []

            async def scenario() -> None:
                loop = asyncio.get_running_loop()
                start = loop.time()
                for delay in (0.001, 0.05, 0.3):
                    await asyncio.sleep(delay)
                    woke.append(loop.time() - start)

            run_once(scenario, seed=seed)
            self.assertGreaterEqual(woke[0], 0.001 - 1e-9)
            self.assertGreaterEqual(woke[1] - woke[0], 0.05 - 1e-9)
            self.assertGreaterEqual(woke[2] - woke[1], 0.3 - 1e-9)

    def test_timers_of_one_deadline_keep_the_stock_loops_order_for_every_seed(self) -> None:
        stock_scenario, stock_entries = _logged(_program_timers)
        run_on_stock_loop(stock_scenario)
        expected = [label for _t, label in stock_entries if label.startswith(("later1", "at1"))]
        for seed in range(60):
            scenario, entries = _logged(_program_timers)
            run_once(scenario, seed=seed)
            self.assertEqual([label for _t, label in entries if label.startswith(("later1", "at1"))], expected)

    def test_step_durations_move_timers_among_ready_work(self) -> None:
        orders: set[tuple[str, ...]] = set()
        for seed in range(80):
            order: list[str] = []

            async def timed() -> None:
                await asyncio.sleep(0.001)
                order.append("timer")

            async def busy() -> None:
                for i in range(6):
                    order.append(f"b{i}")
                    await asyncio.sleep(0)

            async def scenario() -> None:
                await asyncio.gather(timed(), busy())

            self.assertEqual(run_once(scenario, seed=seed).outcome, "pass")
            orders.add(tuple(order))
        self.assertIn(("b0", "b1", "b2", "b3", "b4", "b5", "timer"), orders)  # no time passes: the stock order
        self.assertGreater(len(orders), 1)  # time passing during callbacks lands the timer earlier


if __name__ == "__main__":
    unittest.main()
