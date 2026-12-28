"""Helpers for the explorer tests."""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import textwrap
from collections.abc import Sequence
from dataclasses import dataclass

from hairspring.explore import Limits, RunResult, run_once
from hairspring.explore._run import Scenario

from .support import SRC_DIR

# The correct-program suites run few seeds by default (the whole explore suite takes about a minute per Python). Set
# HAIRSPRING_EXPLORE_LONG=1 for the long run: 400 seeds, and 300 seeds at every cancellation point.
LONG_RUN = os.environ.get("HAIRSPRING_EXPLORE_LONG") == "1"
SEEDS = 400 if LONG_RUN else 60
CANCEL_SEEDS = 300 if LONG_RUN else 6

EXAMPLES_DIR = os.path.join(os.path.dirname(SRC_DIR), "examples", "explore")


def run(scenario: Scenario, seed: int = 0, **kwargs: object) -> RunResult:
    return run_once(scenario, seed=seed, **kwargs)  # type: ignore[arg-type]


def small_limits(max_steps: int = 2000, max_virtual_seconds: float = 100.0, order: str = "stock") -> Limits:
    return Limits(max_steps, max_virtual_seconds, order)


@dataclass(frozen=True)
class CliRun:
    returncode: int
    stdout: str
    stderr: str


def cli(args: Sequence[str], cwd: str, env_extra: dict[str, str] | None = None) -> CliRun:
    env = {k: v for k, v in os.environ.items() if k != "PYTHONHASHSEED"}
    env["PYTHONPATH"] = SRC_DIR
    env.update(env_extra or {})
    done = subprocess.run(
        [sys.executable, "-m", "hairspring.explore", *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        timeout=120,
    )
    return CliRun(done.returncode, done.stdout, done.stderr)


class Workdir:
    """A temporary directory with scenario files in it."""

    def __init__(self) -> None:
        self._dir = tempfile.TemporaryDirectory()
        self.path = self._dir.name

    def write(self, name: str, source: str) -> str:
        full = os.path.join(self.path, name)
        with open(full, "w", encoding="utf-8") as out:
            out.write(textwrap.dedent(source))
        return full

    def cleanup(self) -> None:
        self._dir.cleanup()
