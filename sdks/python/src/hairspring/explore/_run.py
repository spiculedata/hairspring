"""One run of one scenario on a fresh deterministic loop, and what came out of it."""

from __future__ import annotations

import asyncio
import inspect
import signal
import sys
import threading
from collections.abc import Callable, Coroutine, Sequence
from dataclasses import dataclass
from typing import Any, Literal

from ._chooser import ScriptedChooser, SeededChooser
from ._errors import CapReached, ExploreError, LoopIdle, begin_refusal_log, end_refusal_log
from ._guard import pinned
from ._loop import DEFAULT_MAX_STEPS, DEFAULT_MAX_VIRTUAL_SECONDS, START_TIME, DeterministicLoop
from ._props import PropertyRecorder, recording
from ._wall import run_limited

Scenario = Callable[[], Coroutine[Any, Any, Any]]
Outcome = Literal["pass", "violation", "inconclusive", "error"]
MAX_DRAIN_STEPS = 10_000
DEFAULT_MAX_WALL_SECONDS = 10.0


@dataclass(frozen=True)
class CancelSpec:
    """Cancel the task named `task` at its `point`-th suspension point (0 means before it first runs). `point` is
    None for a counting run that cancels nothing."""

    task: str
    point: int | None = None


@dataclass(frozen=True)
class Failure:
    kind: str  # exception, property, deadlock, task-exception or callback-exception
    key: str  # what must match for a shrunk run to count as the same failure
    message: str


@dataclass(frozen=True)
class Limits:
    max_steps: int = DEFAULT_MAX_STEPS
    max_virtual_seconds: float = DEFAULT_MAX_VIRTUAL_SECONDS
    order: str = "stock"
    max_wall_seconds: float = DEFAULT_MAX_WALL_SECONDS


@dataclass(frozen=True)
class RunResult:
    outcome: Outcome
    seed: int
    choices: tuple[int, ...]
    trace: tuple[str, ...]
    steps: int
    virtual_seconds: float
    cancel: CancelSpec | None = None
    cancel_fired: bool = False
    suspensions: int = 0
    cancel_delivery: str = ""
    target_found: bool = False
    failure: Failure | None = None
    detail: str = ""


def _exception_failure(exc: BaseException) -> Failure:
    text = f"{type(exc).__name__}: {exc}"
    if isinstance(exc, BaseExceptionGroup):
        text += " " + repr([f"{type(e).__name__}: {e}" for e in exc.exceptions])
    return Failure("exception", f"exception:{type(exc).__name__}", text)


def _deadlock(loop: DeterministicLoop) -> Failure:
    waiting = sorted(t.get_name() for t in loop.pending_tasks())
    return Failure("deadlock", "deadlock", f"nothing runnable and no timers; tasks still waiting: {', '.join(waiting)}")


async def _wait_all(waiting: list[asyncio.Task[Any]]) -> None:
    await asyncio.gather(*waiting, return_exceptions=True)


def _drain(loop: DeterministicLoop) -> None:
    """Cancel what the scenario left running, as `asyncio.run` does, and let the cancellations finish. Bounded: a
    task that will not stop is left behind rather than hanging the run."""
    loop.draining = True  # no cancel is injected from here on
    leftovers = loop.pending_tasks()
    for task in leftovers:
        task.cancel()
    loop.allow_steps(MAX_DRAIN_STEPS)
    try:
        if leftovers:
            loop.run_until_complete(_wait_all(leftovers))
        loop.run_until_complete(loop.shutdown_asyncgens())  # as asyncio.run does
    except (LoopIdle, CapReached):
        pass


def _task_failures(loop: DeterministicLoop) -> list[Failure]:
    found = []
    for task in loop.tasks:
        if not task.done() or task.cancelled():
            continue
        unretrieved = bool(getattr(task, "_log_traceback", False))
        exc = task.exception()
        if exc is not None and unretrieved:
            found.append(
                Failure(
                    "task-exception",
                    f"task-exception:{type(exc).__name__}",
                    f"task {task.get_name()} raised {type(exc).__name__}: {exc} and nobody awaited it",
                )
            )
    for name, text in loop.dropped_failures:
        kind = text.split(":")[0]
        found.append(
            Failure("task-exception", f"task-exception:{kind}", f"task {name} raised {text} and nobody awaited it")
        )
    return found


def _close_unstarted(loop: DeterministicLoop) -> None:
    """A run that stops early (a cap, a replay mismatch) leaves coroutines that never started; close them so Python
    does not warn that they were never awaited. Coroutines that did start are left alone."""
    for task in loop.tasks:
        coroutine = task.get_coro()
        if inspect.iscoroutine(coroutine) and inspect.getcoroutinestate(coroutine) == inspect.CORO_CREATED:
            coroutine.close()


def _first_failure(loop: DeterministicLoop, violations: Sequence[tuple[str, str]]) -> Failure | None:
    if violations:
        id_, text = violations[0]
        return Failure("property", f"property:{id_}", text)
    if loop.callback_errors:
        return Failure("callback-exception", "callback-exception", loop.callback_errors[0])
    task_failures = _task_failures(loop)
    return task_failures[0] if task_failures else None


