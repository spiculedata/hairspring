"""`python -m hairspring.explore`: run the searches, write a failure file, replay it.

Exit codes follow the Hairspring CLI: 0 nothing found (or, for a replay, not reproduced), 1 a violation (a replay:
reproduced), 2 an error, 3 inconclusive (a cap was hit, or a replay changed environment)."""

from __future__ import annotations

import argparse
import atexit
import importlib
import inspect
import importlib.util
import os
import re
import sys
from typing import Any

import hairspring as _sdk

from ._errors import ExploreError
from ._loop import DEFAULT_MAX_STEPS, DEFAULT_MAX_VIRTUAL_SECONDS
from ._run import DEFAULT_MAX_WALL_SECONDS
from ._record import environment_differences, make_record, read_record, write_record
from ._source import local_modules, locate_source, module_differences, search_path
from ._run import CancelSpec, Limits, RunResult, Scenario, run_once
from ._search import (
    SearchResult,
    check_determinism,
    explore_cancel,
    explore_seeds,
    nondefault_choices,
    replay,
    shrink,
    verify_repeatable,
)

EXIT_PASS, EXIT_VIOLATION, EXIT_ERROR, EXIT_INCONCLUSIVE = 0, 1, 2, 3
DEFAULT_SEEDS = 100
DEFAULT_CANCEL_SEEDS = 10
HASH_SEED_VARIABLE = "PYTHONHASHSEED"


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="python -m hairspring.explore",
        description="Explore the schedules of an asyncio scenario on a deterministic event loop (experimental).",
    )
    parser.add_argument(
        "scenario", nargs="?", help="module:function or path/to/file.py:function (an async function, no arguments)"
    )
    parser.add_argument(
        "--seeds",
        type=int,
        help=f"number of seeds to run (default {DEFAULT_SEEDS}; {DEFAULT_CANCEL_SEEDS} with --cancel)",
    )
    parser.add_argument("--first-seed", type=int, default=0, help="the first seed (default 0)")
    parser.add_argument("--seed", type=int, help="run exactly this seed")
    parser.add_argument(
        "--cancel", metavar="TASK", help="cancel the task with this name at each of its suspension points in turn"
    )
    parser.add_argument("--replay", metavar="FILE", help="repeat a recorded failure step for step")
    parser.add_argument(
        "--allow-change",
        action="store_true",
        help="replay even if the program or Python differs (a miss is then inconclusive)",
    )
    parser.add_argument("--out", metavar="FILE", help="where to write a failure (default .hairspring/asyncio/...)")
    parser.add_argument("--no-shrink", action="store_true", help="write the failure as found, without simplifying it")
    parser.add_argument(
        "--check-determinism", action="store_true", help="run each seed twice and compare traces; explore nothing else"
    )
    parser.add_argument(
        "--order",
        choices=("stock", "free"),
        default="stock",
        help="stock (default): only schedules the stock asyncio loop could produce; free: shuffle the ready queue, "
        "which can explore orders no real loop produces",
    )
    parser.add_argument(
        "--max-wall",
        type=float,
        default=DEFAULT_MAX_WALL_SECONDS,
        help=f"real seconds per run before it is inconclusive; 0 for none (default {DEFAULT_MAX_WALL_SECONDS:g})",
    )
    parser.add_argument(
        "--max-steps",
        type=int,
        default=DEFAULT_MAX_STEPS,
        help=f"callbacks per run before it is inconclusive (default {DEFAULT_MAX_STEPS})",
    )
    parser.add_argument(
        "--max-time",
        type=float,
        default=DEFAULT_MAX_VIRTUAL_SECONDS,
        help=f"virtual seconds per run before it is inconclusive (default {DEFAULT_MAX_VIRTUAL_SECONDS:g})",
    )
    return parser


