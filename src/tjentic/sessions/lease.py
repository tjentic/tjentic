"""A managed terminal's lease on its native session, held in TJ's session store."""

import json
import os
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID, uuid4

from tjentic.hosts.host import Host
from tjentic.watch.native import Watch


@dataclass(frozen=True, slots=True)
class Lease:
    """A recorded TJ terminal: where its host starts and whether TJ knew the session."""

    launch: str
    directory: Path
    previously_managed: bool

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
    opened = json.loads(watch.call(*arguments, capture=True))
    try:
        yield Lease(
            launch, Path(opened["directory"]), bool(opened["previously_managed"])
        )
    finally:
        watch.call("sessions", "end", "--launch-id", launch, capture=True)
