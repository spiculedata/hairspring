"""A deterministic asyncio event loop: virtual time, no real sleeping, every choice from a chooser.

The loop is the stock `BaseEventLoop` with three parts replaced, so that the default mode runs exactly the stock
loop's `_run_once` (first-in first-out ready queue, due timers appended to it, only the callbacks that were ready at the
start of an iteration run in it) on each supported Python:

* the clock is virtual, and it moves only when a step takes (virtual) time or when the loop would otherwise sleep;
* the selector never blocks: a wait for the next timer becomes a jump of the clock to that timer's deadline, and a wait
  with no timer is a deadlock;
* each callback is wrapped so that the run can add a seeded duration after it and, in a cancellation search, deliver a
  cancel.

What the seed varies in the default `stock` order is how long each step takes (often zero, sometimes long enough to
cross the next timer) and when an `external` event completes. `order="free"` is an opt-in shuffle of the ready queue:
it explores orders a real loop cannot produce."""

from __future__ import annotations

import asyncio
import contextvars
import heapq
import types
import weakref
from asyncio import base_events, events, tasks
from collections.abc import Callable, Coroutine, Hashable
from typing import Any

from ._chooser import ScriptedChooser, SeededChooser
from ._errors import CapReached, LoopIdle, refuse

Chooser = SeededChooser | ScriptedChooser

START_TIME = 1000.0
DEFAULT_MAX_STEPS = 100_000
DEFAULT_MAX_VIRTUAL_SECONDS = 3600.0
ORDERS = ("stock", "free")
STEP_DELAYS: tuple[float | None, ...] = (0.0, 0.001, 0.1, None)  # None: until the next timer, if it is within the bound
MAX_STEP_SECONDS = 1.0  # the longest one step may last, so a long timeout is never crossed by the step delay
EXTERNAL_DELAYS = (0.0, 0.01, 0.1, 1.0)

_REFUSED_METHODS = (
    "call_soon_threadsafe", "run_in_executor", "set_default_executor", "getaddrinfo", "getnameinfo",
    "create_connection", "create_server", "sendfile", "start_tls", "create_unix_connection", "create_unix_server",
    "connect_accepted_socket", "create_datagram_endpoint", "connect_read_pipe", "connect_write_pipe",
    "subprocess_shell", "subprocess_exec", "add_reader", "remove_reader", "add_writer", "remove_writer",
    "sock_recv", "sock_recv_into", "sock_recvfrom", "sock_recvfrom_into", "sock_sendall", "sock_sendto",
    "sock_connect", "sock_accept", "sock_sendfile", "add_signal_handler", "remove_signal_handler",
    "set_task_factory", "set_exception_handler",
)  # fmt: skip


def _refusing(name: str) -> Callable[..., Any]:
    def method(self: Any, *args: Any, **kwargs: Any) -> Any:
        raise refuse(f"loop.{name}()")

    method.__name__ = name
    return method


class _Task(tasks.Task):  # type: ignore[type-arg]
    """A task with a sequential hash and a record of cancels the program makes after the search injected one.

    A set of tasks (a `TaskGroup` keeps one) iterates in hash order, which for the stock task is memory-address order.
    Any order is something the stock loop can produce, so the explorer picks one that does not depend on addresses:
    creation order."""

    def __init__(self, coro: Any, *, loop: DeterministicLoop, **kwargs: Any) -> None:
        self._order = loop._task_count
        super().__init__(coro, loop=loop, **kwargs)

    def __hash__(self) -> int:
        return self._order

    def cancel(self, msg: Any = None) -> bool:
        loop = self.get_loop()
        if isinstance(loop, DeterministicLoop):
            loop.note_cancel(self)
        return super().cancel(msg)


class _Step:
    """Mixed into the handle classes: the loop is told before and after every callback it runs."""

    __slots__ = ()

    def _run(self) -> None:
        loop = self._loop  # type: ignore[attr-defined]
        loop._begin_step(self)
        try:
            super()._run()  # type: ignore[misc]
            loop._end_step(self)
        finally:
            self = None  # type: ignore[assignment]  # a frame kept by an exception must not keep the handle's task alive


class SoonHandle(_Step, events.Handle):
    __slots__ = ("lane", "owner", "tag")


