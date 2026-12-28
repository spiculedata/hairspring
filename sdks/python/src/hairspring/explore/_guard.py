"""Pins or refuses the other sources of nondeterminism while a scenario runs.

Pinned to the loop's virtual clock: `time.time`, `monotonic` and `perf_counter` (and their `_ns` forms),
`process_time` and `thread_time` (virtual seconds since the run began), `clock_gettime`, and the no-argument forms of
`gmtime`, `localtime`, `ctime`, `asctime` and `strftime`. `time.monotonic()` equals `loop.time()`, as on the stock
loop. Pinned to the run's seed: `random`'s module-level generator (also `random.seed()` with no argument), every `random.Random()` made without a seed, and
`uuid.uuid4`. Garbage collection is switched off for the run so that finalisers run when a reference count drops, not
at a moment that depends on allocation.

Refused (the call raises `RefusedError` and the run is reported as an error, even if the program catches it):
`time.sleep`, `os.urandom`, `os.getrandom` and `random.SystemRandom`, `uuid.uuid1`, threads (`threading` and
`_thread`), thread and process pool executors, `asyncio.wrap_future`, `multiprocessing` and `subprocess` processes,
`os.fork`, `os.system`, `os.posix_spawn` and the `os.spawn*` family, new sockets and name lookups, `signal.signal`, and
temporary file names (`tempfile`).

Not covered: a name bound before the run starts (`from time import monotonic` at import time keeps the real clock),
`datetime.datetime.now()` and `date.today()` (they read the system clock inside C code), the time zone, C extensions
that read the clock or the system's randomness themselves, third-party code, and `PYTHONHASHSEED`, which is fixed only
when the interpreter starts (the runner restarts itself with it set to 0; a library caller must do the same)."""

from __future__ import annotations

import _thread
import asyncio
import asyncio.futures
import concurrent.futures.process
import concurrent.futures.thread
import contextlib
import gc
import multiprocessing.process
import os
import random
import signal
import socket
import subprocess
import tempfile
import threading
import time
import uuid
from collections.abc import Callable, Iterator
from typing import Any

from ._errors import refuse
from ._loop import START_TIME

WALL_CLOCK_EPOCH = 1_700_000_000.0
_NS = 1_000_000_000
_UUID_SALT = 0x5EED_0001
_RANDOM_SALT = 0x5EED_0002
_INSTANCE_SALT = 0x5EED_0003
_MONOTONIC_CLOCKS = ("CLOCK_MONOTONIC", "CLOCK_MONOTONIC_RAW", "CLOCK_BOOTTIME", "CLOCK_UPTIME", "CLOCK_UPTIME_RAW")
_CPU_CLOCKS = ("CLOCK_PROCESS_CPUTIME_ID", "CLOCK_THREAD_CPUTIME_ID")
_REFUSED_OS = (
    "fork",
    "forkpty",
    "system",
    "getrandom",
    "posix_spawn",
    "posix_spawnp",
    "spawnv",
    "spawnve",
    "spawnvp",
    "spawnvpe",
)


def _refusing(what: str) -> Callable[..., Any]:
    def refused(*_args: Any, **_kwargs: Any) -> Any:
        raise refuse(what)

    return refused


class _Patches:
    def __init__(self) -> None:
        self.saved: list[tuple[Any, str, Any]] = []

    def set(self, owner: Any, name: str, value: Any) -> None:
        if hasattr(owner, name):
            self.saved.append((owner, name, getattr(owner, name)))
            setattr(owner, name, value)

    def refuse(self, owner: Any, name: str, what: str) -> None:
        self.set(owner, name, _refusing(what))

    def undo(self) -> None:
        for owner, name, original in reversed(self.saved):
            setattr(owner, name, original)


def _clock_ids(names: tuple[str, ...]) -> set[int]:
    return {getattr(time, name) for name in names if hasattr(time, name)}


