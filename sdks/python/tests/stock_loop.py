"""The stock asyncio loop with a virtual clock, for comparing against: the same `_run_once`, but waiting for a timer is a
jump of the clock, and no time passes while callbacks run."""

from __future__ import annotations

import asyncio
import logging
from collections.abc import Callable, Coroutine
from typing import Any

START = 1000.0

logging.getLogger("asyncio").setLevel(logging.CRITICAL)  # a stuck stock loop logs about its pending tasks


class _JumpingSelector:
    def __init__(self, loop: VirtualStockLoop, real: Any) -> None:
        self._loop = loop
        self._real = real

    def select(self, timeout: float | None = None) -> list[Any]:
        if timeout is None:
            raise RuntimeError("idle: nothing ready and no timer")
        if timeout > 0:
            self._loop._now = max(self._loop._now, self._loop._scheduled[0]._when)
        return self._real.select(0)  # type: ignore[no-any-return]

    def __getattr__(self, name: str) -> Any:
        return getattr(self._real, name)


class VirtualStockLoop(asyncio.SelectorEventLoop):
    def __init__(self) -> None:
        super().__init__()
        self._now = START
        self._selector = _JumpingSelector(self, self._selector)

    def time(self) -> float:
        return self._now


def run_on_stock_loop(scenario: Callable[[], Coroutine[Any, Any, Any]]) -> list[str]:
    """Run the scenario on the stock loop. Returns the problems: an exception that left it, or a failed `always`."""
    import hairspring as sdk
    from hairspring.explore._props import PropertyRecorder, recording

    loop = VirtualStockLoop()
    recorder = PropertyRecorder()
    problems: list[str] = []
    try:
        with recording(recorder):
            asyncio.set_event_loop(loop)
            try:
                loop.run_until_complete(scenario())
            except Exception as exc:
                problems.append(f"{type(exc).__name__}: {exc}")
    finally:
        asyncio.set_event_loop(None)
        loop.close()
    del sdk
    return problems + [text for _id, text in recorder.violations]
