"""The deterministic loop: virtual time, scheduling choices, failures it must notice, and caps."""

import asyncio
import time
import unittest

import hairspring as hs
from hairspring.explore import external, run_once

from hairspring.explore import Limits

from .explore_support import run, small_limits


class VirtualTimeTests(unittest.TestCase):
    def test_sleeping_takes_virtual_time_not_real_time(self) -> None:
        async def scenario() -> None:
            await asyncio.sleep(1000)

        started = time.perf_counter()
        result = run(scenario)
        self.assertEqual(result.outcome, "pass")
        self.assertEqual(result.virtual_seconds, 1000.0)
        self.assertLess(time.perf_counter() - started, 2.0)

    def test_the_clock_functions_follow_the_virtual_clock(self) -> None:
        seen: list[tuple[float, float, float]] = []

        async def scenario() -> None:
            loop = asyncio.get_running_loop()
            before = (time.monotonic(), time.time(), loop.time())
            await asyncio.sleep(5)
            after = (time.monotonic(), time.time(), loop.time())
            seen.append(tuple(round(a - b, 6) for a, b in zip(after, before)))  # type: ignore[arg-type]

        self.assertEqual(run(scenario).outcome, "pass")
        self.assertEqual(seen, [(5.0, 5.0, 5.0)])

    def test_the_real_clock_is_back_after_a_run(self) -> None:
        original = time.monotonic

        async def scenario() -> None:
            await asyncio.sleep(1)

        run(scenario)
        self.assertIs(time.monotonic, original)

    def test_sleeps_of_different_lengths_wake_in_deadline_order_when_no_time_passes_in_callbacks(self) -> None:
        for seed in range(0, 60, 3):  # these seeds never add time to a callback
            order: list[int] = []

            async def napper(n: int) -> None:
                await asyncio.sleep(n)
                order.append(n)

            async def scenario() -> None:
                await asyncio.gather(napper(3), napper(1), napper(2))

            self.assertEqual(run(scenario, seed).outcome, "pass")
            self.assertEqual(order, [1, 2, 3], f"seed {seed}")

    def test_a_sleep_never_ends_early_for_any_seed(self) -> None:
        for seed in range(60):
            late: list[float] = []

            async def napper(n: int) -> None:
                started = asyncio.get_running_loop().time()
                await asyncio.sleep(n)
                late.append(asyncio.get_running_loop().time() - started - n)

            async def scenario() -> None:
                await asyncio.gather(napper(3), napper(1), napper(2))

            self.assertEqual(run(scenario, seed).outcome, "pass")
            self.assertTrue(all(extra >= -1e-9 for extra in late), f"seed {seed}: {late}")

    def test_timers_with_one_deadline_keep_the_order_they_were_made_in_for_every_seed(self) -> None:
        for seed in range(60):
            order: list[str] = []

            async def scenario() -> None:
                loop = asyncio.get_running_loop()
                loop.call_later(1, order.append, "a")
                loop.call_later(1, order.append, "b")
                await asyncio.sleep(2)

            run(scenario, seed)
            self.assertEqual(order, ["a", "b"], f"seed {seed}")

    def test_outside_events_started_together_can_finish_in_either_order(self) -> None:
        orders: set[tuple[str, ...]] = set()
        for seed in range(60):
            order: list[str] = []

            async def waiter(name: str) -> None:
                await external(name)
                order.append(name)

            async def scenario() -> None:
                await asyncio.gather(waiter("a"), waiter("b"))

            self.assertEqual(run(scenario, seed).outcome, "pass")
            orders.add(tuple(order))
        self.assertEqual(orders, {("a", "b"), ("b", "a")})

    def test_an_outside_event_outside_the_explorer_is_refused_clearly(self) -> None:
        with self.assertRaises(RuntimeError):
            asyncio.run(external("x"))

    def test_a_cancelled_timer_never_fires(self) -> None:
        fired: list[str] = []

        async def scenario() -> None:
            loop = asyncio.get_running_loop()
            handle = loop.call_later(1, fired.append, "late")
            loop.call_later(2, fired.append, "kept")
            handle.cancel()
            await asyncio.sleep(3)

        self.assertEqual(run(scenario).outcome, "pass")
        self.assertEqual(fired, ["kept"])

    def test_wait_for_and_timeout_use_virtual_time(self) -> None:
        outcomes: list[str] = []

        async def scenario() -> None:
            try:
                await asyncio.wait_for(asyncio.sleep(10), 1)
            except TimeoutError:
                outcomes.append("wait_for")
            try:
                async with asyncio.timeout(2):
                    await asyncio.sleep(10)
            except TimeoutError:
                outcomes.append("timeout")

        result = run(scenario)
        self.assertEqual(result.outcome, "pass")
        self.assertEqual(outcomes, ["wait_for", "timeout"])
        self.assertEqual(result.virtual_seconds, 3.0)


