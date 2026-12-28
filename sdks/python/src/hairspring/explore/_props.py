"""Collects failed properties from the SDK's `always` calls while a scenario runs.

`hairspring.always(...)` and its relatives call `hairspring._runtime.record`. During a run that attribute is swapped
for a recorder, so a scenario uses the ordinary SDK and the explorer sees every evaluation. Nothing is written to the
guest event stream."""

from __future__ import annotations

import contextlib
import sys
from collections.abc import Iterator, Sequence
from typing import Any

import hairspring as _sdk
from hairspring._kinds import Kind

_FAILS_WHEN_FALSE = (Kind.ALWAYS, Kind.ALWAYS_OR_UNREACHABLE)


class PropertyRecorder:
    def __init__(self) -> None:
        self.violations: list[tuple[str, str]] = []
        self.frozen = False

    def freeze(self) -> None:
        """Stop recording: used when the wall-clock limit fires, so that a program's own clean-up cannot add findings."""
        self.frozen = True

    def record(self, kind: Kind, ok: bool, id_: str, msg: str, vals: Sequence[int], depth: int = 1) -> None:
        if self.frozen or (kind in _FAILS_WHEN_FALSE and ok):
            return
        if kind in _FAILS_WHEN_FALSE or kind is Kind.UNREACHABLE:
            label = "unreachable point reached" if kind is Kind.UNREACHABLE else "always failed"
            where = _caller(depth)
            values = f" values={list(vals)}" if vals else ""
            text = f"{label}: {id_}" + (f" ({msg})" if msg else "") + values + (f" at {where}" if where else "")
            self.violations.append((id_, text))

    def declare(self, *_args: Any, **_kwargs: Any) -> None:
        return None

    def work(self, *_args: Any, **_kwargs: Any) -> None:
        return None

    def thread(self, label: str, index: int) -> bool:
        return True

    def report(self, *_args: Any, **_kwargs: Any) -> bool:
        return False

    def set_status(self, *_args: Any, **_kwargs: Any) -> None:
        return None


def _caller(depth: int) -> str:
    try:
        frame = sys._getframe(depth + 1)
    except ValueError:
        return ""
    return f"{frame.f_code.co_filename}:{frame.f_lineno}"


@contextlib.contextmanager
def recording(recorder: PropertyRecorder) -> Iterator[PropertyRecorder]:
    original = _sdk._runtime
    _sdk._runtime = recorder  # type: ignore[assignment]
    try:
        yield recorder
    finally:
        _sdk._runtime = original
