"""`tj dashboard`: a pass-through to `tj-listener dashboard`, which draws it."""

from __future__ import annotations

import argparse
import subprocess
from collections.abc import Mapping
from pathlib import Path

from tjentic.listener import listener_path

# How long a session start waits for Kitty to open the dashboard's tab.
ENSURE_TIMEOUT = 5


def add_command(commands: argparse._SubParsersAction[argparse.ArgumentParser]) -> None:
    dashboard = commands.add_parser(
        "dashboard",
        help="show every agent tab, what it's doing and what it needs from you",
        description=(
            "Open the dashboard as the first tab of this Kitty window, or switch to it "
            "when it is open. Outside Kitty, or with --here, it draws in this terminal."
        ),
    )
    dashboard.add_argument("--here", action="store_true", help="draw in this terminal")
    dashboard.add_argument(
        "--scope",
        type=Path,
        help="show the sessions under this folder (default: the current folder)",
    )


def run(args: argparse.Namespace, *, listener: Path | None = None) -> int:
    """Run `tj-listener dashboard` in this terminal and return its exit code."""
    command = [str(listener or listener_path()), "dashboard"]
    if args.here:
        command.append("--here")
    if args.scope is not None:
        command += ["--scope", str(args.scope)]
    return subprocess.call(command)


def ensure(environment: Mapping[str, str], *, listener: Path | None = None) -> None:
    """Open the dashboard's tab, showing every project, if this Kitty has none.

    A session starts whether or not this works: the dashboard only shows sessions.
    """
    if "KITTY_LISTEN_ON" not in environment:
        return
    command = [
        str(listener or listener_path()),
        "dashboard",
        "--ensure",
        "--scope",
        str(Path.home()),
    ]
    try:
        subprocess.run(
            command,
            env=dict(environment),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=ENSURE_TIMEOUT,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return