class SchedulingChoiceTests(unittest.TestCase):
    @staticmethod
    def two_tasks(order: list[str]):  # type: ignore[no-untyped-def]
        async def worker(name: str) -> None:
            order.append(name)

        async def scenario() -> None:
            first = asyncio.create_task(worker("a"))
            second = asyncio.create_task(worker("b"))
            await asyncio.gather(first, second)

        return scenario

    def test_one_seed_gives_one_trace(self) -> None:
        traces = {run(self.two_tasks([]), seed=7).trace for _ in range(3)}
        self.assertEqual(len(traces), 1)

    def test_the_default_order_is_first_in_first_out_for_every_seed(self) -> None:
        for seed in range(60):
            order: list[str] = []
            self.assertEqual(run(self.two_tasks(order), seed).outcome, "pass")
            self.assertEqual(order, ["a", "b"], f"seed {seed}")

    def test_the_opt_in_shuffle_does_reorder_and_records_each_choice(self) -> None:
        orders: set[tuple[str, ...]] = set()
        for seed in range(30):
            order: list[str] = []
            result = run(self.two_tasks(order), seed, limits=small_limits(order="free"))
            orders.add(tuple(order))
            self.assertTrue(result.choices)
        self.assertEqual(orders, {("a", "b"), ("b", "a")})

    def test_call_soon_callbacks_from_one_source_keep_their_order_in_every_mode(self) -> None:
        for mode in ("stock", "free"):
            for seed in range(20):
                order: list[str] = []

                async def scenario() -> None:
                    loop = asyncio.get_running_loop()
                    loop.call_soon(order.append, "f")
                    loop.call_soon(order.append, "g")
                    await asyncio.sleep(0)
                    await asyncio.sleep(0)

                run(scenario, seed, limits=small_limits(order=mode))
                self.assertEqual(order, ["f", "g"], f"{mode} seed {seed}")

    def test_an_unknown_order_is_refused(self) -> None:
        with self.assertRaises(ValueError):
            run(self.two_tasks([]), 0, limits=small_limits(order="source"))


class FailureDetectionTests(unittest.TestCase):
    def test_nothing_runnable_with_a_task_waiting_is_a_deadlock(self) -> None:
        async def scenario() -> None:
            async def stuck() -> None:
                await asyncio.Event().wait()

            asyncio.create_task(stuck(), name="stuck-one")
            await asyncio.Event().wait()

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.kind, "deadlock")
        self.assertIn("stuck-one", result.failure.message)
        self.assertIn("main", result.failure.message)

    def test_waiting_for_a_timer_is_not_a_deadlock(self) -> None:
        async def scenario() -> None:
            await asyncio.sleep(5)

        self.assertEqual(run(scenario).outcome, "pass")

    def test_an_exception_from_the_scenario_is_a_violation(self) -> None:
        async def scenario() -> None:
            await asyncio.sleep(0)
            raise KeyError("boom")

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.key, "exception:KeyError")

    def test_exception_groups_from_a_task_group_are_reported(self) -> None:
        async def fail(exc: Exception) -> None:
            await asyncio.sleep(0)
            raise exc

        async def scenario() -> None:
            async with asyncio.TaskGroup() as group:
                group.create_task(fail(ValueError("one")))
                group.create_task(fail(KeyError("two")))

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.key, "exception:ExceptionGroup")
        self.assertTrue("ValueError" in result.failure.message or "KeyError" in result.failure.message)

    def test_a_handled_exception_group_passes(self) -> None:
        handled: list[str] = []

        async def fail() -> None:
            await asyncio.sleep(0)
            raise ValueError("one")

        async def scenario() -> None:
            try:
                async with asyncio.TaskGroup() as group:
                    group.create_task(fail())
                    group.create_task(asyncio.sleep(1))
            except* ValueError:
                handled.append("ValueError")

        self.assertEqual(run(scenario).outcome, "pass")
        self.assertEqual(handled, ["ValueError"])

    def test_a_background_task_that_raised_and_was_never_awaited_is_a_violation(self) -> None:
        async def scenario() -> None:
            async def broken() -> None:
                raise RuntimeError("lost")

            asyncio.create_task(broken())
            await asyncio.sleep(1)

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.kind, "task-exception")

    def test_a_task_exception_the_scenario_collects_is_not_a_violation(self) -> None:
        async def scenario() -> None:
            async def broken() -> None:
                raise RuntimeError("expected")

            outcomes = await asyncio.gather(broken(), asyncio.sleep(0), return_exceptions=True)
            hs.always(isinstance(outcomes[0], RuntimeError), "test.collected", "collected")

        self.assertEqual(run(scenario).outcome, "pass")

    def test_an_exception_in_a_callback_is_a_violation(self) -> None:
        def broken() -> None:
            raise ValueError("in callback")

        async def scenario() -> None:
            asyncio.get_running_loop().call_soon(broken)
            await asyncio.sleep(1)

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.kind, "callback-exception")

    def test_a_false_always_is_a_violation_naming_the_property(self) -> None:
        async def scenario() -> None:
            hs.always(1 + 1 == 2, "test.fine", "fine")
            hs.always(False, "test.broken", "this is broken", 7)

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        assert result.failure is not None
        self.assertEqual(result.failure.key, "property:test.broken")
        self.assertIn("values=[7]", result.failure.message)

    def test_a_true_always_and_unmet_sometimes_pass(self) -> None:
        async def scenario() -> None:
            hs.always(True, "test.ok", "ok")
            hs.sometimes(False, "test.rare", "never")

        self.assertEqual(run(scenario).outcome, "pass")

    def test_reaching_an_unreachable_point_is_a_violation(self) -> None:
        async def scenario() -> None:
            hs.unreachable("test.never", "should not get here")

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")

    def test_a_property_failure_is_reported_before_a_later_deadlock(self) -> None:
        async def scenario() -> None:
            hs.always(False, "test.first", "first")
            await asyncio.Event().wait()

        result = run(scenario)
        assert result.failure is not None
        self.assertEqual(result.failure.kind, "property")

    def test_the_sdk_runtime_is_restored_after_a_run(self) -> None:
        before = hs._runtime

        async def scenario() -> None:
            hs.always(False, "test.restore", "x")

        run(scenario)
        self.assertIs(hs._runtime, before)

    def test_tasks_left_running_are_cancelled_at_the_end(self) -> None:
        cancelled: list[bool] = []

        async def scenario() -> None:
            async def background() -> None:
                try:
                    await asyncio.sleep(100)
                except asyncio.CancelledError:
                    cancelled.append(True)
                    raise

            asyncio.create_task(background())
            await asyncio.sleep(1)

        self.assertEqual(run(scenario).outcome, "pass")
        self.assertEqual(cancelled, [True])


