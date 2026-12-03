"""A managed terminal's lease on its native session, held in TJ's session store."""

import json
import os
import select
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Iterator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path
from types import FrameType
from uuid import UUID, uuid4

from tjentic.hosts.host import Host
from tjentic.watch.native import Watch

# How long a launcher waits, after a hangup, for the terminal to go.
GRACE = 3.0
# How long `busctl` and `systemctl` each get to answer.
ANSWER = 1.0


class Ending(StrEnum):
    """How a launch ended, by the names `tj-listener sessions end` takes."""

    QUIT = "quit"
    TAB_CLOSED = "tab-closed"
    HANGUP = "hangup"
    TERMINATED = "terminated"
    CRASHED = "crashed"
    NOT_STARTED = "not-started"


@dataclass(frozen=True, slots=True)
class _Process:
    """A process by its ID and the kernel's count of when it started, so a reused ID isn't it."""

    pid: int
    started: int


def _fields(pid: int) -> list[str] | None:
    """A Linux process's `/proc` stat fields from the third, its state, on; `None` if gone.

    The command name before them may hold spaces and parentheses, so they are counted from
    the last closing parenthesis.
    """
    try:
        text = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
    except OSError:
        return None
    fields = text.rpartition(")")[2].split()
    return fields if len(fields) > 19 else None


def _terminal() -> _Process | None:
    """The process that owns this launcher's terminal: the parent of its session leader.

    Only Linux's `/proc` is read. Anything unreadable means no terminal is known.
    """
    if not sys.platform.startswith("linux"):
        return None
    try:
        leader = _fields(os.getsid(0))
    except OSError:
        return None
    if leader is None:
        return None
    parent = int(leader[1])
    fields = _fields(parent)
    return None if fields is None else _Process(parent, int(fields[19]))


def _running(process: _Process | None) -> bool:
    """Whether this exact process still runs. One that can't be read counts as gone."""
    if process is None:
        return False
    fields = _fields(process.pid)
    return fields is not None and fields[0] != "Z" and int(fields[19]) == process.started


def _hung_up() -> bool:
    """Whether the terminal this launcher is attached to reports a hangup (`POLLHUP`)."""
    poll = getattr(select, "poll", None)
    if poll is None:
        return False
    for descriptor in (0, 1, 2):
        try:
            if not os.isatty(descriptor):
                continue
            poller = poll()
            poller.register(descriptor, select.POLLHUP)
            return any(events & select.POLLHUP for _, events in poller.poll(0))
        except (OSError, ValueError):
            continue
    return False


def _answer(*command: str) -> str | None:
    """What a command prints in a second, or `None` when it can't be run or gives none."""
    try:
        result = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=ANSWER,
            check=False,
        )
    except (OSError, subprocess.SubprocessError, ValueError):
        return None
    return result.stdout.strip() or None


def _missing(program: str) -> bool:
    """Whether no executable of this name is on `PATH`."""
    return not any(
        os.access(Path(directory) / program, os.X_OK)
        for directory in os.environ.get("PATH", os.defpath).split(os.pathsep)
        if directory
    )


