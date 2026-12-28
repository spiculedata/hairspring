"""One test per defect that checking the explorer against separately written programs found (false alarms, missed refusals, leaks)."""

import asyncio
import contextlib
import io
import gc
import os
import random
import signal
import sys
import tempfile
import threading
import time
import unittest
import warnings
from concurrent.futures import Future, ThreadPoolExecutor

import hairspring as hs
from hairspring.explore import CancelSpec, Limits, explore_cancel, explore_seeds, run_once
from hairspring.explore._loop import DeterministicLoop

from .explore_support import run


class CancelDeliveryTests(unittest.TestCase):
    def test_the_program_cancelling_the_task_first_means_no_injected_cancel_during_its_cleanup(self) -> None:
        async def scenario() -> None:
            closed: list[int] = []

            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                finally:
                    await asyncio.sleep(0.1)
                    closed.append(1)

            task = asyncio.create_task(worker(), name="t")
            await asyncio.sleep(1)
            task.cancel()
            await asyncio.gather(task, return_exceptions=True)
            hs.always(closed == [1], "graceful", "cleanup finished")

        found = explore_cancel(scenario, "t", range(10))
        self.assertEqual(found.outcome, "pass", found.failing.failure if found.failing else "")

    def test_a_second_cancel_by_the_program_after_the_injected_one_is_not_reported(self) -> None:
        async def scenario() -> None:
            closed: list[int] = []

            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                finally:
                    await asyncio.sleep(1)
                    closed.append(1)

            task = asyncio.create_task(worker(), name="t")
            await asyncio.sleep(0.5)
            task.cancel()  # a second canceller, arriving while the cleanup of the first is running
            await asyncio.gather(task, return_exceptions=True)
            hs.always(closed == [1], "cleanup", "cleanup finished")

        self.assertEqual(explore_cancel(scenario, "t", range(10)).outcome, "pass")

    def test_a_second_cancel_by_the_program_is_not_reported_when_the_run_then_reaches_a_cap(self) -> None:
        async def scenario() -> None:
            closed: list[int] = []

            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                finally:
                    await asyncio.sleep(1)
                    closed.append(1)

            task = asyncio.create_task(worker(), name="t")
            await asyncio.sleep(0.5)
            task.cancel()
            await asyncio.gather(task, return_exceptions=True)
            hs.always(closed == [1], "cleanup", "cleanup finished")
            while not closed:  # never ends once the second cancel has cut the cleanup short
                await asyncio.sleep(1)

        found = explore_cancel(scenario, "t", range(10), Limits(max_steps=2000, max_virtual_seconds=300.0))
        self.assertEqual(found.outcome, "inconclusive", found.failing.failure if found.failing else "")

    def test_nothing_is_injected_while_the_run_is_shutting_down(self) -> None:
        async def scenario() -> None:
            async def background() -> None:
                ok = False
                try:
                    await asyncio.sleep(100)
                finally:
                    try:
                        await asyncio.sleep(0.1)
                        ok = True
                    finally:
                        hs.always(ok, "bg.cleanup", "cleanup finished")

            asyncio.create_task(background(), name="t")
            await asyncio.sleep(0)

        self.assertEqual(explore_cancel(scenario, "t", range(10)).outcome, "pass")


