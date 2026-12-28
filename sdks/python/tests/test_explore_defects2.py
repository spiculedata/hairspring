"""Second round of defects: false alarms from shield and from the wall-clock limit, objects kept alive, the alarm
handler left behind, replay finding the file it hashes, and `random.seed()`."""

import asyncio
import os
import random
import signal
import subprocess
import sys
import unittest
import weakref

import hairspring as hs
from hairspring.explore import CancelSpec, Limits, explore_cancel

from .explore_support import Workdir, cli, run
from .support import SRC_DIR


class UnretrievedFailureTests(unittest.TestCase):
    def loop(self):  # type: ignore[no-untyped-def]
        from hairspring.explore._chooser import SeededChooser
        from hairspring.explore._loop import DeterministicLoop

        loop = DeterministicLoop(SeededChooser(0))
        self.addCleanup(loop.close)
        return loop

    def test_a_logged_shield_failure_is_not_an_unretrieved_failure(self) -> None:
        loop = self.loop()

        async def boom() -> None:
            raise KeyError(3)

        coroutine = boom()
        task = loop.create_task(coroutine, name="load")
        coroutine.close()
        loop.call_exception_handler(
            {"message": "KeyError exception in shielded future", "exception": KeyError(3), "future": task}
        )
        self.assertEqual(loop.dropped_failures, [])
        task.cancel()

    def test_only_the_never_retrieved_message_counts(self) -> None:
        loop = self.loop()

        async def boom() -> None:
            raise KeyError(3)

        coroutine = boom()
        task = loop.create_task(coroutine, name="load")
        coroutine.close()
        loop.call_exception_handler(
            {"message": "Task exception was never retrieved", "exception": KeyError(3), "future": task}
        )
        self.assertEqual(len(loop.dropped_failures), 1)
        task.cancel()

    def test_single_flight_through_shield_with_one_waiter_cancelled_is_quiet(self) -> None:
        async def scenario() -> None:
            async def load() -> None:
                await asyncio.sleep(0.1)
                raise KeyError(3)

            shared = asyncio.create_task(load())
            handled: list[int] = []

            async def waiter() -> None:
                try:
                    await asyncio.shield(shared)
                except KeyError:
                    handled.append(1)

            tasks = [asyncio.create_task(waiter(), name=name) for name in "abc"]
            await asyncio.gather(*tasks, return_exceptions=True)
            hs.always(len(handled) >= 2, "flight.handled", "the others handled the failure")

        self.assertEqual(explore_cancel(scenario, "a", range(5)).outcome, "pass")


class WallLimitTests(unittest.TestCase):
    def test_a_property_failing_in_the_programs_finally_after_the_limit_is_inconclusive(self) -> None:
        async def scenario() -> None:
            try:
                while True:
                    pass
            finally:
                hs.always(False, "limit.finally", "the clean-up expected the program to have finished")

        result = run(scenario, limits=Limits(max_wall_seconds=0.2))
        self.assertEqual(result.outcome, "inconclusive", result.failure)

    def test_a_property_that_failed_before_the_limit_is_still_a_violation(self) -> None:
        async def scenario() -> None:
            hs.always(False, "limit.before", "failed first")
            while True:
                pass

        result = run(scenario, limits=Limits(max_wall_seconds=0.2))
        self.assertEqual(result.outcome, "violation")


class KeptAliveTests(unittest.TestCase):
    def test_the_cancelled_target_does_not_keep_its_locals_alive(self) -> None:
        class Session:
            pass

        async def scenario() -> None:
            refs: list[weakref.ref[Session]] = []

            async def worker() -> None:
                session = Session()
                refs.append(weakref.ref(session))
                await asyncio.sleep(1)

            await asyncio.gather(asyncio.create_task(worker(), name="s"), return_exceptions=True)
            await asyncio.sleep(0)
            hs.always(refs[0]() is None, "alive.session", "the session was freed")

        result = run(scenario, cancel=CancelSpec("s", 1))
        self.assertEqual(result.outcome, "pass", result.failure)


class SecondCancelTests(unittest.TestCase):
    def test_a_cancel_of_another_task_is_not_a_second_cancel_of_the_target(self) -> None:
        async def scenario() -> None:
            async def target() -> None:
                try:
                    await asyncio.sleep(5)
                except asyncio.CancelledError:
                    hs.always(False, "second.target", "the target was cancelled")
                    raise

            other = asyncio.create_task(asyncio.sleep(50), name="other")
            task = asyncio.create_task(target(), name="t")
            await asyncio.gather(task, return_exceptions=True)
            other.cancel()
            await asyncio.gather(other, return_exceptions=True)

        self.assertEqual(explore_cancel(scenario, "t", range(2)).outcome, "violation")


