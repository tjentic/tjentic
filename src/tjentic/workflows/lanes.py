import hashlib
import json
import sqlite3
import tomllib
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.sessions import claude, codex
from tjentic.sessions.codex import ModelSettings, OpenedSession


class Lane(StrEnum):
    L1 = "L1"
    L2 = "L2"
    L3 = "L3"
    L4 = "L4"
    L5 = "L5"
    L6 = "L6"


MISSING_LANE = (
    "A delegation needs --lane L1..L6 and --reason. "
    "Choose the lane with agent:lanes; TJ sets the model and effort."
)
UNRECORDED_LANE = (
    "This transfer has no recorded lane. "
    "Cancel it and hand off again with --lane and --reason."
)

_EFFORTS = {"none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"}
_CODEX_LANES = {
    "L1": ModelSettings(codex.Model.ASTRA, "xhigh"),
    "L2": ModelSettings(codex.Model.SOL, "xhigh"),
    "L3": ModelSettings(codex.Model.SOL, "high"),
    "L4": ModelSettings(codex.Model.TERRA, "high"),
    "L5": ModelSettings(codex.Model.LUNA, "high"),
    "L6": ModelSettings(codex.Model.LUNA, "medium"),
}
_CLAUDE_LANES = {
    "L1": ModelSettings(claude.Model.FABLE, "xhigh"),
    "L2": ModelSettings(claude.Model.OPUS, "xhigh"),
    "L3": ModelSettings(claude.Model.OPUS, "high"),
    "L4": ModelSettings(claude.Model.SONNET, "high"),
    "L5": ModelSettings(claude.Model.SONNET, "medium"),
    "L6": ModelSettings(claude.Model.SONNET, "low"),
}


@dataclass(frozen=True, slots=True)
class LaneChoice:
    """The lane and the reason the delegating agent stated."""

    lane: Lane
    reason: str

    @classmethod
    def stated(cls, lane: Lane | None, reason: str | None) -> Self | None:
        """The stated choice, or None when the lane or a non-blank reason is missing."""
        if lane is None or reason is None or not reason.strip():
            return None
        return cls(lane, reason.strip())


@dataclass(frozen=True, slots=True)
class LaneDecision:
    lane: str
    settings: ModelSettings
    reason: str
    input_hash: str


def broken_link(path: Path) -> Path | None:
    """The first of the path and the folders above it that links to nothing."""
    return next(
        (
            part
            for part in (path, *path.parents)
            if (part.is_symlink() or part.is_junction()) and not part.exists()
        ),
        None,
    )


def lanes_file(parent: Path) -> Path:
    """The lanes file in the settings folder, or the preview's when that one is absent.

    A preview path behind a broken link is returned too, so reading it refuses.
    """
    current = parent / "tjentic" / "lanes.toml"
    previous = parent / "tjterm" / "lanes.toml"
    if (
        broken_link(current) is None
        and not current.exists()
        and (previous.is_file() or broken_link(previous))
    ):
        return previous
    return current


def _presets(path: Path, provider: Host) -> dict[str, ModelSettings]:
    defaults = _CLAUDE_LANES if provider is Host.CLAUDE else _CODEX_LANES
    broken = broken_link(path)
    if broken is not None:
        raise TjenticError(f"{broken} is a broken link: fix or remove it.")
    try:
        with path.open("rb") as stream:
            doc = tomllib.load(stream)
    except FileNotFoundError:
        return defaults
    except tomllib.TOMLDecodeError as error:
        raise TjenticError(f"Invalid lane configuration in {path}: {error}") from error
    unknown = sorted(set(doc) - {host.value for host in Host})
    if unknown:
        raise TjenticError(
            f"Unknown table {unknown[0]!r} in {path}: use claude or codex."
        )
    host = doc.get(provider.value)
    if host is None:
        return defaults
    if not isinstance(host, dict):
        raise TjenticError(f"Add {provider} lanes L1 to L6 in {path}.")
    presets: dict[str, ModelSettings] = {}
    for lane in Lane:
        entry = host.get(lane)
        if not isinstance(entry, dict):
            raise TjenticError(f"Missing {provider} lane {lane} in {path}.")
        effort = entry.get("effort")
        if not isinstance(effort, str) or effort not in _EFFORTS:
            raise TjenticError(f"Invalid effort for {provider} lane {lane} in {path}.")
        try:
            model = (
                claude.Model(entry.get("tier", defaults[lane].model))
                if provider is Host.CLAUDE
                else codex.Model(entry.get("tier", defaults[lane].model))
            )
        except ValueError as error:
            raise TjenticError(
                f"Invalid model tier for {provider} lane {lane} in {path}."
            ) from error
        presets[lane] = ModelSettings(model, effort)
    return presets