class DrainAndCountTests(unittest.TestCase):
    def test_the_clean_up_after_the_scenario_gets_its_own_step_allowance(self) -> None:
        async def scenario() -> None:
            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                finally:
                    for _ in range(200):
                        await asyncio.sleep(0)
                    hs.always(False, "drain.reached", "the clean-up ran to its end")

            asyncio.create_task(worker())
            await asyncio.sleep(1)

        result = run(scenario, limits=Limits(max_steps=100))
        self.assertEqual(result.outcome, "violation", result.detail)

    def test_an_async_generator_still_open_at_the_end_is_closed_by_shutdown(self) -> None:
        held: list[object] = []

        async def scenario() -> None:
            async def numbers():  # type: ignore[no-untyped-def]
                try:
                    yield 1
                    yield 2
                finally:
                    hs.always(False, "agen.shutdown", "the open generator was closed at the end")

            gen = numbers()
            held.append(gen)  # a reference outside the scenario keeps it open until shutdown
            await gen.__anext__()

        self.assertEqual(run(scenario).outcome, "violation")

    def test_points_in_the_clean_up_after_the_programs_own_cancel_are_not_counted(self) -> None:
        async def scenario() -> None:
            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                finally:
                    await asyncio.sleep(0.1)

            task = asyncio.create_task(worker(), name="t")
            await asyncio.sleep(1)
            task.cancel()
            await asyncio.gather(task, return_exceptions=True)

        result = run(scenario, cancel=CancelSpec("t"))
        self.assertEqual(result.suspensions, 1)  # only the wait in sleep(100); the clean-up's sleep is not a point

    def test_points_during_the_final_shutdown_are_not_counted(self) -> None:
        async def scenario() -> None:
            async def worker() -> None:
                try:
                    await asyncio.sleep(100)
                except asyncio.CancelledError:
                    asyncio.current_task().uncancel()  # type: ignore[union-attr]
                    for _ in range(3):
                        await asyncio.sleep(0)

            asyncio.create_task(worker(), name="t")
            await asyncio.sleep(1)

        self.assertEqual(run(scenario, cancel=CancelSpec("t")).suspensions, 1)

    def test_a_cancel_the_program_got_in_first_is_reported_as_not_injected(self) -> None:
        async def scenario() -> None:
            async def worker() -> None:
                await asyncio.sleep(0)
                try:
                    await asyncio.sleep(10)
                finally:
                    await asyncio.sleep(0.5)

            loop = asyncio.get_running_loop()
            task = asyncio.create_task(worker(), name="t")
            loop.call_soon(task.cancel)  # queued ahead of the worker's next step
            await asyncio.gather(task, return_exceptions=True)

        result = run(scenario, cancel=CancelSpec("t", 1))
        self.assertTrue(result.cancel_fired)
        self.assertIn("not injected", result.cancel_delivery)

    def test_a_failed_task_freed_before_the_end_is_still_reported(self) -> None:
        from hairspring.explore._chooser import SeededChooser
        from hairspring.explore._run import _task_failures

        loop = DeterministicLoop(SeededChooser(0))
        self.addCleanup(loop.close)

        async def boom() -> None:
            raise ValueError("lost")

        coroutine = boom()
        task = loop.create_task(coroutine, name="gone")
        coroutine.close()
        loop.call_exception_handler(
            {"message": "Task exception was never retrieved", "exception": ValueError("lost"), "future": task}
        )
        failures = _task_failures(loop)
        self.assertEqual([f.key for f in failures], ["task-exception:ValueError"])
        self.assertIn("gone", failures[0].message)
        task.cancel()


class StepAndClockTests(unittest.TestCase):
    def test_a_far_timer_is_not_crossed_by_a_step(self) -> None:
        for seed in range(60):
            seen: list[float] = []

            async def scenario() -> None:
                loop = asyncio.get_running_loop()
                start = loop.time()
                loop.call_later(600, seen.append, -1.0)
                for _ in range(50):
                    await asyncio.sleep(0)
                seen.append(loop.time() - start)

            run(scenario, seed)
            self.assertEqual(0 <= seen[0] < 600, True, f"seed {seed}: {seen}")

    def test_a_timer_inside_the_bound_can_be_crossed_by_a_step_for_some_seeds(self) -> None:
        orders: set[tuple[str, ...]] = set()
        for seed in range(120):
            order: list[str] = []

            async def timed() -> None:
                await asyncio.sleep(0.9)
                order.append("timer")

            async def busy() -> None:
                for i in range(8):
                    order.append(f"b{i}")
                    await asyncio.sleep(0)

            async def scenario() -> None:
                await asyncio.gather(timed(), busy())

            run(scenario, seed)
            orders.add(tuple(order))
        self.assertGreater(len(orders), 1)
        self.assertIn(tuple(f"b{i}" for i in range(8)) + ("timer",), orders)

    def test_the_other_clocks_agree_with_the_loops(self) -> None:
        async def scenario() -> None:
            loop = asyncio.get_running_loop()
            await asyncio.sleep(3)
            assert time.monotonic() == loop.time(), (time.monotonic(), loop.time())
            assert time.perf_counter() == loop.time()
            assert time.process_time() == loop.time() - 1000.0
            assert time.thread_time() == loop.time() - 1000.0
            assert time.process_time_ns() == int((loop.time() - 1000.0) * 1_000_000_000)
            assert time.monotonic_ns() == int(loop.time() * 1_000_000_000)
            assert time.perf_counter_ns() == int(loop.time() * 1_000_000_000)
            assert time.clock_gettime(time.CLOCK_MONOTONIC) == loop.time()
            assert time.clock_gettime_ns(time.CLOCK_MONOTONIC) == int(loop.time() * 1_000_000_000)
            assert time.clock_gettime(time.CLOCK_REALTIME) == time.time()
            assert time.gmtime().tm_year == time.gmtime(time.time()).tm_year
            assert time.gmtime() == time.gmtime(time.time())
            assert time.localtime() == time.localtime(time.time())
            assert time.ctime() == time.ctime(time.time())

        result = run(scenario)
        self.assertEqual(result.outcome, "pass", result.failure)

    def test_cpu_clocks_are_deterministic(self) -> None:
        seen: list[tuple[float, float]] = []

        async def scenario() -> None:
            await asyncio.sleep(2)
            seen.append((time.process_time(), time.thread_time()))

        run(scenario, 1)
        run(scenario, 1)
        self.assertEqual(seen[0], seen[1])

    def test_the_real_clocks_are_back_after_a_run(self) -> None:
        names = ("time", "monotonic", "perf_counter", "process_time", "gmtime", "localtime", "ctime", "clock_gettime")
        before = [getattr(time, n) for n in names]

        async def scenario() -> None:
            await asyncio.sleep(1)

        run(scenario)
        self.assertEqual([getattr(time, n) for n in names], before)


