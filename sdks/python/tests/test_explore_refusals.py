"""What the loop cannot control is refused with a clear error, and other nondeterminism is pinned."""

import asyncio
import os
import random
import socket
import subprocess
import threading
import time
import unittest
import uuid

from .explore_support import run


class RefusalTests(unittest.TestCase):
    def assert_refused(self, scenario, expected: str) -> None:  # type: ignore[no-untyped-def]
        result = run(scenario)
        self.assertEqual(result.outcome, "error", result.failure)
        self.assertIn("refused", result.detail)
        self.assertIn(expected, result.detail)

    def test_an_executor_is_refused(self) -> None:
        async def scenario() -> None:
            await asyncio.get_running_loop().run_in_executor(None, int)

        self.assert_refused(scenario, "run_in_executor")

    def test_to_thread_is_refused(self) -> None:
        async def scenario() -> None:
            await asyncio.to_thread(int)

        self.assert_refused(scenario, "run_in_executor")

    def test_call_soon_threadsafe_is_refused(self) -> None:
        async def scenario() -> None:
            asyncio.get_running_loop().call_soon_threadsafe(int)

        self.assert_refused(scenario, "call_soon_threadsafe")

    def test_a_subprocess_is_refused(self) -> None:
        async def scenario() -> None:
            await asyncio.create_subprocess_exec("true")

        self.assert_refused(scenario, "subprocess_exec")

    def test_a_loop_level_socket_is_refused(self) -> None:
        async def scenario() -> None:
            await asyncio.open_connection("127.0.0.1", 9)

        self.assert_refused(scenario, "loop.")

    def test_a_signal_handler_is_refused(self) -> None:
        async def scenario() -> None:
            import signal

            asyncio.get_running_loop().add_signal_handler(signal.SIGUSR1, int)

        self.assert_refused(scenario, "add_signal_handler")

    def test_reading_a_file_descriptor_is_refused(self) -> None:
        async def scenario() -> None:
            asyncio.get_running_loop().add_reader(0, int)

        self.assert_refused(scenario, "add_reader")

    def test_a_thread_is_refused(self) -> None:
        async def scenario() -> None:
            threading.Thread(target=int).start()

        self.assert_refused(scenario, "thread")

    def test_a_raw_socket_is_refused(self) -> None:
        async def scenario() -> None:
            socket.socket()

        self.assert_refused(scenario, "socket")

    def test_a_name_lookup_is_refused(self) -> None:
        async def scenario() -> None:
            socket.getaddrinfo("localhost", 80)

        self.assert_refused(scenario, "getaddrinfo")

    def test_subprocess_run_is_refused(self) -> None:
        async def scenario() -> None:
            subprocess.run(["true"], check=False)

        self.assert_refused(scenario, "subprocess")

    def test_blocking_sleep_is_refused(self) -> None:
        async def scenario() -> None:
            time.sleep(0.01)

        self.assert_refused(scenario, "time.sleep")

    def test_system_randomness_is_refused(self) -> None:
        async def scenario() -> None:
            os.urandom(4)

        self.assert_refused(scenario, "urandom")

    def test_system_random_class_is_refused(self) -> None:
        async def scenario() -> None:
            random.SystemRandom().random()

        self.assert_refused(scenario, "urandom")

    def test_a_refusal_the_program_swallows_is_still_an_error(self) -> None:
        async def scenario() -> None:
            try:
                time.sleep(0.01)
            except Exception:
                pass

        result = run(scenario)
        self.assertEqual(result.outcome, "error")

    def test_the_real_functions_are_back_after_a_refusal(self) -> None:
        async def scenario() -> None:
            time.sleep(0.01)

        run(scenario)
        started = time.perf_counter()
        time.sleep(0.01)
        self.assertGreaterEqual(time.perf_counter() - started, 0.005)
        socket.socket().close()


class PinningTests(unittest.TestCase):
    def draw(self, seed: int) -> tuple[float, str]:
        drawn: list[tuple[float, str]] = []

        async def scenario() -> None:
            drawn.append((random.random(), str(uuid.uuid4())))

        self.assertEqual(run(scenario, seed).outcome, "pass")
        return drawn[0]

    def test_random_and_uuid4_repeat_for_a_seed_and_differ_between_seeds(self) -> None:
        self.assertEqual(self.draw(3), self.draw(3))
        self.assertNotEqual(self.draw(3), self.draw(4))

    def test_the_random_state_outside_a_run_is_not_disturbed(self) -> None:
        random.seed(99)
        expected = random.random()
        random.seed(99)
        self.draw(1)
        self.assertEqual(random.random(), expected)

    def test_uuid1_is_refused(self) -> None:
        async def scenario() -> None:
            uuid.uuid1()

        self.assertEqual(run(scenario).outcome, "error")


if __name__ == "__main__":
    unittest.main()
