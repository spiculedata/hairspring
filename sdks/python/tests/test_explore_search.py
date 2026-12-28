"""The searches, shrinking, the failure file, replay and the determinism check."""

import asyncio
import dataclasses
import json
import os
import tempfile
import unittest

import hairspring as hs
from hairspring.explore import (
    CancelSpec,
    ExploreError,
    check_determinism,
    explore_cancel,
    explore_seeds,
    read_record,
    replay,
    run_once,
    shrink,
    write_record,
)
from hairspring.explore._record import FailureRecord, environment_differences, make_record
from hairspring.explore._search import first_difference, nondefault_choices, verify_repeatable

from .explore_support import run, small_limits

CANCEL_LOG: list[tuple[int, str]] = []


async def three_sleeps_scenario() -> None:
    progress = {"steps": 0}

    async def target() -> None:
        try:
            for _ in range(3):
                await asyncio.sleep(1)
                progress["steps"] += 1
        except asyncio.CancelledError:
            CANCEL_LOG.append((progress["steps"], "cancelled"))
            raise

    task = asyncio.create_task(target(), name="target")
    await asyncio.gather(task, return_exceptions=True)


async def lost_update_scenario() -> None:
    counter = {"value": 0}

    async def bump() -> None:
        seen = counter["value"]
        await asyncio.sleep(0)
        counter["value"] = seen + 1

    await asyncio.gather(bump(), bump())
    hs.always(counter["value"] == 2, "test.counter", "both increments counted", counter["value"])


async def locked_update_scenario() -> None:
    counter = {"value": 0}
    lock = asyncio.Lock()

    async def bump() -> None:
        async with lock:
            seen = counter["value"]
            await asyncio.sleep(0)
            counter["value"] = seen + 1

    await asyncio.gather(bump(), bump())
    hs.always(counter["value"] == 2, "test.counter", "both increments counted", counter["value"])


async def leaks_on_cancel_scenario() -> None:
    state = {"busy": False}

    async def job() -> None:
        state["busy"] = True
        await asyncio.sleep(1)
        state["busy"] = False  # not in a finally: a cancellation leaves it set

    await asyncio.gather(asyncio.create_task(job(), name="job"), return_exceptions=True)
    hs.always(not state["busy"], "test.not_busy", "the job cleaned up")