class CapTests(unittest.TestCase):
    def test_a_step_cap_is_inconclusive_never_a_pass(self) -> None:
        async def scenario() -> None:
            while True:
                await asyncio.sleep(0)

        result = run(scenario, limits=small_limits(max_steps=500))
        self.assertEqual(result.outcome, "inconclusive")
        self.assertIn("step cap", result.detail)

    def test_a_virtual_time_cap_is_inconclusive_never_a_pass(self) -> None:
        async def scenario() -> None:
            await asyncio.sleep(10_000)

        result = run(scenario, limits=small_limits(max_virtual_seconds=60))
        self.assertEqual(result.outcome, "inconclusive")
        self.assertIn("virtual time cap", result.detail)

    def test_a_task_that_never_awaits_ends_as_inconclusive_by_wall_clock(self) -> None:
        async def scenario() -> None:
            while True:
                pass

        started = time.perf_counter()
        result = run(scenario, limits=Limits(max_wall_seconds=0.3))
        self.assertEqual(result.outcome, "inconclusive")
        self.assertIn("wall-clock", result.detail)
        self.assertLess(time.perf_counter() - started, 5.0)

    def test_the_wall_clock_limit_is_removed_and_the_signal_handler_restored(self) -> None:
        import signal

        before = signal.getsignal(signal.SIGALRM)

        async def scenario() -> None:
            await asyncio.sleep(1)

        self.assertEqual(run(scenario, limits=Limits(max_wall_seconds=5)).outcome, "pass")
        self.assertIs(signal.getsignal(signal.SIGALRM), before)
        self.assertEqual(signal.getitimer(signal.ITIMER_REAL)[0], 0.0)

    def test_a_program_cannot_swallow_the_wall_clock_limit_with_except_exception(self) -> None:
        async def scenario() -> None:
            while True:
                try:
                    while True:
                        pass
                except Exception:
                    pass

        self.assertEqual(run(scenario, limits=Limits(max_wall_seconds=0.2)).outcome, "inconclusive")

    def test_a_scenario_that_is_not_async_is_an_error(self) -> None:
        result = run_once(lambda: 5, seed=0)  # type: ignore[arg-type,return-value]
        self.assertEqual(result.outcome, "error")

    def test_a_scenario_that_ends_cancelled_is_an_error_with_advice(self) -> None:
        async def scenario() -> None:
            raise asyncio.CancelledError

        result = run(scenario)
        self.assertEqual(result.outcome, "error")
        self.assertIn("catch the cancellation", result.detail)


if __name__ == "__main__":
    unittest.main()
