"""Each buggy example, run on the stock loop's own scheduling code (with a virtual clock, so no test waits) with a real
trigger: a plain timing difference or an explicit cancel from another task. The fixed version must survive the same run.

These are the evidence that the four bugs can really happen on a stock loop and are not artefacts of the explorer."""

import asyncio
import os
import unittest

from hairspring.explore._cli import _import_path

from .explore_support import EXAMPLES_DIR
from .stock_loop import run_on_stock_loop


def example(name: str):  # type: ignore[no-untyped-def]
    return _import_path(os.path.join(EXAMPLES_DIR, f"{name}.py"))


class StockLoopTriggerTests(unittest.TestCase):
    def test_map_entry_fails_on_the_stock_loop_with_no_help(self) -> None:
        module = example("map_entry")
        self.assertNotEqual(run_on_stock_loop(module.buggy), [])
        self.assertEqual(run_on_stock_loop(module.fixed), [])

    def test_lost_wakeup_with_a_canceller_that_arrives_while_release_is_suspended(self) -> None:
        module = example("lost_wakeup")

        def scenario(gate_class):  # type: ignore[no-untyped-def]
            async def run() -> None:
                gate = gate_class()

                async def canceller() -> None:
                    await asyncio.sleep(1)  # the same instant the holder's sleep ends
                    await asyncio.sleep(0)  # one turn later: the holder is inside release()
                    holder.cancel()

                async def holder_body() -> None:
                    await gate.acquire()
                    try:
                        await asyncio.sleep(1)
                    finally:
                        await gate.release()

                async def waiter() -> None:
                    await gate.acquire()
                    await gate.release()

                cancelling = asyncio.create_task(canceller())  # created first, so its timer fires first
                holder = asyncio.create_task(holder_body())
                await asyncio.sleep(0.1)
                second = asyncio.create_task(waiter())
                await asyncio.gather(cancelling, holder, second, return_exceptions=True)

            return run

        buggy = run_on_stock_loop(scenario(module.Gate))
        self.assertTrue(buggy and "idle" in buggy[0], buggy)  # the waiter is never woken
        self.assertEqual(run_on_stock_loop(scenario(module.FixedGate)), [])

    def test_cache_poison_with_an_explicit_cancel_of_the_first_caller(self) -> None:
        module = example("cache_poison")

        def scenario(cache_class):  # type: ignore[no-untyped-def]
            async def run() -> None:
                cache = cache_class()
                first = asyncio.create_task(cache.get("k"))
                await asyncio.sleep(0.25)
                second = asyncio.create_task(cache.get("k"))
                await asyncio.sleep(0.25)
                first.cancel()
                await asyncio.gather(first, second, return_exceptions=True)

            return run

        buggy = run_on_stock_loop(scenario(module.Cache))
        self.assertTrue(buggy and "idle" in buggy[0], buggy)
        self.assertEqual(run_on_stock_loop(scenario(module.FixedCache)), [])

    def test_closed_connection_when_the_server_drops_before_the_reply(self) -> None:
        module = example("closed_connection")

        def scenario(pool_class, drop_after, reply_after):  # type: ignore[no-untyped-def]
            async def run() -> None:
                pool = pool_class()
                held = list(pool._free)

                async def user() -> None:
                    conn = await pool.acquire()
                    await asyncio.sleep(reply_after)
                    pool.release(conn)

                async def second_user() -> None:
                    conn = await pool.acquire()
                    pool.release(conn)

                async def peer() -> None:
                    await asyncio.sleep(drop_after)
                    held[0].closed = True

                await asyncio.gather(user(), peer(), second_user())

            return run

        self.assertTrue(run_on_stock_loop(scenario(module.Pool, drop_after=0.1, reply_after=0.2)))
        self.assertEqual(run_on_stock_loop(scenario(module.Pool, drop_after=0.2, reply_after=0.1)), [])
        self.assertEqual(run_on_stock_loop(scenario(module.FixedPool, drop_after=0.1, reply_after=0.2)), [])


if __name__ == "__main__":
    unittest.main()