class ExternalDelayTests(unittest.TestCase):
    def test_every_documented_delay_is_reachable(self) -> None:
        from hairspring.explore import external

        seen: set[float] = set()
        for seed in range(0, 300, 3):  # seeds whose steps take no time, so the wait is the delay alone

            async def scenario() -> None:
                loop = asyncio.get_running_loop()
                start = loop.time()
                await external("reply")
                seen.add(round(loop.time() - start, 6))

            run(scenario, seed)
        self.assertEqual(seen, {0.0, 0.01, 0.1, 1.0})


class LoopMethodTests(unittest.TestCase):
    def test_shutdown_asyncgens_is_the_real_one(self) -> None:
        import asyncio.base_events as base

        self.assertIs(DeterministicLoop.shutdown_asyncgens, base.BaseEventLoop.shutdown_asyncgens)


class EscapeRouteTests(unittest.TestCase):
    def test_a_running_thread_pool_is_refused_not_a_false_deadlock(self) -> None:
        pool = ThreadPoolExecutor(1)
        self.addCleanup(pool.shutdown)
        pool.submit(int).result()  # the worker thread now exists

        async def submit() -> None:
            pool.submit(int)

        async def wrap() -> None:
            await asyncio.wrap_future(Future())

        for scenario in (submit, wrap):
            with self.subTest(scenario.__name__):
                result = run(scenario)
                self.assertEqual(result.outcome, "error", result.failure)
                self.assertIn("refused", result.detail)

    def test_a_process_pool_is_refused(self) -> None:
        from concurrent.futures import ProcessPoolExecutor

        pool = ProcessPoolExecutor.__new__(ProcessPoolExecutor)

        async def scenario() -> None:
            pool.submit(int)

        self.assertEqual(run(scenario).outcome, "error")

    def test_raw_threads_are_refused(self) -> None:
        import _thread

        async def scenario() -> None:
            _thread.start_new_thread(int, ())

        self.assertEqual(run(scenario).outcome, "error")

    def test_posix_spawn_and_spawn_are_refused(self) -> None:
        for call in (
            lambda: os.posix_spawn("/usr/bin/true", ["true"], os.environ),
            lambda: os.spawnv(os.P_WAIT, "/usr/bin/true", ["true"]),
            lambda: os.popen("true"),
        ):

            async def scenario() -> None:
                call()

            self.assertEqual(run(scenario).outcome, "error")

    def test_fork_multiprocessing_signal_and_the_exception_handler_are_refused(self) -> None:
        import multiprocessing

        async def fork() -> None:
            os.fork()

        async def process() -> None:
            multiprocessing.Process(target=int).start()

        async def sig() -> None:
            signal.signal(signal.SIGUSR2, lambda *_: None)

        async def handler() -> None:
            asyncio.get_running_loop().set_exception_handler(lambda *_: None)

        async def factory() -> None:
            asyncio.get_running_loop().set_task_factory(None)

        async def system() -> None:
            os.system("true")

        for scenario, expected in (
            (fork, "fork"),
            (process, "process"),
            (sig, "signal"),
            (handler, "set_exception_handler"),
            (factory, "set_task_factory"),
            (system, "system"),
        ):
            with self.subTest(expected):
                result = run(scenario)
                self.assertEqual(result.outcome, "error")
                self.assertIn(expected, result.detail)

    def test_idle_with_another_thread_alive_is_inconclusive_not_a_deadlock(self) -> None:
        release = threading.Event()
        thread = threading.Thread(target=release.wait)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(release.set)

        async def scenario() -> None:
            await asyncio.get_running_loop().create_future()

        result = run(scenario)
        self.assertEqual(result.outcome, "inconclusive", result.failure)
        self.assertIn("thread", result.detail)

    def test_idle_with_a_python_signal_handler_installed_is_inconclusive(self) -> None:
        previous = signal.signal(signal.SIGUSR1, lambda *_: None)
        self.addCleanup(signal.signal, signal.SIGUSR1, previous)

        async def scenario() -> None:
            await asyncio.get_running_loop().create_future()

        result = run(scenario)
        self.assertEqual(result.outcome, "inconclusive", result.failure)
        self.assertIn("signal", result.detail)

    def test_idle_with_nothing_else_alive_is_still_a_deadlock(self) -> None:
        async def scenario() -> None:
            await asyncio.get_running_loop().create_future()

        self.assertEqual(run(scenario).outcome, "violation")