class CancellationSearchTests(unittest.TestCase):
    def setUp(self) -> None:
        CANCEL_LOG.clear()

    def test_the_task_is_cancelled_at_every_suspension_point_in_turn(self) -> None:
        counted = run(three_sleeps_scenario, cancel=CancelSpec("target"))
        self.assertEqual(counted.suspensions, 3)
        self.assertTrue(counted.target_found)
        self.assertFalse(counted.cancel_fired)
        for point in range(1, 4):
            result = run(three_sleeps_scenario, cancel=CancelSpec("target", point))
            self.assertTrue(result.cancel_fired, f"point {point}")
            self.assertEqual(result.outcome, "pass")
        # Cancelled at its 1st, 2nd and 3rd suspension: the handler sees 0, 1 and 2 finished sleeps.
        self.assertEqual(sorted(CANCEL_LOG), [(0, "cancelled"), (1, "cancelled"), (2, "cancelled")])

    def test_a_point_past_the_last_suspension_is_not_reached(self) -> None:
        self.assertFalse(run(three_sleeps_scenario, cancel=CancelSpec("target", 4)).cancel_fired)

    def test_cancel_before_the_first_step_is_not_a_point(self) -> None:
        self.assertFalse(run(three_sleeps_scenario, cancel=CancelSpec("target", 0)).cancel_fired)

    def test_a_cancel_reaches_a_task_waiting_on_a_future_as_a_callback_at_the_back_of_the_queue(self) -> None:
        result = run(three_sleeps_scenario, cancel=CancelSpec("target", 1))
        self.assertIn("back of the ready queue", result.cancel_delivery)
        self.assertTrue(any("cancel target" in step for step in result.trace))

    def test_a_cancel_reaches_a_task_whose_next_step_is_queued_just_before_that_step(self) -> None:
        async def scenario() -> None:
            async def spinner() -> None:
                try:
                    for _ in range(3):
                        await asyncio.sleep(0)
                except asyncio.CancelledError:
                    CANCEL_LOG.append((0, "spinner cancelled"))
                    raise

            await asyncio.gather(asyncio.create_task(spinner(), name="spin"), return_exceptions=True)

        result = run(scenario, cancel=CancelSpec("spin", 1))
        self.assertIn("already-queued next step", result.cancel_delivery)
        self.assertEqual(CANCEL_LOG, [(0, "spinner cancelled")])

    def test_the_search_runs_every_point_for_every_seed(self) -> None:
        found = explore_cancel(three_sleeps_scenario, "target", range(2))
        self.assertEqual(found.outcome, "pass")
        self.assertEqual(found.runs, 2 * (1 + 3))

    def test_a_cleanup_that_is_not_in_a_finally_is_found(self) -> None:
        found = explore_cancel(leaks_on_cancel_scenario, "job", range(1))
        self.assertEqual(found.outcome, "violation")
        assert found.failing is not None and found.failing.failure is not None
        self.assertEqual(found.failing.failure.key, "property:test.not_busy")
        self.assertEqual(found.failing.cancel, CancelSpec("job", 1))

    def test_a_missing_task_name_is_an_error_not_a_pass(self) -> None:
        found = explore_cancel(three_sleeps_scenario, "no-such-task", range(1))
        self.assertEqual(found.outcome, "error")
        self.assertIn("no task named", found.detail)

    def test_a_scenario_that_does_not_catch_the_cancellation_is_an_error(self) -> None:
        async def scenario() -> None:
            await asyncio.create_task(asyncio.sleep(1), name="t")

        found = explore_cancel(scenario, "t", range(1))
        self.assertEqual(found.outcome, "error")
        self.assertIn("catch the cancellation", found.detail)

    def test_a_capped_baseline_makes_the_search_inconclusive(self) -> None:
        async def scenario() -> None:
            while True:
                await asyncio.sleep(0)

        found = explore_cancel(scenario, "t", range(2), small_limits(max_steps=100))
        self.assertEqual(found.outcome, "inconclusive")


class ScheduleSearchTests(unittest.TestCase):
    def test_a_lost_update_between_tasks_is_found(self) -> None:
        found = explore_seeds(lost_update_scenario, range(50))
        self.assertEqual(found.outcome, "violation")
        assert found.failing is not None and found.failing.failure is not None
        self.assertEqual(found.failing.failure.key, "property:test.counter")

    def test_the_locked_version_stays_quiet_over_the_same_search(self) -> None:
        found = explore_seeds(locked_update_scenario, range(50))
        self.assertEqual((found.outcome, found.runs), ("pass", 50))

    def test_a_search_where_every_run_hits_a_cap_is_inconclusive(self) -> None:
        async def scenario() -> None:
            await asyncio.sleep(10_000)

        found = explore_seeds(scenario, range(3), small_limits(max_virtual_seconds=10))
        self.assertEqual((found.outcome, found.inconclusive), ("inconclusive", 3))

    def test_a_violation_is_reported_even_if_other_runs_hit_a_cap(self) -> None:
        async def scenario() -> None:
            hs.always(False, "test.always_bad", "bad")

        found = explore_seeds(scenario, range(3))
        self.assertEqual(found.outcome, "violation")