class RandomSeedTests(unittest.TestCase):
    def test_random_seed_without_arguments_repeats_for_a_seed(self) -> None:
        draws: list[float] = []

        async def scenario() -> None:
            random.seed()
            draws.append(random.random())

        run(scenario, 3)
        run(scenario, 3)
        run(scenario, 4)
        self.assertEqual(draws[0], draws[1])
        self.assertNotEqual(draws[0], draws[2])


STRESS = """
import asyncio, signal, sys, warnings, io, contextlib
warnings.simplefilter("ignore")
from hairspring.explore import Limits, run_once
async def s():
    await asyncio.sleep(0)
with contextlib.redirect_stderr(io.StringIO()):
    for i in range(int(sys.argv[1])):
        run_once(s, seed=0, limits=Limits(max_wall_seconds=0.00001 + (i % 100) * 0.000002))
print("default" if signal.getsignal(signal.SIGALRM) == signal.SIG_DFL else "other")
"""

AFTER = """
import asyncio, signal, time
from hairspring.explore import run_once
async def s():
    pass
run_once(s, seed=0)
signal.alarm(1)
t = time.time()
while time.time() - t < 3:
    pass
print("the default alarm action did not run")
"""


PENDING = """
import signal
from hairspring.explore._wall import _back_to_default
signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGALRM})
signal.raise_signal(signal.SIGALRM)  # an alarm that arrived while the timer was being cleared
_back_to_default()
print("survived", signal.getsignal(signal.SIGALRM) == signal.SIG_DFL)
"""


def _python(source: str, *args: str) -> subprocess.CompletedProcess[str]:
    env = dict(os.environ, PYTHONPATH=SRC_DIR, HAIRSPRING_EVENTS="off")
    return subprocess.run([sys.executable, "-c", source, *args], env=env, capture_output=True, text=True, timeout=300)


class AlarmDefaultTests(unittest.TestCase):
    def test_the_default_alarm_action_is_back_after_a_run(self) -> None:
        done = _python(AFTER)
        self.assertEqual(done.returncode, -signal.SIGALRM, done.stdout + done.stderr)

    def test_an_alarm_already_pending_is_consumed_before_the_default_comes_back(self) -> None:
        done = _python(PENDING)
        self.assertEqual((done.returncode, done.stdout.strip()), (0, "survived True"), done.stderr)

    def test_many_timed_runs_never_end_the_process_and_leave_the_default(self) -> None:
        for _ in range(2):
            done = _python(STRESS, "300")
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertEqual(done.stdout.strip(), "default")


class ReplayFindsTheHashedFileTests(unittest.TestCase):
    SCENARIO = """
import asyncio
import hairspring as hs

async def s():
    box = {"v": 0}
    async def bump():
        seen = box["v"]
        await asyncio.sleep(0)
        box["v"] = seen + 1
    await asyncio.gather(bump(), bump())
    hs.always(box["v"] == 2, "shadow.v", "both counted")
"""

    def setUp(self) -> None:
        self.work = Workdir()
        self.addCleanup(self.work.cleanup)
        self.work.write("m.py", self.SCENARIO)
        self.out = os.path.join(self.work.path, "f.json")
        self.assertEqual(cli(["m:s", "--seeds", "30", "--out", self.out], self.work.path).returncode, 1)

    def test_a_package_that_now_shadows_the_module_is_refused_before_it_runs(self) -> None:
        os.makedirs(os.path.join(self.work.path, "m"))
        self.work.write("m/__init__.py", 'print("SHADOW-RAN")\n' + self.SCENARIO)
        done = cli(["--replay", self.out], self.work.path)
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertNotIn("SHADOW-RAN", done.stdout)
        self.assertIn("source hash", done.stderr)

    def test_a_dotted_scenario_is_found_without_running_the_package(self) -> None:
        os.makedirs(os.path.join(self.work.path, "pkg"))
        self.work.write("pkg/__init__.py", 'print("PKG-INIT-RAN")\n')
        self.work.write("pkg/inner.py", self.SCENARIO)
        out = os.path.join(self.work.path, "g.json")
        self.assertEqual(cli(["pkg.inner:s", "--seeds", "30", "--out", out], self.work.path).returncode, 1)
        self.work.write("pkg/inner.py", self.SCENARIO + "\n# edited\n")
        done = cli(["--replay", out], self.work.path)
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertNotIn("PKG-INIT-RAN", done.stdout)


if __name__ == "__main__":
    unittest.main()