def load_scenario(ref: str) -> tuple[Scenario, str]:
    """Import `module:function` (or `file.py:function`). Returns the function and its module's source file."""
    target, separator, name = ref.rpartition(":")
    if not separator or not target or not name:
        raise ExploreError(f"{ref!r} is not module:function")
    try:
        if target.endswith(".py") or os.sep in target:
            module = _import_path(target)
        else:
            sys.path[:] = search_path()
            module = importlib.import_module(target)
    except ImportError as err:
        raise ExploreError(f"cannot import {target}: {err}") from err
    scenario = getattr(module, name, None)
    if not inspect.iscoroutinefunction(scenario):
        raise ExploreError(f"{target}:{name} is not an async function (the scenario must be `async def name():`)")
    source = getattr(module, "__file__", None)
    if not source:
        raise ExploreError(f"{target} has no source file to hash")
    return scenario, source


def _import_path(path: str) -> Any:
    name = re.sub(r"\W", "_", os.path.splitext(os.path.basename(path))[0])
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise ImportError(f"{path} is not a Python file")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def _default_out(ref: str, result: RunResult) -> str:
    safe = re.sub(r"[^A-Za-z0-9._-]+", "-", ref).strip("-")
    cancel = f".cancel-{result.cancel.task}-{result.cancel.point}" if result.cancel else ""
    return os.path.join(".hairspring", "asyncio", f"{safe}.seed{result.seed}{cancel}.json")


def _describe(result: RunResult) -> list[str]:
    lines = [f"  {result.failure.kind}: {result.failure.message}" if result.failure else "  (no failure)"]
    lines.append(f"  seed {result.seed}, {result.steps} steps, {result.virtual_seconds:g} s of virtual time")
    if result.cancel is not None:
        lines.append(
            f"  task {result.cancel.task!r} cancelled at suspension point {result.cancel.point}"
            f" ({result.cancel_delivery})"
        )
    return lines


FREE_ORDER_NOTE = (
    "  note: --order free reorders callbacks a real loop would run first in, first out; this order may be impossible "
    "on a real loop. Check it before you trust it (docs/python-asyncio.md)."
)


def _report_violation(
    args: argparse.Namespace, ref: str, source: str, scenario: Scenario, found: RunResult, limits: Limits
) -> int:
    problem = verify_repeatable(scenario, found, limits)
    if problem is not None:
        print(f"error: the failure does not repeat, so the scenario is not deterministic: {problem}", file=sys.stderr)
        return EXIT_ERROR
    final = found if args.no_shrink else shrink(scenario, found, limits)
    path = args.out or _default_out(ref, final)
    modules = local_modules(exclude=source)
    write_record(make_record(ref, source, "cancel" if final.cancel else "schedule", final, limits, modules), path)
    print(f"violation found (seed {final.seed}):")
    print("\n".join(_describe(final)))
    if limits.order == "free":
        print(FREE_ORDER_NOTE)
    if not args.no_shrink:
        print(
            f"  shrunk: {nondefault_choices(found)} of {len(found.choices)} choices were not the default; now {nondefault_choices(final)} of {len(final.choices)}"
        )
    print(f"  wrote {path}")
    print(f"  replay: python -m hairspring.explore --replay {path}")
    return EXIT_VIOLATION


def _finish_search(
    args: argparse.Namespace, ref: str, source: str, scenario: Scenario, search: SearchResult, limits: Limits
) -> int:
    if search.outcome == "violation" and search.failing is not None:
        return _report_violation(args, ref, source, scenario, search.failing, limits)
    if search.outcome == "error":
        print(f"error: {search.detail}", file=sys.stderr)
        return EXIT_ERROR
    if search.outcome == "inconclusive":
        print(
            f"inconclusive: {search.inconclusive} of {search.runs} runs hit a cap ({search.detail}); no violation in the others"
        )
        return EXIT_INCONCLUSIVE
    print(f"no violation in {search.runs} runs (this does not show the program is correct)")
    return EXIT_PASS


def _seed_range(args: argparse.Namespace) -> range:
    if args.seed is not None:
        return range(args.seed, args.seed + 1)
    count = args.seeds if args.seeds is not None else (DEFAULT_CANCEL_SEEDS if args.cancel else DEFAULT_SEEDS)
    return range(args.first_seed, args.first_seed + count)


