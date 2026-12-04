"""A managed terminal's lease on its native session, held in TJ's session store."""

import asyncio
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
from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path
from types import FrameType
from uuid import UUID, uuid4

import psutil

from tjentic.hosts.host import Host
from tjentic.watch.native import Watch

# How long a hung-up launch waits to see whether its terminal process runs on, as it
# does when only its tab closed. A terminal that quits, as at a logout, is gone well
# within it.
_SETTLE = 3.0
# How long each question to logind and systemd may take.
_QUERY_TIMEOUT = 1.0
# Windows has no hangup signal, and its type stubs say so.
_HANGUP: int | None = getattr(signal, "SIGHUP", None)


class Ending(StrEnum):
    """How a launch ended, as `sessions end` records it."""

    QUIT = "quit"
    TAB_CLOSED = "tab-closed"
    HANGUP = "hangup"
    TERMINATED = "terminated"
    CRASHED = "crashed"
    NOT_STARTED = "not-started"


@dataclass(frozen=True, slots=True)
class _Terminal:
    """The terminal a launch runs in: its device, and the process that owns it."""

    device: int
    owner: psutil.Process

    def hung_up(self) -> bool:
        """Whether the terminal has hung up, which polling it reports at once."""
        hung_up = False
        if sys.platform == "linux":
            poller = select.poll()
            poller.register(self.device, 0)
            hung_up = any(event & select.POLLHUP for _, event in poller.poll(0))
        return hung_up

    def running(self) -> bool:
        """Whether the same terminal process still runs, rather than another that took
        its PID or one that has exited and waits only for its parent. Unreadable counts
        as gone.
        """
        try:
            return (
                self.owner.is_running() and self.owner.status() != psutil.STATUS_ZOMBIE
            )
        except psutil.Error:
            return False

    def outlives(self, seconds: float) -> bool:
        """Whether the terminal process still runs `seconds` from now."""
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if not self.running():
                return False
            time.sleep(min(0.1, seconds))
        return self.running()


