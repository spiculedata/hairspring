"""Experimental: explore the schedules of an asyncio program on a deterministic event loop (virtual time, one seed).

    python -m hairspring.explore module:scenario --seeds 200
    python -m hairspring.explore module:scenario --cancel worker
    python -m hairspring.explore --replay .hairspring/asyncio/<file>.json

A scenario is an `async def` taking no arguments; it builds everything it needs inside the function, uses the SDK's
`always` for properties, and gives the task to cancel a name (`asyncio.create_task(coro, name="worker")`).
See docs/python-asyncio.md. Not covered by the support matrix.
"""

from ._external import external
from ._errors import CapReached, ExploreError, RefusedError, ReplayMismatch
from ._loop import DeterministicLoop
from ._record import FailureRecord, read_record, write_record
from ._run import CancelSpec, Failure, Limits, RunResult, run_once
from ._search import ReplayResult, SearchResult, check_determinism, explore_cancel, explore_seeds, replay, shrink

__all__ = [
    "CancelSpec",
    "CapReached",
    "DeterministicLoop",
    "ExploreError",
    "Failure",
    "FailureRecord",
    "Limits",
    "RefusedError",
    "ReplayMismatch",
    "ReplayResult",
    "RunResult",
    "SearchResult",
    "check_determinism",
    "explore_cancel",
    "external",
    "explore_seeds",
    "read_record",
    "replay",
    "run_once",
    "shrink",
    "write_record",
]
