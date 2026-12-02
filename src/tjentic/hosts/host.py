from __future__ import annotations

import os
import shutil
from collections.abc import Mapping
from enum import StrEnum
from pathlib import Path
from typing import Self
from uuid import UUID

from tjentic.errors import TjenticError


class Host(StrEnum):
    CODEX = ("codex", "Codex", "CODEX_THREAD_ID", "CODEX_HOME")
    CLAUDE = ("claude", "Claude Code", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CONFIG_DIR")

    session_variable: str
    profile_variable: str
    provider: str

    def __new__(cls, value: str, *metadata: str) -> Self:
        member = str.__new__(cls, value)
        member._value_ = value
        member.provider, member.session_variable, member.profile_variable = metadata
        return member

    def profile(self, environment: Mapping[str, str]) -> Path:
        return (
            Path(environment.get(self.profile_variable) or Path.home() / f".{self}")
            .expanduser()
            .resolve()
        )

    @classmethod
    def current(cls, environment: Mapping[str, str]) -> Host | None:
        """Identify the active native session, if the caller is inside one."""
        active: set[Host] = {
            host for host in cls if environment.get(host.session_variable)
        }
        if environment.get("CLAUDECODE") == "1":
            active.add(cls.CLAUDE)
        if len(active) < 2:
            return next(iter(active), None)
        # A TJ launcher identifies the inner host when a parent session ID survives.
        managed = environment.get("TJ_HOST")
        if managed in active:
            return cls(managed)
        raise TjenticError("Both Claude and Codex session markers are present.")

    def child_environment(
        self, inherited: Mapping[str, str], session: UUID | None = None
    ) -> dict[str, str]:
        """Start this host without a parent session's identity, marked as managed."""
        identities = {host.session_variable for host in Host} | {"CLAUDECODE"}
        child = {
            name: value for name, value in inherited.items() if name not in identities
        }
        if session is not None:
            child[self.session_variable] = str(session)
        child["TJ_HOST"] = self.value
        if self is Host.CLAUDE:
            # The tab keeps the title TJ gave it, which is also the session's name.
            child["CLAUDE_CODE_DISABLE_TERMINAL_TITLE"] = "1"
        return child

    def command(self) -> list[str]:
        executable = shutil.which(
            f"{self.value}.exe" if os.name == "nt" else self.value
        )
        if executable is None:
            raise TjenticError(
                f"Install the native {self.provider} CLI and make it available on PATH."
            )
        return [str(Path(executable).resolve())]
