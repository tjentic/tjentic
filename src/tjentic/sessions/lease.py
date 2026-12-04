"""A managed terminal's lease on its native session, held in TJ's session store."""

import json
import os
import signal
import subprocess
import threading
from collections.abc import Callable, Iterator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from types import FrameType
from uuid import UUID, uuid4

from tjentic.hosts.host import Host
from tjentic.watch.native import Watch


@dataclass(slots=True)
class Lease:
    """A recorded TJ terminal: where its host starts and what TJ last saw of it.

    `title` is the one TJ gave the session's tab, kept from the launch that gave it.
    The terminal marks `started` once its native process exists.
    """

    launch: str
    directory: Path
    title: str | None = None
    started: bool = False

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


type _Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


def _leave(signum: int, frame: FrameType | None) -> None:
    raise SystemExit(128 + signum)


@contextmanager
def _orderly_exit() -> Iterator[None]:
    """Turn a closed tab or a terminate request into an exit that still ends the launch.

    Otherwise the launch would look still open, and a later resume could not tell that
    this terminal was what last held the session.
    """
    previous: dict[int, _Handler] = {}
    if threading.current_thread() is threading.main_thread():
        for name in ("SIGHUP", "SIGTERM", "SIGBREAK"):
            number = getattr(signal, name, None)
            if isinstance(number, int):
                previous[number] = signal.signal(number, _leave)
    try:
        yield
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
    title: str | None = None,
) -> Iterator[Lease]:
    """Record this terminal before the native host starts; end it when the host exits.

    With `directory`, a new session starts there. Otherwise `session` resumes in the
    directory its native host recorded. The store refuses a session that another live
    TJ terminal or native process still has open, and a recorded directory that no
    longer exists, before anything is launched.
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
    if title is not None:
        arguments.append(f"--title={title}")
    opened = json.loads(watch.call(*arguments, capture=True))
    recorded = opened["session"]
    held = Lease(
        launch, Path(opened["directory"]), recorded["title"] if recorded else None
    )
    try:
        with _orderly_exit():
            yield held
    finally:
        # A terminal refused before its host started must not count as managing it.
        reason = "closed" if held.started else "not-started"
        watch.call(
            "sessions", "end", "--launch-id", launch, "--reason", reason, capture=True
        )