def recorded(db: sqlite3.Connection, key: str) -> LaneDecision:
    row = db.execute("SELECT * FROM lane_decisions WHERE id=?", (key,)).fetchone()
    if row is None:
        raise TjenticError(f"Lane decision missing for {key}.")
    # An offer records its model family, which the launch resolves to a release.
    model = row["model"]
    if model in codex.Model:
        model = codex.Model(model)
    return LaneDecision(
        row["lane"],
        ModelSettings(model, row["effort"]),
        row["reason"],
        row["input_hash"],
    )


def record_launch(
    db: sqlite3.Connection,
    key: str,
    lane: LaneDecision,
    settings: ModelSettings,
    thread: str | None,
) -> None:
    db.execute(
        "INSERT INTO lane_decisions(id,lane,model,effort,reason,input_hash,thread) "
        "VALUES (?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET model=excluded.model, "
        "effort=excluded.effort, thread=excluded.thread",
        (
            key,
            lane.lane,
            settings.model,
            settings.effort,
            lane.reason,
            lane.input_hash,
            thread,
        ),
    )


def bind_launch(
    db: sqlite3.Connection, key: str, lane: LaneDecision, opened: OpenedSession
) -> None:
    record_launch(db, key, lane, opened.settings, str(opened.session.id))


def _input_hash(directory: Path, task: str, choice: LaneChoice) -> str:
    payload = json.dumps([str(directory), task, choice.lane, choice.reason])
    return hashlib.sha256(payload.encode()).hexdigest()


def select(
    db: sqlite3.Connection,
    key: str,
    choice: LaneChoice | None,
    directory: Path,
    task: str,
    config: Path,
    *,
    host: Host = Host.CODEX,
) -> LaneDecision:
    """Turn the stated lane into its model and effort, with no model call.

    A retry passes no choice and reuses the decision recorded for its key.
    """
    row = db.execute("SELECT * FROM lane_decisions WHERE id=?", (key,)).fetchone()
    if choice is None:
        if row is None:
            raise TjenticError(UNRECORDED_LANE)
        choice = LaneChoice(Lane(row["lane"]), row["reason"])
    source = _input_hash(directory, task, choice)
    if row is not None:
        if row["input_hash"] != source:
            raise TjenticError(
                "This pending lane decision belongs to a different assignment, "
                "lane or reason."
            )
        return recorded(db, key)
    return LaneDecision(
        choice.lane, _presets(config, host)[choice.lane], choice.reason, source
    )


def record_offer(
    db: sqlite3.Connection,
    key: str,
    choice: LaneChoice | None,
    directory: Path,
    task: str,
    config: Path,
    *,
    host: Host,
) -> None:
    """Record the stated lane with the offer, so a retry never needs it again.

    An offer that already has a decision keeps it, with its thread.
    """
    decided = db.execute("SELECT 1 FROM lane_decisions WHERE id=?", (key,)).fetchone()
    lane = select(db, key, choice, directory, task, config, host=host)
    if decided is None:
        record_launch(db, key, lane, lane.settings, None)
