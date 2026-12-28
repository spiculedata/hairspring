"""(a) A wake-up lost when the releasing task is cancelled.

`Gate` is a one-holder lock written by hand. Its `release` first lets other tasks run (`await asyncio.sleep(0)`) and
only then wakes the next waiter. If the releasing task is cancelled at that await, the wake-up never happens and the
waiter waits for ever.

    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/lost_wakeup.py:buggy --cancel holder     # finds it
    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/lost_wakeup.py:fixed --cancel holder     # quiet
"""

from __future__ import annotations

import asyncio
from collections import deque


class Gate:
    def __init__(self) -> None:
        self._held = False
        self._waiters: deque[asyncio.Future[None]] = deque()

    async def acquire(self) -> None:
        if not self._held:
            self._held = True
            return
        waiter = asyncio.get_running_loop().create_future()
        self._waiters.append(waiter)
        await waiter  # ownership is handed over by release()

    def _hand_over(self) -> None:
        while self._waiters:
            waiter = self._waiters.popleft()
            if not waiter.done():
                waiter.set_result(None)  # the gate stays held: it now belongs to the waiter
                return
        self._held = False

    async def release(self) -> None:
        await asyncio.sleep(0)  # let others run first
        self._hand_over()  # BUG: skipped if the caller is cancelled at the line above


class FixedGate(Gate):
    async def release(self) -> None:
        self._hand_over()  # wake first, then be polite
        await asyncio.sleep(0)


async def _scenario(gate: Gate) -> None:
    async def holder() -> None:
        await gate.acquire()
        try:
            await asyncio.sleep(1)
        finally:
            await gate.release()

    async def waiter() -> None:
        await gate.acquire()
        await gate.release()

    first = asyncio.create_task(holder(), name="holder")
    await asyncio.sleep(0.1)
    second = asyncio.create_task(waiter(), name="waiter")
    await asyncio.gather(first, second, return_exceptions=True)


async def buggy() -> None:
    await _scenario(Gate())


async def fixed() -> None:
    await _scenario(FixedGate())
