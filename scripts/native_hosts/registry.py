"""Resolve each native fixture capability in the interpreter that exercises it."""

from collections.abc import Callable, Iterator
from dataclasses import dataclass
from enum import StrEnum
from importlib import import_module
from pathlib import Path
from subprocess import CompletedProcess
from typing import Protocol, cast


@dataclass(frozen=True, slots=True)
class Project:
    root: Path
    market: str
    plugin: str
    document: str
    rule: str

    @property
    def identity(self) -> str:
        return f"{self.plugin}@{self.market}"

    @property
    def rules(self) -> dict[str, str]:
        return {self.identity: self.rule}


@dataclass(frozen=True, slots=True)
class Damage:
    project: Path
    session: dict[str, str]
    diagnostic: str


type BlockedLaunch = Callable[[CompletedProcess[str]], None]


class Fixture(Protocol):
    name: str
    prompt_marker: str
    messages_field: str

    def configure(self, home: Path, url: str, env: dict[str, str]) -> None: ...

    def trust_projects(self, env: dict[str, str], *projects: Path) -> None: ...

    def select(
        self,
        case: Project,
        publisher: Path,
        url: str,
    ) -> None: ...

    def authorize(
        self,
        project: Path,
        env: dict[str, str],
        on_blocked: BlockedLaunch | None = None,
    ) -> bool: ...

    def profile_record(self, env: dict[str, str]) -> Path: ...

    def damage(
        self, first: Project, second: Project, env: dict[str, str]
    ) -> Damage: ...


type Commands = Iterator[tuple[str, Path, str, str | list[str]]]


class Publisher(Protocol):
    def selection(self, project: Path, env: dict[str, str]) -> list[str]: ...

    def commands(
        self, project: Path, enabled: set[str], env: dict[str, str]
    ) -> Commands: ...

    def prompt_rules(self, project: Path, env: dict[str, str]) -> dict[str, str]:
        """Each text `tj` puts in the session's prompt itself, by a name for it."""
        ...


class Client(StrEnum):
    CODEX = "codex"
    CLAUDE = "claude"

    def fixture(self) -> Fixture:
        # The loopback runner has PTY support. The wheel interpreter has TJentic.
        return cast(Fixture, import_module(f"native_hosts.{self}.fixture"))

    def publisher(self) -> Publisher:
        return cast(Publisher, import_module(f"native_hosts.{self}.publisher"))
