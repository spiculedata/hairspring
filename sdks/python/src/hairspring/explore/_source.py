"""Finding a scenario's source file without importing it, and hashing the local modules a run imported.

Replay must check the program is the recorded one before it runs any of it, so the scenario's file is located by
looking along `sys.path`, not by importing. Imported modules are covered too: every imported module that is neither in
the standard library nor an installed third-party package nor this package is hashed (local code, the code you edit).
Installed packages are not hashed: pin their versions yourself."""

from __future__ import annotations

import hashlib
import importlib.machinery
import os
import site
import sys
import sysconfig

import hairspring as _sdk

from ._errors import ExploreError


def file_hash(path: str) -> str:
    try:
        with open(path, "rb") as source:
            return hashlib.sha256(source.read()).hexdigest()
    except OSError as err:
        raise ExploreError(f"cannot read {path}: {err}") from err


def locate_source(ref: str) -> str:
    """The source file of `module:function` or `file.py:function`, found without importing anything."""
    target, separator, name = ref.rpartition(":")
    if not separator or not target or not name:
        raise ExploreError(f"{ref!r} is not module:function")
    if target.endswith(".py") or os.sep in target:
        if not os.path.isfile(target):
            raise ExploreError(f"cannot find {target}")
        return os.path.abspath(target)
    found = locate_module(target)
    if found is None:
        raise ExploreError(f"cannot find the source of module {target} to check it before replaying")
    return found


def search_path() -> list[str]:
    """Where a module is imported from: `sys.path`, with the current directory first if it is not already there."""
    cwd = os.getcwd()
    return list(sys.path) if cwd in sys.path else [cwd, *sys.path]


def locate_module(name: str) -> str | None:
    """The source file the import system would load for `name`, found as it finds it (a package directory before a
    module file of the same name, earlier path entries first) but without running any of the code involved."""
    parts = name.split(".")
    path: list[str] | None = search_path()
    spec = None
    for position in range(len(parts)):
        spec = importlib.machinery.PathFinder.find_spec(".".join(parts[: position + 1]), path)
        if spec is None:
            return None
        path = list(spec.submodule_search_locations) if spec.submodule_search_locations is not None else None
        if path is None and position < len(parts) - 1:
            return None
    origin = spec.origin if spec is not None else None
    if origin and origin.endswith(".py") and os.path.isfile(origin):
        return os.path.abspath(origin)
    return None


def _installed_roots() -> tuple[str, ...]:
    roots = {sysconfig.get_path(key) for key in ("stdlib", "platstdlib", "purelib", "platlib")}
    roots.update(site.getsitepackages())
    user = site.getusersitepackages()
    roots.add(user if isinstance(user, str) else "")
    roots.add(os.path.dirname(os.path.abspath(_sdk.__file__)))
    kept = [root for root in roots if root]
    return tuple(
        {*(os.path.realpath(root) + os.sep for root in kept), *(os.path.abspath(root) + os.sep for root in kept)}
    )


def local_modules(exclude: str = "") -> dict[str, str]:
    """name -> SHA-256 of every imported module whose source is neither installed nor standard library nor this SDK."""
    roots = _installed_roots()
    skip = os.path.realpath(exclude) if exclude else ""
    found = {}
    for name, module in sorted(sys.modules.items()):
        path = getattr(module, "__file__", None)
        if not isinstance(path, str) or not path.endswith(".py") or name == "__main__":
            continue
        real = os.path.realpath(path)
        if (
            real == skip
            or real.startswith(roots)
            or os.path.abspath(path).startswith(roots)
            or not os.path.isfile(real)
        ):
            continue
        found[name] = file_hash(real)
    return found


def module_differences(recorded: dict[str, str]) -> list[str]:
    """How the recorded local modules differ from the files now (found by name, before anything is run)."""
    differences = []
    for name, wanted in recorded.items():
        loaded = getattr(sys.modules.get(name), "__file__", None)
        path = loaded if isinstance(loaded, str) else locate_module(name)
        if path is None or not os.path.isfile(path):
            differences.append(f"imported module {name}: recorded, but its source cannot be found now")
        elif file_hash(path) != wanted:
            differences.append(f"imported module {name}: source changed since the recording")
    return differences