def _pin_clocks(patches: _Patches, loop_time: Callable[[], float]) -> None:
    real = {name: getattr(time, name) for name in ("gmtime", "localtime", "ctime", "asctime", "strftime")}
    monotonic_ids, cpu_ids = _clock_ids(_MONOTONIC_CLOCKS), _clock_ids(_CPU_CLOCKS)

    def since_start() -> float:
        return loop_time() - START_TIME

    def wall() -> float:
        return WALL_CLOCK_EPOCH + since_start()

    def ns(source: Callable[[], float]) -> Callable[[], int]:
        return lambda: int(source() * _NS)

    for name, source in (
        ("time", wall),
        ("monotonic", loop_time),
        ("perf_counter", loop_time),
        ("process_time", since_start),
        ("thread_time", since_start),
    ):
        patches.set(time, name, source)
        patches.set(time, name + "_ns", ns(source))

    def clock_gettime(clock_id: int) -> float:
        if clock_id == time.CLOCK_REALTIME:
            return wall()
        if clock_id in monotonic_ids:
            return loop_time()
        if clock_id in cpu_ids:
            return since_start()
        raise refuse(f"time.clock_gettime({clock_id})")

    patches.set(time, "clock_gettime", clock_gettime)
    patches.set(time, "clock_gettime_ns", lambda clock_id: int(clock_gettime(clock_id) * _NS))
    patches.set(time, "gmtime", lambda secs=None: real["gmtime"](wall() if secs is None else secs))
    patches.set(time, "localtime", lambda secs=None: real["localtime"](wall() if secs is None else secs))
    patches.set(time, "ctime", lambda secs=None: real["ctime"](wall() if secs is None else secs))
    patches.set(time, "asctime", lambda t=None: real["asctime"](real["localtime"](wall()) if t is None else t))
    patches.set(
        time, "strftime", lambda fmt, t=None: real["strftime"](fmt, real["localtime"](wall()) if t is None else t)
    )


def _pin_randomness(patches: _Patches, seed: int) -> None:
    uuid_rng = random.Random(seed ^ _UUID_SALT)
    patches.set(uuid, "uuid4", lambda: uuid.UUID(int=uuid_rng.getrandbits(128), version=4))
    patches.refuse(uuid, "uuid1", "uuid.uuid1()")
    patches.refuse(os, "urandom", "os.urandom()")
    patches.refuse(random, "_urandom", "os.urandom()")
    instances = random.Random(seed ^ _INSTANCE_SALT)
    original_seed = random.Random.seed

    def seeded(self: random.Random, a: Any = None, version: int = 2) -> None:
        # `random.Random()` with no argument would read the system's entropy: derive its seed from the run's instead.
        original_seed(self, instances.getrandbits(64) if a is None else a, version)

    patches.set(random.Random, "seed", seeded)
    module_seed = random.seed  # the module-level function is bound to the shared instance, so it needs its own wrapper
    patches.set(
        random, "seed", lambda a=None, version=2: module_seed(instances.getrandbits(64) if a is None else a, version)
    )
    patches.refuse(tempfile, "_get_candidate_names", "creating a temporary file name")


def _refuse_escapes(patches: _Patches) -> None:
    patches.refuse(threading.Thread, "start", "starting a thread")
    patches.refuse(_thread, "start_new_thread", "starting a thread")
    patches.refuse(_thread, "start_joinable_thread", "starting a thread")
    patches.refuse(concurrent.futures.thread.ThreadPoolExecutor, "submit", "a thread pool executor")
    patches.refuse(concurrent.futures.process.ProcessPoolExecutor, "submit", "a process pool executor")
    patches.refuse(asyncio, "wrap_future", "asyncio.wrap_future()")
    patches.refuse(asyncio.futures, "wrap_future", "asyncio.wrap_future()")
    patches.refuse(multiprocessing.process.BaseProcess, "start", "starting a process")
    patches.refuse(subprocess.Popen, "__init__", "starting a subprocess")
    for name in _REFUSED_OS:
        patches.refuse(os, name, f"os.{name}()")
    patches.refuse(socket.socket, "__init__", "opening a socket")
    for name in ("getaddrinfo", "gethostbyname", "gethostbyname_ex", "gethostbyaddr", "getnameinfo"):
        patches.refuse(socket, name, f"socket.{name}()")
    patches.refuse(signal, "signal", "signal.signal()")
    patches.refuse(time, "sleep", "time.sleep()")


@contextlib.contextmanager
def pinned(loop_time: Callable[[], float], seed: int) -> Iterator[None]:
    """Apply the pins and refusals for the duration of one run. `loop_time` is the loop's `time()`."""
    patches = _Patches()
    state = random.getstate()
    gc_was_enabled = gc.isenabled()
    try:
        _pin_clocks(patches, loop_time)
        _pin_randomness(patches, seed)
        _refuse_escapes(patches)
        random.seed(seed ^ _RANDOM_SALT)
        gc.disable()
        yield
    finally:
        if gc_was_enabled:
            gc.enable()
        random.setstate(state)
        patches.undo()