def run_once(
    scenario: Scenario,
    *,
    seed: int,
    chooser: SeededChooser | ScriptedChooser | None = None,
    limits: Limits = Limits(),
    cancel: CancelSpec | None = None,
) -> RunResult:
    if chooser is None:
        chooser = SeededChooser(seed)
    loop = DeterministicLoop(
        chooser,
        order=limits.order,
        max_steps=limits.max_steps,
        max_virtual_seconds=limits.max_virtual_seconds,
        cancel_task=cancel.task if cancel else None,
        cancel_point=cancel.point if cancel else None,
    )
    hooks = sys.get_asyncgen_hooks()
    refusals = begin_refusal_log()
    props = PropertyRecorder()
    failure: Failure | None = None
    outcome: Outcome = "pass"
    detail = ""
    handlers = python_signal_handlers()
    try:
        with pinned(loop.time, seed), recording(props):
            driven, fired = run_limited(
                limits.max_wall_seconds,
                lambda: _drive(loop, scenario, props.violations, handlers),
                on_fire=props.freeze,
            )
        if fired or driven is None:
            outcome, failure, detail = (
                "inconclusive",
                None,
                f"wall-clock limit of {limits.max_wall_seconds:g} s reached",
            )
        else:
            outcome, failure, detail = driven
    finally:
        end_refusal_log(refusals)
        _close_unstarted(loop)
        _leave_loop(loop, hooks)
    if refusals:
        outcome, failure, detail = "error", None, refusals[0]
    elif loop.second_cancel and outcome == "violation":
        # The program cancelled the task again after the injected cancel: a stock loop needs a second canceller to get
        # here, so this is not reported. A missed bug is acceptable; a false alarm is not.
        outcome, failure, detail = (
            "pass",
            None,
            "not explored: the program cancelled the task again after the injected cancel",
        )
    elif props.violations and outcome != "error" and not loop.second_cancel:
        id_, text = props.violations[0]
        outcome, failure, detail = "violation", Failure("property", f"property:{id_}", text), ""
    return RunResult(
        outcome=outcome,
        seed=seed,
        choices=tuple(chooser.choices),
        trace=tuple(loop.trace),
        steps=loop.steps,
        virtual_seconds=round(loop.time() - START_TIME, 6),
        cancel=cancel,
        cancel_fired=loop.cancel_fired,
        suspensions=loop.suspensions,
        cancel_delivery=loop.cancel_delivery,
        target_found=loop.target_found,
        failure=failure,
        detail=detail,
    )


def _leave_loop(loop: DeterministicLoop, hooks: Any) -> None:
    """Close the loop. A wall-clock alarm can interrupt the loop's own set-up or tear-down, which leaves it marked as
    running, as the thread's running loop, and with its async generator hooks installed; undo all three."""
    if asyncio._get_running_loop() is loop:
        asyncio._set_running_loop(None)
    if loop.is_running():
        loop._thread_id = None  # type: ignore[attr-defined]
    sys.set_asyncgen_hooks(*hooks)
    loop.close()


def python_signal_handlers() -> str:
    """Names of signals with a Python handler installed before the run: one of them could wake the loop."""
    names = []
    for number in signal.valid_signals():
        try:
            handler = signal.getsignal(number)
        except (ValueError, OSError):
            continue
        if callable(handler) and handler is not signal.default_int_handler:
            names.append(signal.Signals(number).name)
    return ", ".join(names)


def _outside_waker(handlers: str) -> str:
    others = [t.name for t in threading.enumerate() if t is not threading.main_thread() and t.is_alive()]
    parts = []
    if others:
        parts.append(f"another thread is running ({', '.join(others)})")
    if handlers:
        parts.append(f"a Python signal handler is installed ({handlers})")
    return " and ".join(parts)


def _drive(
    loop: DeterministicLoop, scenario: Scenario, violations: Sequence[tuple[str, str]], handlers: str = ""
) -> tuple[Outcome, Failure | None, str]:
    if asyncio._get_running_loop() is not None:
        return "error", None, "run_once cannot be called from inside a running event loop"
    coroutine = scenario()
    if not inspect.iscoroutine(coroutine):
        return "error", None, "the scenario must be an async function taking no arguments"
    main = loop.create_task(coroutine, name="main")
    try:
        loop.run_until_complete(main)
    except LoopIdle:
        waker = _outside_waker(handlers)
        if waker:
            return (
                "inconclusive",
                None,
                f"nothing runnable and no timers, but {waker}; that could end the wait, so this is not called a deadlock",
            )
        return "violation", _deadlock(loop), ""
    except CapReached as cap:
        return "inconclusive", None, str(cap)
    except asyncio.CancelledError:
        return (
            "error",
            None,
            "the scenario ended cancelled: catch the cancellation of the task you cancel (for example gather with return_exceptions=True)",
        )
    except ExploreError:
        raise  # the exploration itself failed (for example a replay mismatch), not the program
    except SystemExit as exit_:
        return (
            "error",
            None,
            f"the scenario called exit (SystemExit({exit_.code!r})): that ends the program, it is not a pass",
        )
    except KeyboardInterrupt:
        raise
    except BaseException as exc:  # the program's own failure is the finding
        return "violation", _exception_failure(exc), ""
    _drain(loop)
    failure = _first_failure(loop, violations)
    return ("violation", failure, "") if failure else ("pass", None, "")
