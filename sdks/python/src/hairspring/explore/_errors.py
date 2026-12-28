"""Errors and the refusal log shared by the loop and the environment guard."""

from __future__ import annotations

import threading


class RefusedError(RuntimeError):
    """The program asked for something the deterministic loop cannot control (a socket, a thread, a subprocess, a
    signal, real sleeping, real randomness). It is refused, never allowed silently."""


class ExploreError(Exception):
    """A problem with the exploration itself, not a finding about the program (exit status 2)."""


class ReplayMismatch(ExploreError):
    """A replay did not follow the recorded run."""


class CapReached(Exception):
    """A step or virtual-time cap stopped a run: the run is inconclusive, never a pass."""


class LoopIdle(Exception):
    """Nothing is runnable and no timer is pending."""


_lock = threading.Lock()
_active: list[list[str]] = []


def begin_refusal_log() -> list[str]:
    """Start collecting refusals for one run. The list is shared by reference, so a refusal the program swallows
    (`except Exception`) is still seen by the runner."""
    log: list[str] = []
    with _lock:
        _active.append(log)
    return log


def end_refusal_log(log: list[str]) -> None:
    with _lock:
        _active.remove(log)


def refuse(what: str) -> RefusedError:
    """Record a refusal in every active log and return the error to raise."""
    message = f"refused: {what} is not deterministic under the explorer's event loop"
    with _lock:
        for log in _active:
            log.append(message)
    return RefusedError(message)
