"""A way for a scenario to model something outside the loop: a network reply, a disk write, a message from another
service. Its completion time is unknown, so the seed chooses it."""

from __future__ import annotations

import asyncio
from typing import Any

from ._loop import DeterministicLoop


class _Completion:
    def __init__(self, name: str, future: asyncio.Future[Any], result: Any) -> None:
        self.__qualname__ = f"external {name}"
        self._future = future
        self._result = result

    def __call__(self) -> None:
        if not self._future.done():
            self._future.set_result(self._result)


async def external(name: str, result: Any = None) -> Any:
    """Wait for an outside event called `name`, and return `result` when it completes.

    The event completes after a delay the run's seed chooses (0, 0.01, 0.1 or 1 virtual second), so two events started
    together can complete in either order. This is the way to model I/O: use it where the real program would wait for a
    socket, a file or another process, and keep the rest of the scenario to code you control."""
    loop = asyncio.get_running_loop()
    if not isinstance(loop, DeterministicLoop):
        raise RuntimeError("hairspring.explore.external() only works inside a run of hairspring.explore")
    future = loop.create_future()
    loop.call_later(loop.external_delay(), _Completion(name, future, result))
    return await future
