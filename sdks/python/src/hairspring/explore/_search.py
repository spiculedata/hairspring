"""The two searches (seeded schedules; systematic cancellation), shrinking, the determinism check and replay."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass
from typing import Literal

from ._chooser import ScriptedChooser
from ._errors import ExploreError, ReplayMismatch
from ._record import FailureRecord
from ._run import CancelSpec, Limits, Outcome, RunResult, Scenario, run_once

MAX_SHRINK_RUNS = 400


@dataclass(frozen=True)
class SearchResult:
    outcome: Outcome
    runs: int
    inconclusive: int
    failing: RunResult | None  # the first violation, as found (not shrunk)
    detail: str = ""


def first_difference(expected: tuple[str, ...], actual: tuple[str, ...]) -> str | None:
    """Where two traces first differ, or None when they are the same."""
    for position, (left, right) in enumerate(zip(expected, actual)):
        if left != right:
            return f"step {position}: expected '{left}', got '{right}'"
    if len(expected) != len(actual):
        return f"the traces have {len(expected)} and {len(actual)} steps; the shorter is a prefix of the longer"
    return None


class _Tally:
    def __init__(self) -> None:
        self.runs = 0
        self.inconclusive = 0
        self.detail = ""

    def add(self, result: RunResult) -> RunResult | None:
        """Count a run. Returns it when it ends the search (a violation or an error)."""
        self.runs += 1
        if result.outcome == "inconclusive":
            self.inconclusive += 1
            self.detail = result.detail
        return result if result.outcome in ("violation", "error") else None

    def finish(self, stopper: RunResult | None) -> SearchResult:
        if stopper is not None and stopper.outcome == "violation":
            return SearchResult("violation", self.runs, self.inconclusive, stopper)
        if stopper is not None:
            return SearchResult("error", self.runs, self.inconclusive, None, stopper.detail)
        outcome: Outcome = "inconclusive" if self.inconclusive else "pass"
        return SearchResult(outcome, self.runs, self.inconclusive, None, self.detail)


def explore_seeds(scenario: Scenario, seeds: Iterable[int], limits: Limits = Limits()) -> SearchResult:
    """Run the scenario once per seed; stop at the first violation or error."""
    tally = _Tally()
    for seed in seeds:
        stopper = tally.add(run_once(scenario, seed=seed, limits=limits))
        if stopper is not None:
            return tally.finish(stopper)
    return tally.finish(None)


def explore_cancel(scenario: Scenario, task: str, seeds: Iterable[int], limits: Limits = Limits()) -> SearchResult:
    """For each seed: count how often the named task suspends (K), then cancel it at each of those K points in turn.
    Points are numbered from 1; a cancel before the first step is not explored (see docs/python-asyncio.md)."""
    tally = _Tally()
    for seed in seeds:
        baseline = run_once(scenario, seed=seed, limits=limits, cancel=CancelSpec(task))
        stopper = tally.add(baseline)
        if stopper is not None:
            return tally.finish(stopper)
        if baseline.outcome == "inconclusive":
            continue
        if not baseline.target_found:
            return SearchResult(
                "error",
                tally.runs,
                tally.inconclusive,
                None,
                f"no task named {task!r} was created (give it a name with create_task(..., name={task!r}))",
            )
        for point in range(1, baseline.suspensions + 1):
            stopper = tally.add(run_once(scenario, seed=seed, limits=limits, cancel=CancelSpec(task, point)))
            if stopper is not None:
                return tally.finish(stopper)
    return tally.finish(None)


def _same_failure(result: RunResult, wanted: RunResult) -> bool:
    return (
        result.outcome == "violation"
        and result.failure is not None
        and wanted.failure is not None
        and result.failure.key == wanted.failure.key
    )


def _replay_lenient(scenario: Scenario, template: RunResult, choices: list[int], limits: Limits) -> RunResult:
    return run_once(
        scenario,
        seed=template.seed,
        chooser=ScriptedChooser(choices, strict=False),
        limits=limits,
        cancel=template.cancel,
    )


def shrink(scenario: Scenario, found: RunResult, limits: Limits = Limits()) -> RunResult:
    """Make the failing run simpler: the fewest scheduling decisions that differ from the default (always index 0).

    Two passes, no more: try replacing the tail of the choice list by defaults (shortest prefix first), then try
    resetting each remaining non-default choice. A candidate is kept only if it fails the same way. The result is a run
    that was actually executed, so its choices and trace are exact."""
    best = found
    budget = MAX_SHRINK_RUNS
    for length in _prefix_lengths(len(found.choices)):
        if budget <= 0:
            break
        budget -= 1
        candidate = _replay_lenient(scenario, found, list(found.choices[:length]), limits)
        if _same_failure(candidate, found):
            best = candidate
            break
    choices = list(best.choices)
    for position, value in enumerate(choices):
        if value == 0 or budget <= 0:
            continue
        budget -= 1
        trial = choices[:position] + [0] + choices[position + 1 :]
        candidate = _replay_lenient(scenario, found, trial, limits)
        if _same_failure(candidate, found):
            best, choices = candidate, list(candidate.choices)
    return best


def _prefix_lengths(total: int) -> list[int]:
    lengths = {0, total}
    step = 1
    while step < total:
        lengths.add(step)
        step *= 2
    return sorted(lengths)


def nondefault_choices(result: RunResult) -> int:
    return sum(1 for choice in result.choices if choice != 0)


def verify_repeatable(scenario: Scenario, found: RunResult, limits: Limits = Limits()) -> str | None:
    """Run the failing run again from its recorded choices. None if it repeats exactly; otherwise what differed."""
    again = run_once(
        scenario,
        seed=found.seed,
        chooser=ScriptedChooser(found.choices, strict=True),
        limits=limits,
        cancel=found.cancel,
    )
    difference = first_difference(found.trace, again.trace)
    if difference is not None:
        return f"the same choices gave a different run, first difference at {difference}"
    if not _same_failure(again, found):
        return f"the same choices gave a different outcome: {again.outcome}"
    return None


def check_determinism(
    scenario: Scenario, seed: int, limits: Limits = Limits(), cancel: CancelSpec | None = None
) -> str | None:
    """Run the same seed twice and compare the traces. None if identical, otherwise the first difference."""
    first = run_once(scenario, seed=seed, limits=limits, cancel=cancel)
    second = run_once(scenario, seed=seed, limits=limits, cancel=cancel)
    difference = first_difference(first.trace, second.trace)
    if difference is None and first.choices != second.choices:
        return "the two runs made different scheduling choices"
    return difference


ReplayStatus = Literal["reproduced", "not-reproduced", "inconclusive", "diverged"]


@dataclass(frozen=True)
class ReplayResult:
    status: ReplayStatus
    message: str
    result: RunResult | None = None


def replay(scenario: Scenario, record: FailureRecord) -> ReplayResult:
    """Repeat a recorded failure step for step and say what happened."""
    chooser = ScriptedChooser(record.choices, strict=True)
    try:
        result = run_once(scenario, seed=record.seed, chooser=chooser, limits=record.limits, cancel=record.cancel)
    except ReplayMismatch as err:
        return ReplayResult("diverged", str(err))
    except ExploreError:
        raise
    difference = first_difference(record.trace, result.trace)
    if result.outcome == "error":
        raise ExploreError(result.detail)
    if difference is None and not chooser.exhausted():
        return ReplayResult("diverged", "the run ended before it used every recorded choice", result)
    if difference is not None:
        return ReplayResult("diverged", f"the replay left the recorded run at {difference}", result)
    if result.outcome == "inconclusive":
        return ReplayResult("inconclusive", result.detail, result)
    if result.outcome == "violation" and result.failure is not None and result.failure.key == record.failure.key:
        return ReplayResult("reproduced", result.failure.message, result)
    return ReplayResult("not-reproduced", f"the recorded run finished with outcome {result.outcome}", result)