@contextmanager
def _terminal() -> Iterator[_Terminal | None]:
    """The controlling terminal of this process and the process that owns it: the parent
    of this session's leader, as Kitty is of the shell in its tab. `None` off Linux, or
    when there is no terminal or it can't be read.
    """
    if sys.platform != "linux":
        yield None
    else:
        try:
            device = os.open("/dev/tty", os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
        except OSError:
            yield None
            return
        try:
            owner = psutil.Process(psutil.Process(os.getsid(0)).ppid())
        except (OSError, psutil.Error):
            found = None
        else:
            found = _Terminal(device, owner)
        try:
            yield found
        finally:
            os.close(device)


# Each question to logind or systemd, and the answers that say nothing is stopping.
_QUESTIONS: tuple[tuple[tuple[str, ...], frozenset[str]], ...] = (
    (
        (
            "busctl",
            "get-property",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "PreparingForShutdown",
        ),
        frozenset({"b false"}),
    ),
    (
        (
            "busctl",
            "get-property",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "State",
        ),
        frozenset({'s "active"', 's "online"'}),
    ),
    (
        ("systemctl", "is-system-running"),
        frozenset({"initializing", "starting", "running", "degraded", "maintenance"}),
    ),
)


def _stopping() -> bool:
    """Whether the system is shutting down or this login session is closing, as logind
    and systemd say. Yes unless every one of them confirms nothing is stopping: a
    question whose command is missing, fails or takes too long can't confirm it, so a
    doubtful hangup is never a closed tab.
    """
    for command, settled in _QUESTIONS:
        try:
            answer = subprocess.run(
                command,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=_QUERY_TIMEOUT,
                check=False,
            ).stdout.strip()
        except (OSError, subprocess.SubprocessError):
            return True
        if answer not in settled:
            return True
    return False


@dataclass(slots=True)
class _Signals:
    """The hangup and terminate signals that reached this process, in the order they
    came.

    The first one ends the launch by raising `SystemExit` while `leaving` holds. Once
    the launch is ending, later ones are only remembered, so recording the ending isn't
    cut short.
    """

    received: list[int] = field(default_factory=list)
    leaving: bool = True

    def handle(self, signum: int, frame: FrameType | None) -> None:
        del frame
        self.received.append(signum)
        if self.leaving and len(self.received) == 1:
            self.leave()

    def leave(self) -> None:
        """Exit as the first signal asks, if one has arrived."""
        if self.received:
            raise SystemExit(128 + self.received[0])

    @property
    def hung_up(self) -> bool:
        return _HANGUP in self.received

    @property
    def terminated(self) -> bool:
        return any(signum != _HANGUP for signum in self.received)

    @property
    def first(self) -> int | None:
        return self.received[0] if self.received else None


@dataclass(slots=True)
class Lease:
    """A recorded TJ terminal: where its host starts and what TJ last saw of it.

    The terminal marks `started` once its native process exists, and keeps `status`, the
    host's exit status, when the host exited on its own. `session` is the native session
    the store has for this launch, once `bind` has recorded it.
    """

    launch: str
    directory: Path
    started: bool = False
    status: int | None = None
    session: UUID | None = None
    signals: _Signals = field(default_factory=_Signals)

    @contextmanager
    def catch_signals(self) -> Iterator[asyncio.Event]:
        """Take a hangup or terminate signal as an event, not as an exit.

        Otherwise the first one raises `SystemExit` wherever this process is running,
        which can cut off a bind that was about to record the session. Here it only
        sets the event, and the caller exits with `signals.leave()` once it has
        finished what it was doing. Run this inside the event loop. Windows's loop
        takes no signal handlers, so there a signal still exits at once.
        """
        arrived = asyncio.Event()
        with _loop_signals(self.signals, arrived):
            yield arrived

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
                else:
                    self.status = process.returncode

    def ending(
        self, signals: _Signals, terminal: _Terminal | None, *, settle: float
    ) -> Ending:
        """Decide how this launch ended, from what this process saw itself.

        Only a quit with the terminal still up, or a hangup that the terminal process
        outlived while nothing was stopping, is a close. After a hangup this waits up to
        `settle` seconds for the terminal process, writing nothing to the terminal.
        """
        if not self.started:
            return Ending.NOT_STARTED
        if signals.first not in {None, _HANGUP}:
            return Ending.TERMINATED
        if signals.hung_up or (terminal is not None and terminal.hung_up()):
            closed = (
                terminal is not None
                and terminal.outlives(settle)
                and not signals.terminated
                and not _stopping()
            )
            return Ending.TAB_CLOSED if closed else Ending.HANGUP
        return Ending.QUIT if self.status == 0 else Ending.CRASHED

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
        self.session = session


type _Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


@contextmanager
def _loop_signals(signals: _Signals, arrived: asyncio.Event) -> Iterator[None]:
    """Hand the hangup and terminate signals to the running event loop, which remembers
    them in `signals` and sets `arrived`, then return them to `signals.handle`.
    """
    if (
        sys.platform != "win32"
        and threading.current_thread() is threading.main_thread()
    ):
        loop = asyncio.get_running_loop()
        numbers = (signal.SIGHUP, signal.SIGTERM)

        def note(number: int) -> None:
            signals.received.append(number)
            arrived.set()

        for number in numbers:
            loop.add_signal_handler(number, note, number)
        try:
            yield
        finally:
            for number in numbers:
                loop.remove_signal_handler(number)
                signal.signal(number, signals.handle)
    else:
        yield


@contextmanager
def _orderly_exit(signals: _Signals) -> Iterator[_Signals]:
    """Turn a closed tab or a terminate request into an exit that still ends the launch,
    and remember which signals arrived until the ending is recorded.

    Otherwise the launch would look still open, and a later resume could not tell that
    this terminal was what last held the session.
    """
    previous: dict[int, _Handler] = {}
    if threading.current_thread() is threading.main_thread():
        for name in ("SIGHUP", "SIGTERM", "SIGBREAK"):
            number = getattr(signal, name, None)
            if isinstance(number, int):
                previous[number] = signal.signal(number, signals.handle)
    try:
        yield signals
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
    settle: float = _SETTLE,
) -> Iterator[Lease]:
    """Record this terminal before the native host starts; end it when the host exits.

    With `directory`, a new session starts there. Otherwise `session` resumes in the
    directory its native host recorded. The store refuses a session that another live TJ
    terminal or native process still has open, and a recorded directory that no longer
    exists, before anything is launched. The ending records how the launch ended,
    waiting up to `settle` seconds after a hangup to tell a closed tab from a stop.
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
    held = Lease(launch, Path(opened["directory"]))
    with _terminal() as terminal, _orderly_exit(held.signals) as signals:
        try:
            yield held
        finally:
            signals.leaving = False
            # A terminal refused before its host started must not count as managing it.
            ending = held.ending(signals, terminal, settle=settle)
            watch.call(
                "sessions",
                "end",
                "--launch-id",
                launch,
                "--reason",
                ending.value,
                capture=True,
            )
