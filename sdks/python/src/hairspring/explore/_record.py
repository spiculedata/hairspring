"""The failure file: everything needed to repeat a failing run, and the checks that say whether it still applies."""

from __future__ import annotations

import json
import os
import platform
import sys
from dataclasses import dataclass, field
from typing import Any

from ._errors import ExploreError
from ._source import file_hash, module_differences
from ._run import CancelSpec, Failure, Limits, RunResult

FORMAT = "hairspring-asyncio-failure/1"
HASH_SEED_VARIABLE = "PYTHONHASHSEED"


def python_version() -> str:
    return ".".join(str(part) for part in sys.version_info[:3])


def hash_seed() -> str:
    return os.environ.get(HASH_SEED_VARIABLE, "random")


def source_hash(path: str) -> str:
    """SHA-256 of the scenario module's source file. Imported local modules are hashed separately (`modules`)."""
    return file_hash(path)


@dataclass(frozen=True)
class FailureRecord:
    scenario: str
    source_sha256: str
    python: str
    implementation: str
    hash_seed: str
    mode: str  # "schedule" or "cancel"
    seed: int
    cancel: CancelSpec | None
    limits: Limits
    choices: tuple[int, ...]
    trace: tuple[str, ...]
    failure: Failure
    modules: dict[str, str] = field(default_factory=dict)  # imported local modules: name -> SHA-256

    def to_json(self) -> dict[str, Any]:
        return {
            "format": FORMAT,
            "scenario": self.scenario,
            "source_sha256": self.source_sha256,
            "python": self.python,
            "implementation": self.implementation,
            "hash_seed": self.hash_seed,
            "mode": self.mode,
            "seed": self.seed,
            "cancel": None if self.cancel is None else {"task": self.cancel.task, "point": self.cancel.point},
            "limits": {
                "max_steps": self.limits.max_steps,
                "max_virtual_seconds": self.limits.max_virtual_seconds,
                "order": self.limits.order,
                "max_wall_seconds": self.limits.max_wall_seconds,
            },
            "choices": list(self.choices),
            "trace": list(self.trace),
            "failure": {"kind": self.failure.kind, "key": self.failure.key, "message": self.failure.message},
            "modules": dict(self.modules),
        }

    @classmethod
    def from_json(cls, data: dict[str, Any]) -> FailureRecord:
        try:
            if data["format"] != FORMAT:
                raise ExploreError(f"unknown failure file format {data['format']!r}; this version reads {FORMAT}")
            cancel = data["cancel"]
            limits = data["limits"]
            failure = data["failure"]
            return cls(
                scenario=str(data["scenario"]),
                source_sha256=str(data["source_sha256"]),
                python=str(data["python"]),
                implementation=str(data["implementation"]),
                hash_seed=str(data["hash_seed"]),
                mode=str(data["mode"]),
                seed=int(data["seed"]),
                cancel=None if cancel is None else CancelSpec(str(cancel["task"]), int(cancel["point"])),
                limits=Limits(
                    int(limits["max_steps"]),
                    float(limits["max_virtual_seconds"]),
                    str(limits["order"]),
                    float(limits.get("max_wall_seconds", 10.0)),
                ),
                choices=tuple(int(c) for c in data["choices"]),
                trace=tuple(str(t) for t in data["trace"]),
                failure=Failure(str(failure["kind"]), str(failure["key"]), str(failure["message"])),
                modules={str(k): str(v) for k, v in data.get("modules", {}).items()},
            )
        except (KeyError, TypeError, ValueError) as err:
            raise ExploreError(f"the failure file is not valid: {err!r}") from err


def make_record(
    scenario: str,
    source_path: str,
    mode: str,
    result: RunResult,
    limits: Limits,
    modules: dict[str, str] | None = None,
) -> FailureRecord:
    if result.failure is None:
        raise ExploreError("only a failing run can be recorded")
    return FailureRecord(
        scenario=scenario,
        source_sha256=source_hash(source_path),
        python=python_version(),
        implementation=platform.python_implementation(),
        hash_seed=hash_seed(),
        mode=mode,
        seed=result.seed,
        cancel=result.cancel,
        limits=limits,
        choices=result.choices,
        trace=result.trace,
        failure=result.failure,
        modules=dict(modules or {}),
    )


def write_record(record: FailureRecord, path: str) -> None:
    directory = os.path.dirname(path)
    if directory:
        os.makedirs(directory, exist_ok=True)
    with open(path, "w", encoding="utf-8") as out:
        json.dump(record.to_json(), out, indent=2)
        out.write("\n")


def read_record(path: str) -> FailureRecord:
    try:
        with open(path, encoding="utf-8") as source:
            return FailureRecord.from_json(json.load(source))
    except (OSError, json.JSONDecodeError) as err:
        raise ExploreError(f"cannot read the failure file {path}: {err}") from err


def environment_differences(
    record: FailureRecord, scenario: str, source_path: str, *, check_modules: bool = False
) -> list[str]:
    """What differs between the recording and now. Any difference means a replay cannot be trusted to match."""
    differences = []
    if record.scenario != scenario:
        differences.append(f"scenario: recorded {record.scenario}, now {scenario}")
    current_hash = source_hash(source_path)
    if record.source_sha256 != current_hash:
        differences.append(f"scenario source hash: recorded {record.source_sha256[:12]}, now {current_hash[:12]}")
    if record.python != python_version():
        differences.append(f"python version: recorded {record.python}, now {python_version()}")
    if record.implementation != platform.python_implementation():
        differences.append(
            f"python implementation: recorded {record.implementation}, now {platform.python_implementation()}"
        )
    if record.hash_seed != hash_seed():
        differences.append(f"{HASH_SEED_VARIABLE}: recorded {record.hash_seed}, now {hash_seed()}")
    if check_modules:
        differences.extend(module_differences(record.modules))
    return differences
