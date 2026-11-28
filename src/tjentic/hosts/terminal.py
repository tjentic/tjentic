"""Select the session host for a managed launch or a terminal handoff."""

from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol, Self
from uuid import UUID

from tjentic.errors import HostUnavailableError, SessionNotFoundError, TjenticError
from tjentic.hosts.claude import terminal as claude
from tjentic.hosts.codex import terminal as codex
from tjentic.hosts.host import Host
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch


class Terminal(Protocol):
    HOST: Host

    def caller(self, pinned: UUID | None, metadata: object) -> UUID: ...

    def options(self, watch: Watch, directory: Path, session: UUID) -> list[str]: ...

    async def session_directory(
        self,
        identity: UUID,
        root: Path,
        command: Callable[[Host], Sequence[str]],
        environment: Mapping[str, str],
    ) -> Path: ...

    def history_path(self, location: Path, identity: UUID, root: Path) -> Path | None:
        """Locate the recipient transcript as the native host writes it."""
        ...

    def launch(
        self,
        command: Sequence[str],
        session_id: UUID | None,
        environment: Mapping[str, str],
        *,
        watch: Watch,
    ) -> int: ...

    async def recipient(
        self,
        command: Sequence[str],
        root: Path,
        name: str,
        settings: ModelSettings,
        assignment: str,
        receiver: str | None,
        requested: str | None,
        environment: Mapping[str, str],
    ) -> RecipientLaunch: ...


_TERMINALS: tuple[Terminal, ...] = (claude, codex)
NATIVE: Mapping[Host, Terminal] = {adapter.HOST: adapter for adapter in _TERMINALS}


@dataclass(frozen=True, slots=True)
class SessionLocation:
    host: Host
    directory: Path

    @classmethod
    async def locate(
        cls,
        identity: UUID,
        host: Host | None,
        root: Path,
        command: Callable[[Host], Sequence[str]],
        environment: Mapping[str, str],
    ) -> Self:
        if host is not None:
            directory = await NATIVE[host].session_directory(
                identity, root, command, environment
            )
            return cls(host, directory)
        matches = []
        for candidate, adapter in NATIVE.items():
            try:
                directory = await adapter.session_directory(
                    identity, root, command, environment
                )
            except (SessionNotFoundError, HostUnavailableError):
                continue
            except TjenticError as error:
                raise TjenticError(
                    f"{error} Identify the sender with --from-host."
                ) from error
            matches.append(cls(candidate, directory))
        if len(matches) != 1:
            raise TjenticError(
                f"No unique native sender matches {identity}. "
                "Identify it with --from-host."
            )
        return matches[0]
