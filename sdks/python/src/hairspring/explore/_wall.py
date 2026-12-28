"""A real-time limit for one run, so a task that spins without awaiting ends as inconclusive instead of hanging.

It uses `SIGALRM` through `signal.setitimer`, which the standard library offers on Linux and macOS, only in the main
thread. The handler raises `WallClockExceeded`, a `KeyboardInterrupt`, so a program's `except Exception` cannot swallow
it and asyncio's task and handle code re-raise it. Where the alarm cannot be used (another thread, no `setitimer`, a
limit of 0 or less) there is no limit.

The alarm is armed only inside `run_limited`, in the same frame that catches it, so it can never fire in the code that
sets up or restores the patches around a run. A program that catches the exception and carries on is still reported:
`fired` says the limit was reached whatever the program did next. The previous handler and timer are restored."""

from __future__ import annotations

import signal
import threading
import time
from collections.abc import Callable
from types import FrameType
from typing import Any, TypeVar

T = TypeVar("T")
_set_handler = signal.signal  # saved at import: the run replaces `signal.signal` with a refusal
_set_timer = signal.setitimer
_now = time.monotonic  # saved at import: the run replaces the `time` functions
_pause = time.sleep
NEAR_DEADLINE = 0.05  # a run that ended this close to its limit may have an alarm still on its way
LATE_ALARM_WAIT = 0.005


class WallClockExceeded(KeyboardInterrupt):
    """The run used more real time than allowed."""


class _Alarm:
    armed = False
    fired = False


def _usable(seconds: float) -> bool:
    return seconds > 0 and hasattr(signal, "setitimer") and threading.current_thread() is threading.main_thread()


def run_limited(
    seconds: float, body: Callable[[], T], on_fire: Callable[[], None] | None = None
) -> tuple[T | None, bool]:
    """Call `body` with a real-time limit. Returns `(value, fired)`: `fired` is True when the limit was reached (and
    `value` is then None unless the program swallowed the exception, in which case it should be ignored)."""
    if not _usable(seconds):
        return body(), False
    alarm = _Alarm()

    def on_alarm(_signum: int, _frame: FrameType | None) -> None:
        if alarm.armed:
            alarm.armed = False
            alarm.fired = True
            if on_fire is not None:
                on_fire()
            raise WallClockExceeded()

    previous_handler = _set_handler(signal.SIGALRM, on_alarm)
    previous_timer = _set_timer(signal.ITIMER_REAL, 0)
    value: T | None = None
    started = _now()
    try:
        try:
            try:
                alarm.armed = True
                _set_timer(signal.ITIMER_REAL, seconds)
                value = body()
            finally:
                alarm.armed = False  # an alarm that fires in this window raises into the except below, once
        except WallClockExceeded:
            value = None
    finally:
        near = _now() - started >= seconds - NEAR_DEADLINE
        _restore(previous_handler, previous_timer, near)  # also when the body raised something else
    return value, alarm.fired


def _flush() -> None:
    """Run any Python-level signal handler that is waiting (they run between bytecodes, not inside C calls)."""


def _back_to_default() -> None:
    """Put the default `SIGALRM` action back without a window in which a late alarm could end the process: with the
    signal blocked, consume one that is already pending (it was sent before the timer was cleared), then reset."""
    blocked = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGALRM})
    try:
        if signal.SIGALRM in signal.sigpending():
            signal.sigwait({signal.SIGALRM})
        _set_handler(signal.SIGALRM, signal.SIG_DFL)
    finally:
        signal.pthread_sigmask(signal.SIG_SETMASK, blocked)


def _restore(previous_handler: Any, previous_timer: tuple[float, float], near_deadline: bool) -> None:
    _set_timer(signal.ITIMER_REAL, 0)
    if near_deadline:
        _pause(LATE_ALARM_WAIT)  # an expiry that raced with clearing the timer is delivered in this time
    _flush()
    _flush()
    if previous_handler == signal.SIG_DFL:
        _back_to_default()
    else:
        _set_handler(signal.SIGALRM, previous_handler)
    _set_timer(signal.ITIMER_REAL, *previous_timer)
