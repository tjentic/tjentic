"""The native session and invocation prepared for a terminal handoff."""

from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

HANDOFF_HINT = (
    "When the user asks you to hand off work, run tj handoff 'TASK' --host HOST, "
    "or tj handoff ITEM --next 'ACTION' --host HOST for a tracked item. "
    "Use the requested recipient (claude or codex). Ask which host only if the "
    "destination is unclear. Continue the user's other work here. "
    "Retry an interrupted transfer with tj handoff --retry TRANSFER_ID."
)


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