def _determinism(scenario: Scenario, args: argparse.Namespace, limits: Limits) -> int:
    runs = 0
    for seed in _seed_range(args):
        plans: list[CancelSpec | None] = [None]
        if args.cancel:
            counted = run_once(scenario, seed=seed, limits=limits, cancel=CancelSpec(args.cancel))
            plans = [CancelSpec(args.cancel, point) for point in range(1, counted.suspensions + 1)]
        for plan in plans:
            runs += 1
            difference = check_determinism(scenario, seed, limits, plan)
            if difference is not None:
                print(f"error: seed {seed} is not deterministic: first difference at {difference}", file=sys.stderr)
                return EXIT_ERROR
    print(f"deterministic: {runs} runs repeated with identical traces")
    return EXIT_PASS


def _do_replay(args: argparse.Namespace) -> int:
    record = read_record(args.replay)
    ref = args.scenario or record.scenario
    # The scenario's own file is checked before anything is imported; `--allow-change` is the only way past a mismatch.
    located = locate_source(ref)
    differences = environment_differences(record, ref, located)
    if differences and not args.allow_change:
        return _refuse_replay(differences)
    scenario, loaded = load_scenario(ref)
    if os.path.realpath(loaded) != os.path.realpath(located):
        raise ExploreError(f"{ref} was loaded from {loaded}, not from the file that was checked ({located})")
    later = module_differences(record.modules)
    differences.extend(later)
    if later and not args.allow_change:
        return _refuse_replay(differences)
    outcome = replay(scenario, record)
    changed = bool(differences)
    if record.limits.order == "free":
        print(FREE_ORDER_NOTE)
    if changed:
        print("environment differs: " + "; ".join(differences))
    return _replay_exit(outcome.status, outcome.message, changed)


def _refuse_replay(differences: list[str]) -> int:
    print(
        "error: the recording does not match this environment; refusing to replay (--allow-change to try anyway):",
        file=sys.stderr,
    )
    for line in differences:
        print(f"  {line}", file=sys.stderr)
    return EXIT_ERROR


def _replay_exit(status: str, message: str, changed: bool) -> int:
    if status == "reproduced":
        print(f"reproduced: {message}")
        return EXIT_VIOLATION
    if status == "not-reproduced":
        print(f"not reproduced: {message}")
        return EXIT_INCONCLUSIVE if changed else EXIT_PASS
    if status == "inconclusive":
        print(f"inconclusive: {message}")
        return EXIT_INCONCLUSIVE
    print(f"diverged: {message}", file=sys.stderr)
    return EXIT_INCONCLUSIVE if changed else EXIT_ERROR


def _ensure_fixed_hash_seed(argv: list[str]) -> None:
    """Hash randomisation is fixed when the interpreter starts, so restart with a fixed seed if there is none."""
    current = os.environ.get(HASH_SEED_VARIABLE, "")
    if current.isdigit():
        return
    env = dict(os.environ, **{HASH_SEED_VARIABLE: "0"})
    os.execve(sys.executable, [sys.executable, "-m", "hairspring.explore", *argv], env)


def run(argv: list[str]) -> int:
    args = build_parser().parse_args(argv)
    if args.replay:
        return _do_replay(args)
    if not args.scenario:
        raise ExploreError("give module:function, or --replay FILE")
    limits = Limits(args.max_steps, args.max_time, args.order, args.max_wall)
    scenario, source = load_scenario(args.scenario)
    if args.check_determinism:
        return _determinism(scenario, args, limits)
    seeds = _seed_range(args)
    search = (
        explore_cancel(scenario, args.cancel, seeds, limits) if args.cancel else explore_seeds(scenario, seeds, limits)
    )
    return _finish_search(args, args.scenario, source, scenario, search, limits)


def main(argv: list[str] | None = None, *, restart: bool = False) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if restart:
        _ensure_fixed_hash_seed(argv)
    # The SDK reports at exit; this tool has no use for its events.
    atexit.unregister(_sdk._runtime._at_exit)
    try:
        return run(argv)
    except ExploreError as err:
        print(f"error: {err}", file=sys.stderr)
        return EXIT_ERROR
