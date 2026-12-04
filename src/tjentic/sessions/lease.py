"""A managed terminal's lease on its native session, held in TJ's session store."""

import errno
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
from datetime import UTC, datetime
from enum import StrEnum
from pathlib import Path
from types import FrameType
from uuid import UUID, uuid4

import psutil

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.terminal import wait_for_key
from tjentic.watch.native import Watch

if sys.platform != "win32":
    import termios

# How long a hung-up launch waits to see whether its terminal process runs on, as it
# does when only its tab closed. A terminal that quits, as at a logout, is gone well
# within it.
_SETTLE = 3.0
# How long a client must run without exiting before its launch counts as started. A
# client that fails at once, as one refusing a session does, never picked a session up.
_CONFIRM = 3.0
# How long to wait for that record to finish once the client is gone.
_JOIN = 1.0
# How long each question to logind and systemd may take.
_QUERY_TIMEOUT = 1.0
# The one terminal program whose process TJ knows owns its tabs, by its process name.
_KITTY = "kitty"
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
    """The terminal a launch runs in: its device, and the Kitty process that owns it,
    when TJ found one.
    """

    device: int
    owner: psutil.Process | None

    def hung_up(self) -> bool:
        """Whether the terminal has hung up. A hung-up terminal refuses to report its
        settings with `EIO`, as a revoked one does on macOS, where `poll` reports
        nothing for a terminal. On Linux, polling it reports the hangup too.
        """
        hung_up = False
        if sys.platform != "win32":
            try:
                termios.tcgetattr(self.device)
            except termios.error as error:
                hung_up = error.args[0] in {errno.EIO, errno.ENXIO}
        if not hung_up and sys.platform == "linux":
            poller = select.poll()
            poller.register(self.device, 0)
            hung_up = any(event & select.POLLHUP for _, event in poller.poll(0))
        return hung_up

    def running(self) -> bool:
        """Whether the same terminal process still runs, rather than another that took
        its PID or one that has exited and waits only for its parent. Unknown or
        unreadable counts as gone.
        """
        if self.owner is None:
            return False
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


def _owner(session: int) -> psutil.Process | None:
    """The Kitty process that owns the terminal of `session`: the parent of the
    session's leader, as Kitty is of the shell in its tab. `None` off Linux, or when
    that parent isn't Kitty or can't be read. Another parent can be a helper that
    outlives the terminal, such as `flatpak-session-helper` or the systemd of
    `systemd-run --pty`.
    """
    kitty = None
    if sys.platform == "linux":
        try:
            parent = psutil.Process(session).ppid()
            owner = psutil.Process(parent) if parent else None
            if owner is not None and owner.name() == _KITTY:
                kitty = owner
        except (OSError, psutil.Error):
            kitty = None
    return kitty


