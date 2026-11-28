"""The native session and invocation prepared for a terminal handoff."""

from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

ROUTING_POLICY = (
    "Follow the user's requested action and recipient. For discussion or drafting, "
    "answer or draft without launching work. Keep dependent work and decisions that "
    "need this conversation's context here. Use an available native subagent for "
    "bounded, separable research, review or implementation. Give it a clear scope "
    "and integrate its result here. For an independent assignment that needs its "
    "own session and durable ownership, use TJ's handoff tool. Pass the requested "
    "Claude or Codex host and the assignment, including the item when already "
    "tracked. Ask which host only when the destination is unclear. Carry out "
    "authorized work without asking again. Report a handoff as accepted only "
    "after TJ records the recipient's receipt."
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
