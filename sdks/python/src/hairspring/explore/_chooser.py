"""Where the loop's choices come from: a seed, or a recorded list. Either way each choice is recorded.

A choice is an index. Index 0 is always the plain option (no delay, the first callback, the shortest external wait),
so a list of zeros is the run with nothing unusual in it, and shrinking moves towards it."""

from __future__ import annotations

import random
from collections.abc import Sequence

from ._errors import ReplayMismatch

# How often a step takes time, by seed: never, rarely, often. A seed in the first group gives the stock loop's own
# timing (nothing passes while a callback runs).
INTENSITIES = (0.0, 0.05, 0.3)


class SeededChooser:
    """`random.random()` is used (not `randrange`) because its stream is the same on every supported Python."""

    def __init__(self, seed: int) -> None:
        self._rng = random.Random(seed)
        self._intensity = INTENSITIES[seed % len(INTENSITIES)]
        self.choices: list[int] = []

    def choose(self, n: int, kind: str = "uniform") -> int:
        draw = self._rng.random()
        if kind == "delay":
            if draw >= self._intensity:
                index = 0
            else:
                index = 1 + min(int(draw / self._intensity * (n - 1)), n - 2)
        else:
            index = min(int(draw * n), n - 1)
        self.choices.append(index)
        return index


class ScriptedChooser:
    """Replays a recorded list. Strict: a missing or out-of-range choice is a mismatch. Lenient (used by shrinking):
    a missing choice is 0 and a too-large one is clamped; `choices` holds what was actually used."""

    def __init__(self, script: Sequence[int], strict: bool) -> None:
        self._script = list(script)
        self._strict = strict
        self.choices: list[int] = []

    def choose(self, n: int, kind: str = "uniform") -> int:
        position = len(self.choices)
        if position >= len(self._script):
            if self._strict:
                raise ReplayMismatch(f"the run needed choice {position} but the recording has only {len(self._script)}")
            index = 0
        else:
            index = self._script[position]
            if index >= n:
                if self._strict:
                    raise ReplayMismatch(f"choice {position} is {index} but only {n} options existed")
                index = n - 1
        self.choices.append(index)
        return index

    def exhausted(self) -> bool:
        return len(self.choices) >= len(self._script)
