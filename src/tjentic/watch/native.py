import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

import psutil

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host

# Windows has no sessions. A new process group isolates Ctrl+C and Ctrl+Break, and a
# console of its own keeps a close of the user's console from reaching the process.
# `CREATE_NO_WINDOW` gives one without a window, which a `.cmd` shim needs.
DETACHED_CREATION: int = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0) | getattr(
    subprocess, "CREATE_NO_WINDOW", 0
)


class ListenerTimeoutError(TjenticError):
    """The listener was killed for taking too long, or because the caller stopped
    waiting, so whether it finished what it was asked, such as recording a session, is
    unknown.
    """


# How often a call that can be stopped looks at whether it has been.
_POLL = 0.05


def _wait(
    process: subprocess.Popen[bytes],
    timeout: float | None,
    stop: threading.Event | None,
) -> None:
    """Wait for `process`. Raise `TimeoutExpired` once `timeout` seconds have passed,
    or `ListenerTimeoutError` as soon as `stop` is set.
    """
    deadline = None if timeout is None else time.monotonic() + timeout
    while True:
        if stop is not None and stop.is_set():
            raise ListenerTimeoutError("TJ stopped waiting for the listener.")
        step = _POLL if stop is not None else None
        if deadline is not None:
            left = deadline - time.monotonic()
            if left <= 0:
                raise subprocess.TimeoutExpired(process.args, timeout or 0)
            step = left if step is None else min(left, step)
        try:
            process.wait(timeout=step)
        except subprocess.TimeoutExpired:
            continue
        return


def _kill_tree(process: subprocess.Popen[bytes], *, detached: bool) -> None:
    """Kill a listener. A detached one leads a session or process group of its own, so
    what it started dies with it. Windows has no group to kill: its children go first.
    """
    if detached and sys.platform != "win32":
        with suppress(ProcessLookupError, PermissionError):
            os.killpg(process.pid, signal.SIGKILL)
    elif detached:
        with suppress(psutil.Error):
            for child in psutil.Process(process.pid).children(recursive=True):
                with suppress(psutil.Error):
                    child.kill()
    with suppress(ProcessLookupError):
        process.kill()


@dataclass(frozen=True, slots=True)
class Watch:
    host: Host
    state: Path
    profile: Path
    listener: Path
    config: Path

    def call(
        self,
        *args: str,
        capture: bool = False,
        detached: bool = False,
        timeout: float | None = None,
        stop: threading.Event | None = None,
    ) -> str:
        """Run the listener. `detached` starts it outside this process's terminal
        session, process group and, on Windows, console, so a hangup, terminate signal
        or console close doesn't kill it midway. It is killed, with what it started, if
        it takes more than `timeout` seconds or once `stop` is set, and the call raises
        `ListenerTimeoutError`: whether it finished is unknown.
        """
        # `ensure` and `register` may start the runtime, which on Windows inherits every
        # inheritable handle the listener holds. Files, unlike pipes, let this call
        # return while the runtime stays.
        with (
            tempfile.TemporaryFile() as output,
            tempfile.TemporaryFile() as errors,
            subprocess.Popen(
                [
                    self.listener,
                    "--state",
                    self.state,
                    "--python",
                    sys.executable,
                    *args,
                ],
                stdin=subprocess.DEVNULL,
                stdout=output if capture else None,
                stderr=errors,
                start_new_session=detached,
                creationflags=DETACHED_CREATION if detached else 0,
            ) as process,
        ):
            try:
                _wait(process, timeout, stop)
            except (subprocess.TimeoutExpired, ListenerTimeoutError) as error:
                _kill_tree(process, detached=detached)
                process.wait()
                if isinstance(error, ListenerTimeoutError):
                    raise
                raise ListenerTimeoutError(
                    "TJ listener did not answer in time."
                ) from error
            output.seek(0)
            errors.seek(0)
            stdout = output.read().decode("utf-8")
            stderr = errors.read().decode("utf-8")
        if process.returncode:
            raise TjenticError(stderr.strip() or "TJ listener exited.")
        return stdout

    def ensure(self) -> None:
        """Connect to the background runtime, starting it when none answers.

        A session runs without it when that fails, whatever the cause. The warning gives
        the cause: the runtime, or the store or install later commands need too.
        """
        try:
            self.call("ensure", capture=True)
        except TjenticError as error:
            print(
                f"tj: tj-listener ensure failed, so pull-request waits may not be "
                f"polled until it succeeds: {error}",
                file=sys.stderr,
            )

    def tool_args(self, directory: Path, session: UUID | None = None) -> list[str]:
        args = [
            "-m",
            "tjentic.watch.tools",
            "--host",
            self.host.value,
            "--state",
            str(self.state),
            "--profile",
            str(self.profile),
            "--directory",
            str(directory),
            "--listener",
            str(self.listener),
            "--config",
            str(self.config),
        ]
        if session is not None:
            args.extend(["--session", str(session)])
        return args

    def register(self, session: UUID, directory: Path, item: str, issue: str) -> str:
        return self.call(
            "register",
            "--host",
            self.host,
            "--thread",
            str(session),
            "--profile",
            str(self.profile),
            "--directory",
            str(directory),
            "--item",
            item,
            "--issue",
            issue,
            capture=True,
        )
