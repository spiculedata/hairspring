"""(c) A cancelled call that poisons its cache key.

`Cache.get` records "a load for this key is in flight" and removes the record only when the load finishes. If the
caller that started the load is cancelled, the record stays: later callers wait on a load that no longer exists.

    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/cache_poison.py:buggy --cancel first     # finds it
    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/cache_poison.py:fixed --cancel first     # quiet
"""

from __future__ import annotations

import asyncio

import hairspring as hs


class Cache:
    def __init__(self) -> None:
        self._inflight: dict[str, asyncio.Future[str]] = {}
        self.loads = 0

    async def _load(self, key: str) -> str:
        self.loads += 1
        await asyncio.sleep(1)
        return key.upper()

    async def get(self, key: str) -> str:
        pending = self._inflight.get(key)
        if pending is not None:
            return await asyncio.shield(pending)  # a cancelled waiter must not cancel the shared future
        pending = asyncio.get_running_loop().create_future()
        self._inflight[key] = pending
        value = await self._load(key)  # BUG: a cancellation here leaves `pending` registered and unresolved
        pending.set_result(value)
        del self._inflight[key]
        return value


class _Abandoned(Exception):
    """The caller doing the load went away; try again."""


class FixedCache(Cache):
    async def get(self, key: str) -> str:
        while True:
            pending = self._inflight.get(key)
            if pending is None:
                break
            try:
                return await asyncio.shield(pending)  # a cancelled waiter must not cancel the shared future
            except _Abandoned:
                continue
        pending = asyncio.get_running_loop().create_future()
        self._inflight[key] = pending
        try:
            value = await self._load(key)
        except BaseException:
            del self._inflight[key]
            pending.set_exception(_Abandoned())
            pending.exception()  # nobody may be waiting; mark it retrieved
            raise
        pending.set_result(value)
        del self._inflight[key]
        return value


async def _scenario(cache: Cache) -> None:
    results: list[str] = []

    async def second() -> None:
        results.append(await cache.get("k"))

    first = asyncio.create_task(cache.get("k"), name="first")
    await asyncio.sleep(0.25)
    follower = asyncio.create_task(second(), name="second")
    await asyncio.gather(first, follower, return_exceptions=True)
    hs.always(
        results == ["K"] or follower.cancelled(),
        "cache.second_gets_value",
        "the second caller got the value",
        len(results),
    )


async def buggy() -> None:
    await _scenario(Cache())


async def fixed() -> None:
    await _scenario(FixedCache())
