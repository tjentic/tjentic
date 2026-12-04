"""Ending a process and what it started."""

import os
import signal
import sys
from collections.abc import Sequence
from contextlib import suppress
from typing import Protocol

import psutil


class Killable(Protocol):
    """A process that `subprocess` or `asyncio` started."""

    @property
    def pid(self) -> int: ...

    def kill(self) -> None: ...


def children(process: Killable) -> list[psutil.Process]:
    """What a Windows process has started so far. Windows has no process group to kill
    afterwards, so they are listed while the process lives. POSIX kills the group.
    """
    if sys.platform == "win32":
        with suppress(psutil.Error):
            return psutil.Process(process.pid).children(recursive=True)
    return []


def kill_tree(
    process: Killable, *, detached: bool, family: Sequence[psutil.Process] = ()
) -> None:
    """Kill a process. A detached one leads its own session or process group, so what
    it started, such as the native binary behind an npm launcher, dies with it, though
    on POSIX even if the process itself has exited. Windows kills the `family` listed
    while the process lived, and what it has now.
    """
    if detached and sys.platform != "win32":
        with suppress(ProcessLookupError, PermissionError):
            os.killpg(process.pid, signal.SIGKILL)
    elif detached:
        with suppress(psutil.Error):
            family = [*family, *psutil.Process(process.pid).children(recursive=True)]
        for child in family:
            with suppress(psutil.Error):
                child.kill()
    with suppress(ProcessLookupError):
        process.kill()