class ExitAndLimitTests(unittest.TestCase):
    def test_system_exit_is_an_error_not_a_pass(self) -> None:
        async def scenario() -> None:
            raise SystemExit(0)

        result = run(scenario)
        self.assertEqual(result.outcome, "error")
        self.assertIn("exit", result.detail)

    def test_other_base_exceptions_are_findings_and_do_not_escape(self) -> None:
        async def scenario() -> None:
            raise BaseException("odd")

        self.assertEqual(run(scenario).outcome, "violation")

    def test_many_alarms_at_any_moment_never_leave_patches_or_handlers_behind(self) -> None:
        names = ((time, "time"), (time, "monotonic"), (time, "sleep"), (time, "perf_counter"), (time, "time_ns"))
        names += ((time, "monotonic_ns"), (time, "process_time"), (os, "urandom"), (os, "fork"), (signal, "signal"))
        names += ((os, "system"), (random.Random, "seed"), (gc, "disable"))
        saved = [(owner, name, getattr(owner, name)) for owner, name in names]
        state = random.getstate()
        handler = signal.getsignal(signal.SIGALRM)
        was_enabled = gc.isenabled()
        hooks = sys.get_asyncgen_hooks()

        async def scenario() -> None:
            await asyncio.sleep(0)

        with contextlib.redirect_stderr(io.StringIO()), warnings.catch_warnings():
            warnings.simplefilter("ignore")
            self._alarm_runs(scenario, saved)
        self.assertIsNone(asyncio._get_running_loop())
        self.assertEqual(sys.get_asyncgen_hooks(), hooks)
        self.assertIs(signal.getsignal(signal.SIGALRM), handler)
        self.assertEqual(random.getstate(), state)
        self.assertEqual(gc.isenabled(), was_enabled)

    def _alarm_runs(self, scenario: object, saved: list) -> None:
        for i in range(400):
            try:
                run_once(scenario, seed=0, limits=Limits(max_wall_seconds=0.00001 + (i % 100) * 0.000002))
            except BaseException as err:  # noqa: BLE001
                self.fail(f"run {i}: {err!r} escaped")
            for owner, name, original in saved:
                if getattr(owner, name) is not original:
                    for o, n, v in saved:
                        setattr(o, n, v)
                    self.fail(f"run {i}: {name} was left patched")

    def test_an_error_that_leaves_run_once_still_restores_the_handler_and_the_timer(self) -> None:
        from hairspring.explore import ReplayMismatch
        from hairspring.explore._chooser import ScriptedChooser

        handler = signal.getsignal(signal.SIGALRM)

        async def scenario() -> None:
            await asyncio.sleep(0)

        with self.assertRaises(ReplayMismatch):
            run_once(scenario, seed=0, chooser=ScriptedChooser([], strict=True), limits=Limits(max_wall_seconds=30))
        self.assertIs(signal.getsignal(signal.SIGALRM), handler)
        self.assertEqual(signal.getitimer(signal.ITIMER_REAL), (0.0, 0.0))

    def test_a_program_that_swallows_the_limit_still_ends_inconclusive(self) -> None:
        async def scenario() -> None:
            started = time.perf_counter  # the real one: it is patched only during a run, so look it up first
            del started
            for _ in range(3):
                try:
                    while True:
                        pass
                except BaseException:  # noqa: BLE001
                    break

        result = run(scenario, limits=Limits(max_wall_seconds=0.2))
        self.assertEqual(result.outcome, "inconclusive")


