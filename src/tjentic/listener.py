"""Read the workflow identity owned by the installed Rust listener."""

import json
import os
import signal
import sqlite3
import subprocess
import sys
import sysconfig
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from types import FrameType
from typing import Self

from tjentic.errors import TjenticError

# Signals that stop the launcher, which the listener gets instead.
FORWARDED = [
    getattr(signal, name)
    for name in ("SIGINT", "SIGTERM", "SIGHUP", "SIGBREAK")
    if hasattr(signal, name)
]
# On Windows the listener runs in its own console process group, so the console's Ctrl-C
# reaches only this launcher, which hands every stop on as a Ctrl-Break: the one event a
# process group can be sent and the listener can handle. Elsewhere it gets the signal
# itself.
if sys.platform == "win32":
    ISOLATED = subprocess.CREATE_NEW_PROCESS_GROUP
else:
    ISOLATED = 0

type Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


def request_handover(state: Path) -> None:
    """Ask a running `serve` to start the build that an update just installed."""
    state.mkdir(mode=0o700, parents=True, exist_ok=True)
    (state / "pr-listener.handover").write_text("", encoding="utf-8")


def listener_path() -> Path:
    name = "tj-listener.exe" if os.name == "nt" else "tj-listener"
    return Path(sysconfig.get_path("scripts")) / name


def run_until_stopped(
    command: Sequence[str], directory: Path | None, environment: Mapping[str, str]
) -> int:
    """Run the listener's `command` and return its exit code once it has stopped. A stop
    this launcher is sent goes to the listener instead, which stops what it started."""
    started: list[subprocess.Popen[bytes]] = []
    # A stop that comes as the listener starts, before it is recorded here.
    early: list[int] = []

    def forward(number: int, _frame: FrameType | None) -> None:
        if started:
            _stop(started[0], number)
        else:
            early.append(number)

    previous: dict[int, Handler] = {}
    try:
        for number in FORWARDED:
            previous[number] = signal.signal(number, forward)
        started.append(
            subprocess.Popen(
                command, cwd=directory, env=environment, creationflags=ISOLATED
            )
        )
        for number in early:
            _stop(started[0], number)
        # On Windows an untimed wait holds off the handler until the listener exits, so
        # the wait comes in slices that let a Ctrl-C through.
        while True:
            try:
                return started[0].wait(timeout=0.1)
            except subprocess.TimeoutExpired:
                continue
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)


def _stop(listener: subprocess.Popen[bytes], number: int) -> None:
    """Hand the stop `number` to `listener`. A terminal's Ctrl-C reaches both, and the
    listener's handler only sets a flag, so a second SIGINT stops nothing twice."""
    if sys.platform == "win32":
        try:
            listener.send_signal(signal.CTRL_BREAK_EVENT)
        except OSError:
            # No console to send it through: stop the listener outright.
            listener.terminate()
    else:
        listener.send_signal(number)


@dataclass(frozen=True, slots=True)
class Worktree:
    root: Path
    git_dir: Path
    device: str
    inode: str

    @classmethod
    def discover(cls, directory: Path) -> Self:
        result = subprocess.run(
            [listener_path(), "worktree", "--directory", directory],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )
        if result.returncode:
            raise TjenticError(result.stderr.strip())
        record = json.loads(result.stdout)
        return cls(
            Path(record["root"]),
            Path(record["git_dir"]),
            record["device"],
            record["inode"],
        )

    def verify(self, row: sqlite3.Row, identity: sqlite3.Row | None) -> None:
        if self.root != Path(row["worktree"]) or self.git_dir != Path(row["git_dir"]):
            raise TjenticError(
                f"The registered Git worktree at {row['worktree']} changed."
            )
        if identity is not None and (self.device, self.inode) != (
            identity["device"],
            identity["inode"],
        ):
            raise TjenticError(
                f"The registered Git directory for {self.root} was replaced."
            )
