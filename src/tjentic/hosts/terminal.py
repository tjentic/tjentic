"""Select the session host for a managed launch or a terminal handoff."""

from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Protocol
from uuid import UUID

from tjentic.hosts.claude import terminal as claude
from tjentic.hosts.codex import terminal as codex
from tjentic.hosts.host import Host
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch


class Terminal(Protocol):
    HOST: Host

    def recipient_environment(
        self, environment: Mapping[str, str], session: UUID
    ) -> dict[str, str]: ...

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

    async def name_opened_tab(
        self,
        command: Sequence[str],
        session: UUID,
        title: str,
        environment: Mapping[str, str],
    ) -> None:
        """Name an existing recipient as its tab, if its launch arguments can't."""
        ...

    def check_recipient(
        self,
        command: Sequence[str],
        directory: Path,
        environment: Mapping[str, str],
    ) -> None:
        """Check, in the recipient's tab, that `command` may still open its session."""
        ...

    async def recipient(
        self,
        command: Sequence[str],
        root: Path,
        title: str,
        settings: ModelSettings,
        assignment: str,
        receiver: str | None,
        requested: str | None,
        environment: Mapping[str, str],
        watch: Watch,
    ) -> RecipientLaunch: ...


_TERMINALS: tuple[Terminal, ...] = (claude, codex)
NATIVE: Mapping[Host, Terminal] = {adapter.HOST: adapter for adapter in _TERMINALS}