@contextmanager
def _terminal() -> Iterator[_Terminal | None]:
    """The controlling terminal of this process and the Kitty process that owns it, if
    any. `None` on Windows, or when there is no terminal.
    """
    if sys.platform == "win32":
        yield None
    else:
        try:
            device = os.open("/dev/tty", os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
        except OSError:
            yield None
            return
        try:
            yield _Terminal(device, _owner(os.getsid(0)))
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


type _Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


@dataclass(slots=True)
class _Signals:
    """The hangup, terminate and interrupt signals that reached this process, in the
    order they came.

    The first one ends the launch while `leaving` holds, which starts once the launch
    can record its ending. An interrupt, a Ctrl+C, goes on to the handler it replaced,
    `interrupted`: Python's raises `KeyboardInterrupt` and `asyncio.run`'s cancels its
    task. Any other signal raises `SystemExit`. Before then, and once the launch is
    ending, they are only remembered, so recording the ending isn't cut short.
    """

    received: list[int] = field(default_factory=list)
    leaving: bool = False
    interrupted: _Handler = field(default=None, repr=False)

    def handle(self, signum: int, frame: FrameType | None) -> None:
        self.received.append(signum)
        if self.leaving and len(self.received) == 1:
            self._leave(signum, frame)

    def leave(self) -> None:
        """Let the first signal end the launch, as one that already came does now."""
        self.leaving = True
        if self.received:
            self._leave(self.received[0], None)

    def _leave(self, signum: int, frame: FrameType | None) -> None:
        if signum != signal.SIGINT:
            raise SystemExit(128 + signum)
        if callable(self.interrupted):
            self.interrupted(signum, frame)
        else:
            raise KeyboardInterrupt

    @property
    def hung_up(self) -> bool:
        return _HANGUP in self.received

    @property
    def terminated(self) -> bool:
        return any(signum != _HANGUP for signum in self.received)


@dataclass(frozen=True, slots=True)
class _Exit:
    """What the launcher had seen when its host exited on its own: the host's status,
    the signals received by then and whether the terminal had hung up.
    """

    status: int
    signals: _Signals
    hung_up: bool


@dataclass(slots=True)
class Lease:
    """A recorded TJ terminal: where its host starts and what TJ last saw of it.

    The terminal marks `started` once its native process exists. Once that process has
    run for a few seconds without exiting it records that in the store too, which is
    what `tj recover` waits for; a store that cannot take the record never ends the
    session. When the host exits on its own, it keeps what the launcher had seen at that
    moment, so whatever arrives while TJ finishes up, such as binding a new Codex
    thread, can't change the ending.
    """

    launch: str
    directory: Path
    watch: Watch
    signals: _Signals = field(repr=False)
    tty: _Terminal | None = field(repr=False)
    started: bool = False
    # Whether the store has the record that the client started, and when it was spawned,
    # which is the time it records.
    marked: bool = False
    spawned: datetime = field(default_factory=lambda: datetime.now(UTC))
    # When the launcher saw the client had exited.
    exited_at: datetime | None = None
    exit: _Exit | None = None

    @property
    def status(self) -> int | None:
        """The host's exit status, when it exited on its own."""
        return None if self.exit is None else self.exit.status

    @contextmanager
    def terminal(
        self, command: Sequence[str], environment: Mapping[str, str]
    ) -> Iterator[subprocess.Popen[bytes]]:
        """Start the host under this lease and reap it before releasing the session."""
        spawned = datetime.now(UTC)
        with subprocess.Popen(command, cwd=self.directory, env=environment) as process:
            self.started = True
            self.spawned = spawned
            leaving = threading.Event()
            confirming: threading.Thread | None = None
            try:
                # The launch has passed its standards check, and Codex's `acquire`
                # where it has one: only the client's own start is left to fail. The
                # thread starts in here, so a signal that arrives as it does still
                # stops the client.
                confirming = threading.Thread(
                    target=self._confirm, args=(process, leaving), daemon=True
                )
                confirming.start()
                yield process
            finally:
                leaving.set()
                if process.poll() is not None:
                    # What was seen as the client exited is what ends the launch,
                    # whatever arrives while the confirming thread, which may be
                    # waiting on a slow store, is waited for.
                    self.exit = _Exit(
                        process.returncode,
                        _Signals(list(self.signals.received), leaving=False),
                        self.tty is not None and self.tty.hung_up(),
                    )
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=2)
                    except subprocess.TimeoutExpired:
                        process.kill()
                # How long the client ran is this less when it was spawned, and not what
                # follows: the launcher's own teardown is no part of the client's run.
                self.exited_at = datetime.now(UTC)
                # A call that blocks is left to finish: the thread is a daemon. A signal
                # that arrives while waiting for it finds the client already stopped.
                if confirming is not None and confirming.is_alive():
                    confirming.join(timeout=_JOIN)

    def _confirm(
        self, process: subprocess.Popen[bytes], leaving: threading.Event
    ) -> None:
        """Record that the client started, once it has run on for a few seconds."""
        if leaving.wait(_CONFIRM) or process.poll() is not None:
            return
        try:
            self.watch.call(
                "sessions",
                "started",
                "--launch-id",
                self.launch,
                "--client-started-at",
                self.spawned.isoformat(),
                capture=True,
            )
        except (OSError, TjenticError):
            # Nothing is said: the client owns the screen. The session runs on, and the
            # start is recorded with the ending if the client exits first.
            return
        self.marked = True

    def ending(self, *, settle: float) -> Ending:
        """Decide how this launch ended, from what this process saw itself: what it had
        seen when the host exited, if the host exited on its own.

        Only a quit with the terminal still up, or a hangup of this launch's own
        terminal that its Kitty process outlived while nothing was stopping, is a close.
        A hangup signal alone isn't: a crashed shell or `kill -HUP` sends one while the
        tab stays open. After a hangup this waits up to `settle` seconds for
        the terminal process, writing nothing to the terminal. A terminate signal that
        arrives at any point before the decision, during that wait included, makes it
        `terminated`, as does TJ stopping the host itself, after an error or a Ctrl+C.
        """
        if not self.started:
            return Ending.NOT_STARTED
        if self.exit is None:
            signals = self.signals
            hung_up = self.tty is not None and self.tty.hung_up()
        else:
            signals, hung_up = self.exit.signals, self.exit.hung_up
        if signals.terminated:
            return Ending.TERMINATED
        if signals.hung_up or hung_up:
            closed = (
                hung_up
                and self.tty is not None
                and self.tty.outlives(settle)
                and not _stopping()
            )
            # As when a shutdown hangs up first and terminates next.
            if self.signals.terminated:
                return Ending.TERMINATED
            return Ending.TAB_CLOSED if closed else Ending.HANGUP
        if self.exit is None:
            return Ending.TERMINATED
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