def _stopping() -> bool:
    """Whether the system or your login session is stopping, as at a shutdown or logout.

    Asks logind, through `busctl`, whether it is preparing to shut down and whether your
    session is `closing`, and systemd whether it is `stopping`. A fact that can't be read counts
    as yes, so an ending isn't taken for a closed tab unless every fact says so. Without
    `busctl` or `systemctl` installed there is no logind or systemd to ask, and the fact
    doesn't apply.
    """
    asks = (
        (
            ("busctl", "--system", "get-property", "org.freedesktop.login1"),
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "PreparingForShutdown",
            "true",
        ),
        (
            ("busctl", "--system", "get-property", "org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "State",
            '"closing"',
        ),
    )
    for prefix, path, interface, name, stopping in asks:
        if _missing(prefix[0]):
            continue
        answer = _answer(*prefix, path, interface, name)
        if answer is None or answer.split()[-1] == stopping:
            return True
    if not _missing("systemctl"):
        answer = _answer("systemctl", "is-system-running")
        return answer is None or answer == "stopping"
    return False


@dataclass(slots=True)
class _Arrival:
    """Which signal reached the launcher first, and whether it still ends the launch at once."""

    number: int | None = None
    armed: bool = True


@dataclass(slots=True)
class Lease:
    """A recorded TJ terminal: where its host starts and what TJ last saw of it.

    The terminal marks `started` once its native process exists, and keeps the host's
    exit `status` once it has run.
    """

    launch: str
    directory: Path
    started: bool = False
    status: int | None = None
    terminal_process: _Process | None = None

    @contextmanager
    def terminal(
        self, command: Sequence[str], environment: Mapping[str, str]
    ) -> Iterator[subprocess.Popen[bytes]]:
        """Start the host under this lease and reap it before releasing the session."""
        with subprocess.Popen(command, cwd=self.directory, env=environment) as process:
            self.started = True
            try:
                yield process
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        process.kill()
                self.status = process.poll()

    def bind(self, watch: Watch, session: UUID) -> None:
        """Record the native session this terminal started, once its host named it."""
        watch.call(
            "sessions",
            "bind",
            "--launch-id",
            self.launch,
            "--session",
            str(session),
            capture=True,
        )

    def ending(self, arrival: int | None, grace: float = GRACE) -> Ending:
        """Decide how this launch ended, from what this process saw itself.

        A hangup is a `SIGHUP` or a terminal reporting one, whatever the host's exit status.
        It counts as a closed tab only when four facts agree: the terminal is still running
        `grace` seconds later, logind isn't preparing to shut down, your login session isn't
        closing and systemd isn't stopping. Any other hangup is `hangup`, and a wrong "stopped"
        costs a tab that `tj recover --open` reopens, where a wrong "closed" costs a session
        that doesn't come back.
        """
        if not self.started:
            return Ending.NOT_STARTED
        if arrival == getattr(signal, "SIGHUP", None) or _hung_up():
            return self._hangup(grace)
        if arrival is not None:
            return Ending.TERMINATED
        return Ending.QUIT if self.status == 0 else Ending.CRASHED

    def _hangup(self, grace: float) -> Ending:
        """Wait for the terminal to go, then decide whether the tab was closed or lost."""
        if not sys.platform.startswith("linux"):
            return Ending.HANGUP
        deadline = time.monotonic() + grace
        while _running(self.terminal_process) and time.monotonic() < deadline:
            time.sleep(0.05)
        if _running(self.terminal_process) and not _stopping():
            return Ending.TAB_CLOSED
        return Ending.HANGUP


type _Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


@contextmanager
def _orderly_exit() -> Iterator[_Arrival]:
    """Turn a closed tab or a terminate request into an exit that still ends the launch.

    Otherwise the launch would look still open, and a later resume could not tell that
    this terminal was what last held the session. Yields which signal arrived first. Once
    the launch's body is over, or one signal has raised, no signal interrupts the ending's record.
    """
    arrival = _Arrival()

    def leave(signum: int, frame: FrameType | None) -> None:
        if arrival.number is None:
            arrival.number = signum
        if arrival.armed:
            arrival.armed = False
            raise SystemExit(128 + signum)

    previous: dict[int, _Handler] = {}
    if threading.current_thread() is threading.main_thread():
        for name in ("SIGHUP", "SIGTERM", "SIGBREAK"):
            number = getattr(signal, name, None)
            if isinstance(number, int):
                previous[number] = signal.signal(number, leave)
    try:
        yield arrival
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)


def profiles(environment: Mapping[str, str], codex: Sequence[str] | None) -> list[str]:
    """Tell the store where each native host keeps its saved conversations."""
    arguments = ["--claude-profile", str(Host.CLAUDE.profile(environment))]
    if codex is not None:
        arguments.extend(["--codex", json.dumps(list(codex))])
    return arguments


@contextmanager
def lease(
    watch: Watch,
    session: UUID | None,
    environment: Mapping[str, str],
    *,
    directory: Path | None = None,
    codex: Sequence[str] | None = None,
    grace: float = GRACE,
) -> Iterator[Lease]:
    """Record this terminal before the native host starts; end it when the host exits.

    With `directory`, a new session starts there. Otherwise `session` resumes in the
    directory its native host recorded. The store refuses a session that another live
    TJ terminal or native process still has open, and a recorded directory that no
    longer exists, before anything is launched. The ending it records says how the
    terminal ended; after a hangup it waits up to `grace` seconds for the terminal.
    """
    launch = str(uuid4())
    arguments = [
        "sessions",
        "open",
        "--launch-id",
        launch,
        "--host",
        watch.host.value,
        "--wrapper-pid",
        str(os.getpid()),
        *profiles(environment, codex),
    ]
    if session is not None:
        arguments.extend(["--session", str(session)])
    if directory is not None:
        arguments.extend(["--cwd", str(directory)])
    opened = json.loads(watch.call(*arguments, capture=True))
    held = Lease(launch, Path(opened["directory"]), terminal_process=_terminal())
    with _orderly_exit() as arrival:
        try:
            yield held
        finally:
            arrival.armed = False
            # A terminal refused before its host started must not count as managing it.
            ending = held.ending(arrival.number, grace)
            watch.call(
                "sessions",
                "end",
                "--launch-id",
                launch,
                "--reason",
                ending.value,
                capture=True,
            )