class ShrinkAndRepeatTests(unittest.TestCase):
    def find(self):  # type: ignore[no-untyped-def]
        found = explore_seeds(lost_update_scenario, range(50))
        assert found.failing is not None
        return found.failing

    def test_shrinking_keeps_the_same_failure_and_never_adds_choices(self) -> None:
        found = self.find()
        small = shrink(lost_update_scenario, found)
        self.assertEqual(small.outcome, "violation")
        assert small.failure is not None and found.failure is not None
        self.assertEqual(small.failure.key, found.failure.key)
        self.assertLessEqual(nondefault_choices(small), nondefault_choices(found))

    def test_a_found_failure_repeats_exactly(self) -> None:
        self.assertIsNone(verify_repeatable(lost_update_scenario, self.find()))

    def test_the_determinism_check_passes_a_deterministic_scenario(self) -> None:
        self.assertIsNone(check_determinism(lost_update_scenario, 3))

    def test_the_determinism_check_names_the_first_difference(self) -> None:
        calls = {"n": 0}

        async def scenario() -> None:
            calls["n"] += 1  # state that survives between runs: a bug in the scenario
            await asyncio.gather(asyncio.sleep(calls["n"]), asyncio.sleep(0))

        difference = check_determinism(scenario, 0)
        self.assertIsNotNone(difference)
        assert difference is not None
        self.assertIn("step", difference)

    def test_first_difference_reports_a_shorter_trace(self) -> None:
        self.assertIn("prefix", first_difference(("a", "b"), ("a",)) or "")
        self.assertIsNone(first_difference(("a",), ("a",)))
        self.assertIn("step 1", first_difference(("a", "b"), ("a", "c")) or "")


class ReplayTests(unittest.TestCase):
    def record(self) -> FailureRecord:
        found = explore_seeds(lost_update_scenario, range(50)).failing
        assert found is not None
        return make_record(
            "tests.test_explore_search:lost_update_scenario", __file__, "schedule", found, small_limits()
        )

    def test_a_failure_file_round_trips(self) -> None:
        record = self.record()
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "nested", "failure.json")
            write_record(record, path)
            self.assertEqual(read_record(path), record)
            with open(path, encoding="utf-8") as raw:
                data = json.load(raw)
        for key in ("seed", "choices", "python", "source_sha256"):
            self.assertIn(key, data)

    def test_a_replay_repeats_the_same_steps(self) -> None:
        record = self.record()
        outcome = replay(lost_update_scenario, record)
        self.assertEqual(outcome.status, "reproduced")
        assert outcome.result is not None
        self.assertEqual(outcome.result.trace, record.trace)

    def test_a_replay_of_a_fixed_program_is_not_reproduced_or_diverges(self) -> None:
        outcome = replay(locked_update_scenario, self.record())
        self.assertIn(outcome.status, ("not-reproduced", "diverged"))

    def test_a_tampered_trace_is_reported_as_diverged_with_the_step(self) -> None:
        record = self.record()
        trace = list(record.trace)
        trace[1] = "0.000000 task Somebody-Else"
        outcome = replay(lost_update_scenario, dataclasses.replace(record, trace=tuple(trace)))
        self.assertEqual(outcome.status, "diverged")
        self.assertIn("step 1", outcome.message)

    def test_a_choice_that_cannot_be_followed_is_reported_as_diverged(self) -> None:
        record = self.record()
        bad = dataclasses.replace(record, choices=(5,) + record.choices[1:])
        self.assertEqual(replay(lost_update_scenario, bad).status, "diverged")

    def test_unused_recorded_choices_are_reported_as_diverged(self) -> None:
        record = self.record()
        longer = dataclasses.replace(record, choices=record.choices + (0, 0))
        self.assertEqual(replay(lost_update_scenario, longer).status, "diverged")

    def test_a_changed_program_or_python_is_named(self) -> None:
        record = self.record()
        ref = record.scenario
        self.assertEqual(environment_differences(record, ref, __file__), [])
        other = dataclasses.replace(record, source_sha256="0" * 64, python="3.0.1")
        text = " ".join(environment_differences(other, ref, __file__))
        self.assertIn("source hash", text)
        self.assertIn("python version", text)

    def test_a_malformed_file_is_an_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "bad.json")
            with open(path, "w", encoding="utf-8") as out:
                out.write('{"format": "something-else"}')
            with self.assertRaises(ExploreError):
                read_record(path)
            with self.assertRaises(ExploreError):
                read_record(os.path.join(tmp, "missing.json"))

    def test_only_a_failing_run_can_be_recorded(self) -> None:
        passed = run_once(locked_update_scenario, seed=0)
        with self.assertRaises(ExploreError):
            make_record("x:y", __file__, "schedule", passed, small_limits())


if __name__ == "__main__":
    unittest.main()