class OrderAndEntropyTests(unittest.TestCase):
    def test_task_order_is_sequential_so_a_task_group_aborts_in_creation_order(self) -> None:
        class Boom(Exception):
            pass

        for seed in range(20):
            log: list[int] = []
            hashes: list[int] = []

            async def worker(i: int) -> None:
                try:
                    await asyncio.sleep(9)
                finally:
                    log.append(i)

            async def bad() -> None:
                await asyncio.sleep(1)
                raise Boom

            async def scenario() -> None:
                junk = [object() for _ in range(seed * 7)]  # shifts addresses between runs
                try:
                    async with asyncio.TaskGroup() as group:
                        for i in range(8):
                            hashes.append(hash(group.create_task(worker(i))))
                        group.create_task(bad())
                except* Boom:
                    pass
                del junk

            self.assertEqual(run(scenario, seed).outcome, "pass")
            self.assertEqual(log, list(range(8)), f"seed {seed}")
            self.assertEqual(hashes, list(range(hashes[0], hashes[0] + 8)))

    def test_unseeded_random_instances_repeat_for_a_seed(self) -> None:
        draws: list[float] = []

        async def scenario() -> None:
            draws.append(random.Random().random())

        run(scenario, 5)
        run(scenario, 5)
        run(scenario, 6)
        self.assertEqual(draws[0], draws[1])
        self.assertNotEqual(draws[0], draws[2])

    def test_temporary_file_names_are_refused(self) -> None:
        async def scenario() -> None:
            tempfile.mkdtemp()

        self.assertEqual(run(scenario).outcome, "error")

    def test_garbage_collection_is_off_during_a_run_and_back_after(self) -> None:
        inside: list[bool] = []

        async def scenario() -> None:
            inside.append(gc.isenabled())

        gc.enable()
        run(scenario)
        self.assertEqual(inside, [False])
        self.assertTrue(gc.isenabled())

    def test_an_object_in_a_cycle_is_not_collected_at_a_random_moment(self) -> None:
        for seed in range(3):
            collected: list[int] = []

            class Cyclic:
                def __init__(self) -> None:
                    self.me = self

                def __del__(self) -> None:
                    collected.append(1)

            async def scenario() -> None:
                for _ in range(3000):
                    Cyclic()
                for _ in range(5):
                    await asyncio.sleep(0)
                hs.always(not collected, "gc.not_during_run", "no finaliser ran while the scenario ran")

            self.assertEqual(run(scenario, seed).outcome, "pass")
            collected.clear()
            gc.collect()


class RestoreTests(unittest.TestCase):
    def test_a_timer_that_was_running_before_the_run_is_running_after_it(self) -> None:
        signal.setitimer(signal.ITIMER_REAL, 500)
        self.addCleanup(signal.setitimer, signal.ITIMER_REAL, 0)

        async def scenario() -> None:
            await asyncio.sleep(0)

        run(scenario)
        remaining, _interval = signal.getitimer(signal.ITIMER_REAL)
        self.assertGreater(remaining, 400)

    def test_an_async_generator_dropped_during_the_run_is_closed_during_the_run(self) -> None:
        async def scenario() -> None:
            log: list[str] = []

            async def numbers():  # type: ignore[no-untyped-def]
                try:
                    yield 1
                    yield 2
                finally:
                    log.append("closed")

            gen = numbers()
            await gen.__anext__()
            del gen
            await asyncio.sleep(0)
            await asyncio.sleep(0)
            hs.always(log == ["closed"], "agen.closed", "the abandoned generator was closed")

        self.assertEqual(run(scenario).outcome, "pass")

    def test_a_failed_task_nobody_awaited_is_reported_even_when_it_was_freed(self) -> None:
        async def scenario() -> None:
            async def boom() -> None:
                raise ValueError("lost")

            asyncio.create_task(boom())
            await asyncio.sleep(0.1)

        result = run(scenario)
        self.assertEqual(result.outcome, "violation")
        self.assertEqual(result.failure.kind, "task-exception")  # type: ignore[union-attr]


class WeakReferenceTests(unittest.TestCase):
    def test_finished_tasks_and_their_results_are_not_kept_alive(self) -> None:
        import weakref

        class Result:
            pass

        async def make() -> Result:
            return Result()

        async def scenario() -> None:
            task = asyncio.create_task(make())
            result = await task
            ref = weakref.ref(result)
            del result, task
            await asyncio.sleep(0)
            await asyncio.sleep(0)
            hs.always(ref() is None, "weak.freed", "the result was freed")

        self.assertEqual(run(scenario).outcome, "pass")

    def test_the_search_still_finds_tasks_by_name(self) -> None:
        async def scenario() -> None:
            async def work() -> None:
                await asyncio.sleep(1)

            await asyncio.gather(asyncio.create_task(work(), name="named"), return_exceptions=True)

        self.assertEqual(explore_seeds(scenario, range(2)).outcome, "pass")
        self.assertTrue(
            run(
                scenario, 0, cancel=__import__("hairspring.explore", fromlist=["CancelSpec"]).CancelSpec("named")
            ).target_found
        )


if __name__ == "__main__":
    unittest.main()