@contextmanager
def _orderly_exit() -> Iterator[_Signals]:
    """Turn a closed tab, a terminate request or a Ctrl+C into an exit that still ends
    the launch, and remember which signals arrived until the ending is recorded.

    Otherwise the launch would look still open, and a later resume could not tell that
    this terminal was what last held the session.
    """
    signals = _Signals()
    previous: dict[int, _Handler] = {}
    if threading.current_thread() is threading.main_thread():
        for name in ("SIGHUP", "SIGTERM", "SIGBREAK"):
            number = getattr(signal, name, None)
            if isinstance(number, int):
                previous[number] = signal.signal(number, signals.handle)
        # A Ctrl+C reaches the client too, which can exit first, so it is remembered,
        # unless this process ignores it.
        interrupted = signal.getsignal(signal.SIGINT)
        if interrupted != signal.SIG_IGN:
            signals.interrupted = interrupted
            previous[signal.SIGINT] = signal.signal(signal.SIGINT, signals.handle)
    try:
        yield signals
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)


@contextmanager
def _uninterrupted() -> Iterator[None]:
    """Ignore Ctrl+C in this process, and in the commands it starts, until the block
    ends: a Ctrl+C reaches the whole terminal, the listener recording the ending too.
    """
    main = threading.current_thread() is threading.main_thread()
    previous = signal.signal(signal.SIGINT, signal.SIG_IGN) if main else None
    try:
        yield
    finally:
        if main:
            signal.signal(
                signal.SIGINT, signal.SIG_DFL if previous is None else previous
            )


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
    pause: bool = False,
) -> Iterator[Lease]:
    """Record this terminal before the native host starts; end it when the host exits.

    With `pause`, a host that was started and quit cleanly before it was confirmed as
    running waits for a key once the ending is recorded, so a tab with no shell behind
    it keeps what the host showed.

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
    with _terminal() as terminal, _orderly_exit() as signals:
        held: Lease | None = None
        try:
            signals.leave()
            held = Lease(launch, Path(opened["directory"]), watch, signals, terminal)
            yield held
        finally:
            signals.leaving = False
            # A terminal refused before its host started must not count as managing it.
            ending = Ending.NOT_STARTED if held is None else held.ending(settle=settle)
            end = ["sessions", "end", "--launch-id", launch, "--reason", ending.value]
            if held is not None and held.exited_at is not None:
                end.extend(["--ended-at", held.exited_at.isoformat()])
            with _uninterrupted():
                watch.call(*end, capture=True)
            if (
                pause
                and held is not None
                and held.started
                and not held.marked
                and ending is Ending.QUIT
            ):
                wait_for_key()