class TimerHandle(_Step, events.TimerHandle):
    __slots__ = ("lane", "owner", "tag")


class _NeverBlockingSelector:
    """What the stock `_run_once` calls to wait. Waiting is a jump of the virtual clock."""

    def __init__(self, loop: DeterministicLoop) -> None:
        self._loop = loop

    def select(self, timeout: float | None) -> list[Any]:
        if timeout is None:
            raise LoopIdle()
        if timeout > 0:
            self._loop._jump_to(self._loop._scheduled[0]._when)
        return []

    def close(self) -> None:
        return None


class DeterministicLoop(base_events.BaseEventLoop):
    def __init__(
        self,
        chooser: Chooser,
        *,
        order: str = "stock",
        max_steps: int = DEFAULT_MAX_STEPS,
        max_virtual_seconds: float = DEFAULT_MAX_VIRTUAL_SECONDS,
        cancel_task: str | None = None,
        cancel_point: int | None = None,
    ) -> None:
        super().__init__()
        self._debug = False
        if order not in ORDERS:
            self.close()
            raise ValueError(f"order must be one of {ORDERS}, not {order!r}")
        self._selector = _NeverBlockingSelector(self)
        self._chooser = chooser
        self._order = order
        self._max_steps = max_steps
        self._deadline = START_TIME + max_virtual_seconds
        self._now = START_TIME
        self._task_count = 0
        self.steps = 0
        self.trace: list[str] = []
        self._task_refs: list[weakref.ref[asyncio.Task[Any]]] = []
        self.dropped_failures: list[tuple[str, str]] = []  # (task name, text) of failed tasks freed unretrieved
        self.draining = False
        self.injecting = False
        self.second_cancel = False
        self.cancel_skipped = False
        self.callback_errors: list[str] = []
        self._cancel_task = cancel_task
        self._cancel_point = cancel_point
        self._target_ref: weakref.ref[asyncio.Task[Any]] | None = None  # weak: a finished target must not be kept alive
        self._target_seen = False
        self.suspensions = 0
        self.cancel_fired = False
        self.cancel_delivery = ""

    # ---- time and scheduling ----------------------------------------------------------------------------------

    def time(self) -> float:
        return self._now

    def _process_events(self, event_list: list[Any]) -> None:
        return None

    def _jump_to(self, when: float) -> None:
        if when > self._deadline:
            raise CapReached(f"virtual time cap of {self._deadline - START_TIME:g} s reached")
        self._now = max(self._now, when)

    def _lane(self, handle: asyncio.Handle) -> Hashable:
        """Only the opt-in `free` order uses lanes: what one source schedules with `call_soon` keeps its order."""
        owner = getattr(handle._callback, "__self__", None)
        if isinstance(owner, asyncio.Task):
            return owner
        return ("source", tasks.current_task(self) if self.is_running() else None)

    @staticmethod
    def _task_owner(callback: Callable[..., Any]) -> asyncio.Task[Any] | None:
        is_method = isinstance(callback, (types.MethodType, types.BuiltinMethodType))
        if is_method and getattr(callback, "__name__", "") != "task_wakeup":
            return None  # `call_soon(task.cancel)` and the like are calls on a task, not one of its steps
        owner = getattr(callback, "__self__", None)
        return owner if isinstance(owner, asyncio.Task) else None

    def call_soon(
        self, callback: Callable[..., Any], *args: Any, context: contextvars.Context | None = None
    ) -> asyncio.Handle:
        self._check_closed()
        handle = SoonHandle(callback, args, self, context)
        handle.owner = self._task_owner(callback)
        handle.tag = ""
        handle.lane = self._lane(handle) if self._order == "free" else None
        self._ready.append(handle)
        return handle

    def call_at(
        self, when: float, callback: Callable[..., Any], *args: Any, context: contextvars.Context | None = None
    ) -> asyncio.TimerHandle:
        if when is None:
            raise TypeError("when cannot be None")
        self._check_closed()
        timer = TimerHandle(when, callback, args, self, context)
        timer.owner = None
        timer.tag = ""
        timer.lane = ("timer", id(timer))
        heapq.heappush(self._scheduled, timer)
        timer._scheduled = True
        return timer

    def create_task(
        self,
        coro: Coroutine[Any, Any, Any],
        *,
        name: str | None = None,
        context: contextvars.Context | None = None,
        **kwargs: Any,
    ) -> asyncio.Task[Any]:
        self._check_closed()
        self._task_count += 1
        # asyncio's own default names count across the whole process; a per-loop count keeps traces comparable.
        task = _Task(coro, loop=self, name=name or f"Task-{self._task_count}", context=context, **kwargs)
        self._remember(task)
        return task

    def _remember(self, task: asyncio.Task[Any]) -> None:
        """Keep a weak reference only: a finished task and its result must be freed when the program drops them."""
        self._task_refs.append(weakref.ref(task))
        if len(self._task_refs) % 256 == 0:
            self._task_refs = [ref for ref in self._task_refs if ref() is not None]

    @property
    def tasks(self) -> list[asyncio.Task[Any]]:
        return [task for ref in self._task_refs if (task := ref()) is not None]

    def external_delay(self) -> float:
        """How long an outside event takes to complete, from the seed (see `hairspring.explore.external`)."""
        return EXTERNAL_DELAYS[self._chooser.choose(len(EXTERNAL_DELAYS))]

    def _asyncgen_finalizer_hook(self, agen: Any) -> None:
        self._asyncgens.discard(agen)
        if not self.is_closed():
            self.call_soon(self.create_task, agen.aclose())

    async def shutdown_default_executor(self, timeout: float | None = None) -> None:
        return None

    def allow_steps(self, extra: int) -> None:
        """Raise the step cap to `extra` steps beyond what has run (used for the final clean-up)."""
        self._max_steps = self.steps + extra

    def pending_tasks(self) -> list[asyncio.Task[Any]]:
        return [t for t in self.tasks if not t.done()]

    # ---- one iteration ----------------------------------------------------------------------------------------

    def _run_once(self) -> None:
        if self._order == "free":
            self._run_once_free()
        else:
            super()._run_once()

    def _run_once_free(self) -> None:
        """The opt-in shuffle: any ready callback may run next, except that what one source scheduled with
        `call_soon` keeps its order. Orders a real loop cannot produce are possible here."""
        while self._scheduled and self._scheduled[0]._cancelled:
            heapq.heappop(self._scheduled)
        while self._scheduled and self._scheduled[0]._when <= self._now:
            timer = heapq.heappop(self._scheduled)
            timer._scheduled = False
            self._ready.append(timer)
        live = [h for h in self._ready if not h._cancelled]
        self._ready.clear()
        self._ready.extend(live)
        if not live:
            if not self._scheduled:
                raise LoopIdle()
            self._jump_to(self._scheduled[0]._when)
            return
        first_of_lane: dict[Hashable, Any] = {}
        for handle in live:
            first_of_lane.setdefault(handle.lane, handle)  # type: ignore[attr-defined]
        eligible = list(first_of_lane.values())
        pick = eligible[self._chooser.choose(len(eligible))] if len(eligible) > 1 else eligible[0]
        self._ready.remove(pick)
        pick._run()

    # ---- around every callback --------------------------------------------------------------------------------

    def _label(self, handle: Any) -> str:
        if handle.tag:
            return handle.tag
        callback = handle._callback
        if handle.owner is not None:
            return f"task {handle.owner.get_name()}"
        target = getattr(callback, "func", callback)
        name = getattr(target, "__qualname__", None) or type(target).__name__
        return f"call {name}"

    def _begin_step(self, handle: Any) -> None:
        if self.steps >= self._max_steps:
            raise CapReached(f"step cap of {self._max_steps} reached")
        self.steps += 1
        self.trace.append(f"{self._now - START_TIME:.6f} {self._label(handle)}")

    def _end_step(self, handle: Any) -> None:
        self._after_handle(handle.owner)
        if self._order == "stock":
            self._pass_step_time()

    def _pass_step_time(self) -> None:
        """Virtual time that passes while a callback runs: usually none, sometimes enough to cross the next timer if that is
        due within `MAX_STEP_SECONDS`. A timer never fires early; it fires in the next iteration, after what is already
        queued. No step lasts longer than the bound, so a long timeout (a 600 s deadline) is not crossed by one step."""
        delay = STEP_DELAYS[self._chooser.choose(len(STEP_DELAYS), "delay")]
        if delay is None:
            while self._scheduled and self._scheduled[0]._cancelled:
                heapq.heappop(self._scheduled)
            if self._scheduled and self._scheduled[0]._when - self._now <= MAX_STEP_SECONDS:
                self._jump_to(self._scheduled[0]._when)
        elif delay:
            self._jump_to(self._now + delay)

    # ---- cancellation search ----------------------------------------------------------------------------------

    def _after_handle(self, owner: asyncio.Task[Any] | None) -> None:
        if self._cancel_task is None or owner is None:
            return
        if not self._target_seen:
            found = next((t for t in self.tasks if t.get_name() == self._cancel_task), None)
            if found is not None:
                self._target_seen, self._target_ref = True, weakref.ref(found)
        if owner is not self._target or owner.done() or owner.cancelling() or self.draining:
            return  # a cancel here would be a second canceller, or would hit the shutdown: not explored
        self.suspensions += 1
        if self._cancel_point == self.suspensions and not self.cancel_fired:
            self._deliver_cancel(owner)

    def _deliver_cancel(self, target: asyncio.Task[Any]) -> None:
        """Deliver a cancel the way another task or a timeout could, at a callback boundary: just before the target's
        next step if that step is already queued, otherwise as a callback at the back of the ready queue."""
        self.cancel_fired = True
        queued = next((h for h in self._ready if getattr(h, "owner", None) is target and not h._cancelled), None)
        if queued is not None:
            original = queued._callback

            def cancel_then_step(*args: Any) -> Any:
                self._inject_cancel(target)
                return original(*args)

            queued._callback = cancel_then_step
            queued.tag = f"task {target.get_name()} (cancelled just before this step)"
            self.cancel_delivery = "just before the task's already-queued next step"
            return
        handle = SoonHandle(self._inject_cancel, (target,), self, None)
        handle.owner, handle.lane = None, ("cancel", 0)
        handle.tag = f"cancel {target.get_name()}"
        self._ready.append(handle)
        self.cancel_delivery = "as a callback at the back of the ready queue"

    def _inject_cancel(self, target: asyncio.Task[Any]) -> None:
        if target.done() or target.cancelling() or self.draining:
            self.cancel_skipped = True  # the program cancelled it first: nothing is injected
            self.cancel_delivery = "not injected: the program had already cancelled the task, or it was shutting down"
            return
        self.injecting = True
        try:
            target.cancel()
        finally:
            self.injecting = False

    def note_cancel(self, task: asyncio.Task[Any]) -> None:
        """Called by every `Task.cancel`: a cancel of the target after ours is the program's own second cancel."""
        if self.cancel_fired and task is self._target and not self.injecting:
            self.second_cancel = True

    @property
    def target_found(self) -> bool:
        return self._target_seen

    @property
    def _target(self) -> asyncio.Task[Any] | None:
        return self._target_ref() if self._target_ref is not None else None

    # ---- errors the program's callbacks raised ----------------------------------------------------------------

    def call_exception_handler(self, context: dict[str, Any]) -> None:
        # Only an exception raised inside a callback is a finding here. "Never retrieved" reports come from garbage
        # collection at an arbitrary time; the run checks unretrieved task exceptions itself, at the end.
        exc = context.get("exception")
        if "handle" in context:
            self.callback_errors.append(f"{context.get('message', 'callback error')}: {exc!r}")
        elif str(context.get("message", "")).endswith("exception was never retrieved") and isinstance(
            context.get("future", context.get("task")), asyncio.Task
        ):
            name = context.get(
                "future", context.get("task")
            ).get_name()  # a failed task freed before the run ended: still nobody awaited it
            self.dropped_failures.append((name, f"{type(exc).__name__}: {exc}"))

    def default_exception_handler(self, context: dict[str, Any]) -> None:
        self.call_exception_handler(context)

    def get_exception_handler(self) -> None:
        return None

    def set_debug(self, enabled: bool) -> None:
        if enabled:
            raise refuse("debug mode")


for _name in _REFUSED_METHODS:
    setattr(DeterministicLoop, _name, _refusing(_name))
