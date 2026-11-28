"""Resolve each native fixture capability in the interpreter that exercises it."""

from collections.abc import Iterator
from dataclasses import dataclass
from enum import StrEnum
from importlib import import_module
from pathlib import Path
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


class Fixture(Protocol):
    name: str

    def configure(self, home: Path, url: str, env: dict[str, str]) -> None: ...

    def trust_projects(self, env: dict[str, str], *projects: Path) -> None: ...

    def select(
        self,
        case: Project,
        publisher: Path,
        external_url: str | None,
    ) -> None: ...

    def authorize(self, project: Path, env: dict[str, str]) -> bool: ...

    def profile_record(self, env: dict[str, str]) -> Path: ...

    def prompt_command(self, prompt: str) -> list[str]: ...

    def damage(
        self, first: Project, second: Project, env: dict[str, str]
    ) -> Damage: ...


type Commands = Iterator[tuple[str, Path, str, str | list[str]]]


class Publisher(Protocol):
    def selection(self, project: Path, env: dict[str, str]) -> list[str]: ...

    def commands(
        self, project: Path, enabled: set[str], env: dict[str, str]
    ) -> Commands: ...


class Client(StrEnum):
    CODEX = "codex"
    CLAUDE = "claude"

    def fixture(self) -> Fixture:
        # The loopback runner has PTY support. The wheel interpreter has TJentic.
        return cast(Fixture, import_module(f"native_hosts.{self}.fixture"))

    def publisher(self) -> Publisher:
        return cast(Publisher, import_module(f"native_hosts.{self}.publisher"))
