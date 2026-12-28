"""(d) A finishing worker removes a map entry that is no longer its own.

A registry keeps one worker per key. `restart` replaces the entry with a new worker while the old one may be
finishing; the old worker's clean-up deletes whatever is stored under its key, which by then is the new worker.

    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/map_entry.py:buggy --seeds 50     # finds it
    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/map_entry.py:fixed --seeds 50     # quiet
"""

from __future__ import annotations

import asyncio

import hairspring as hs


class Registry:
    def __init__(self) -> None:
        self.workers: dict[str, asyncio.Task[None]] = {}

    def start(self, key: str) -> None:
        self.workers[key] = asyncio.create_task(self._work(key), name=f"worker-{key}")

    async def _work(self, key: str) -> None:
        try:
            await asyncio.sleep(1)
        finally:
            self._forget(key)

    def _forget(self, key: str) -> None:
        del self.workers[key]  # BUG: may be a newer worker's entry


class FixedRegistry(Registry):
    def start(self, key: str) -> None:
        task = asyncio.create_task(self._work(key), name=f"worker-{key}")
        self.workers[key] = task

    async def _work(self, key: str) -> None:
        me = asyncio.current_task()
        try:
            await asyncio.sleep(1)
        finally:
            if self.workers.get(key) is me:
                del self.workers[key]


async def _scenario(registry: Registry) -> None:
    registry.start("a")
    await asyncio.sleep(1)  # the first worker finishes at this same instant
    registry.start("a")  # restart: the new worker replaces the entry
    await asyncio.sleep(0.5)
    hs.always("a" in registry.workers, "registry.restarted_worker_is_tracked", "the restarted worker is in the map")
    await asyncio.sleep(1)


async def buggy() -> None:
    await _scenario(Registry())


async def fixed() -> None:
    await _scenario(FixedRegistry())
