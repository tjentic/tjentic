"""The native session and invocation prepared for a terminal handoff."""

from dataclasses import dataclass
from pathlib import Path
from uuid import UUID


@dataclass(frozen=True, slots=True)
class ModelSettings:
    model: str
    effort: str


@dataclass(frozen=True, slots=True)
class RecipientLaunch:
    session: UUID
    directory: Path
    history_location: Path
    settings: ModelSettings
    arguments: tuple[str, ...]
