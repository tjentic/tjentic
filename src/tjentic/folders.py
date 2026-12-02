"""The per-user folders TJ keeps its state and configuration under.

platformdirs is not used: it reads `os.environ` itself, while TJ's entry points pass
the environment down and tests pass their own, and on macOS it would move TJ's existing
state out of `~/.local/state`.
"""

import os
from collections.abc import Mapping
from pathlib import Path


def state(environment: Mapping[str, str]) -> Path:
    """`~/.local/state`, or `%LOCALAPPDATA%` on Windows."""
    if os.name == "nt":
        return Path(environment.get("LOCALAPPDATA") or Path.home() / "AppData/Local")
    return Path(environment.get("XDG_STATE_HOME") or Path.home() / ".local/state")


def config(environment: Mapping[str, str]) -> Path:
    """`~/.config/tjentic`, or `%APPDATA%\\tjentic` on Windows."""
    if os.name == "nt":
        base = environment.get("APPDATA") or Path.home() / "AppData/Roaming"
    else:
        base = environment.get("XDG_CONFIG_HOME") or Path.home() / ".config"
    return Path(base) / "tjentic"


def cache(environment: Mapping[str, str]) -> Path:
    """`~/.cache`, or `%LOCALAPPDATA%` on Windows."""
    if os.name == "nt":
        return Path(environment.get("LOCALAPPDATA") or Path.home() / "AppData/Local")
    return Path(environment.get("XDG_CACHE_HOME") or Path.home() / ".cache")
