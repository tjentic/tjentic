import sqlite3
from collections.abc import Iterator
from pathlib import Path

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.sessions import claude, codex
from tjentic.sessions.codex import ModelSettings
from tjentic.workflows.lanes import (
    UNRECORDED_LANE,
    Lane,
    LaneChoice,
    lanes_file,
    record_launch,
    record_offer,
    recorded,
    select,
)
from tjentic.workflows.store import database

CHOICE = LaneChoice(Lane.L4, "Specific scope.")
# Each lane has a distinct effort so a lookup of the wrong lane cannot pass.
PRESETS = [
    (Host.CLAUDE, Lane.L1, claude.Model.FABLE, "xhigh"),
    (Host.CLAUDE, Lane.L2, claude.Model.OPUS, "high"),
    (Host.CLAUDE, Lane.L3, claude.Model.OPUS, "medium"),
    (Host.CLAUDE, Lane.L4, claude.Model.SONNET, "low"),
    (Host.CLAUDE, Lane.L5, claude.Model.SONNET, "minimal"),
    (Host.CLAUDE, Lane.L6, claude.Model.SONNET, "none"),
    (Host.CODEX, Lane.L1, codex.Model.ASTRA, "xhigh"),
    (Host.CODEX, Lane.L2, codex.Model.SOL, "high"),
    (Host.CODEX, Lane.L3, codex.Model.SOL, "medium"),
    (Host.CODEX, Lane.L4, codex.Model.TERRA, "low"),
    (Host.CODEX, Lane.L5, codex.Model.LUNA, "minimal"),
    (Host.CODEX, Lane.L6, codex.Model.LUNA, "none"),
]


@pytest.fixture
def config(tmp_path: Path) -> Path:
    """A lanes file that sets each preset's effort."""
    path = tmp_path / "lanes.toml"
    path.write_text(
        "".join(
            f'[{host.value}.{lane}]\neffort="{effort}"\n'
            for host, lane, _, effort in PRESETS
        ),
        encoding="utf-8",
    )
    return path


@pytest.fixture
def db(tmp_path: Path) -> Iterator[sqlite3.Connection]:
    with database(tmp_path / "state") as connection:
        yield connection


@pytest.fixture(autouse=True)
def no_model_call(monkeypatch: pytest.MonkeyPatch) -> None:
    """Selecting a lane is a lookup, so any attempt to reach a client fails."""

    def refuse(*_args: object, **_kwargs: object) -> None:
        raise AssertionError("Selecting a lane must not call a model.")

    monkeypatch.setattr(codex, "connect", refuse)
    monkeypatch.setattr("asyncio.create_subprocess_exec", refuse)


@pytest.mark.parametrize(("host", "lane", "model", "effort"), PRESETS)
def test_select_maps_each_lane_to_its_preset_for_each_host(
    db: sqlite3.Connection,
    config: Path,
    tmp_path: Path,
    host: Host,
    lane: Lane,
    model: claude.Model | codex.Model,
    effort: str,
) -> None:
    decision = select(
        db, "key", LaneChoice(lane, "Because."), tmp_path, "Task", config, host=host
    )
    assert decision.lane == lane
    assert decision.reason == "Because."
    assert decision.settings == ModelSettings(model, effort)


BUILT_IN = [
    (Host.CLAUDE, Lane.L1, claude.Model.FABLE, "xhigh"),
    (Host.CLAUDE, Lane.L2, claude.Model.OPUS, "xhigh"),
    (Host.CLAUDE, Lane.L3, claude.Model.OPUS, "high"),
    (Host.CLAUDE, Lane.L4, claude.Model.SONNET, "high"),
    (Host.CLAUDE, Lane.L5, claude.Model.SONNET, "medium"),
    (Host.CLAUDE, Lane.L6, claude.Model.SONNET, "low"),
    (Host.CODEX, Lane.L1, codex.Model.ASTRA, "xhigh"),
    (Host.CODEX, Lane.L2, codex.Model.SOL, "xhigh"),
    (Host.CODEX, Lane.L3, codex.Model.SOL, "high"),
    (Host.CODEX, Lane.L4, codex.Model.TERRA, "high"),
    (Host.CODEX, Lane.L5, codex.Model.LUNA, "high"),
    (Host.CODEX, Lane.L6, codex.Model.LUNA, "medium"),
]


@pytest.mark.parametrize(("host", "lane", "model", "effort"), BUILT_IN)
def test_select_uses_the_built_in_lanes_when_no_file_names_them(
    db: sqlite3.Connection,
    tmp_path: Path,
    host: Host,
    lane: Lane,
    model: claude.Model | codex.Model,
    effort: str,
) -> None:
    decision = select(
        db,
        "key",
        LaneChoice(lane, "Because."),
        tmp_path,
        "Task",
        tmp_path / "none.toml",
        host=host,
    )
    assert decision.settings == ModelSettings(model, effort)


def test_select_uses_the_built_in_codex_lanes_when_the_file_has_no_codex_table(
    db: sqlite3.Connection, tmp_path: Path
) -> None:
    path = tmp_path / "lanes.toml"
    path.write_text('[claude.L4]\neffort="low"\n', encoding="utf-8")
    decision = select(db, "key", CHOICE, tmp_path, "Task", path, host=Host.CODEX)
    assert decision.settings == ModelSettings(codex.Model.TERRA, "high")


@pytest.mark.parametrize("text", ['[Codex.L1]\neffort="low"\n', "lanes = 1\n"])
def test_select_refuses_an_unknown_table(
    db: sqlite3.Connection, tmp_path: Path, text: str
) -> None:
    path = tmp_path / "lanes.toml"
    path.write_text(text, encoding="utf-8")
    with pytest.raises(TjenticError, match="Unknown table"):
        select(db, "key", CHOICE, tmp_path, "Task", path, host=Host.CODEX)


def test_select_refuses_a_broken_link(db: sqlite3.Connection, tmp_path: Path) -> None:
    path = tmp_path / "lanes.toml"
    path.symlink_to(tmp_path / "gone.toml")
    with pytest.raises(TjenticError, match="broken link"):
        select(db, "key", CHOICE, tmp_path, "Task", path, host=Host.CODEX)


def test_select_refuses_a_broken_folder_link(
    db: sqlite3.Connection, tmp_path: Path
) -> None:
    folder = tmp_path / "tjentic"
    folder.symlink_to(tmp_path / "moved")
    with pytest.raises(TjenticError, match="broken link"):
        select(
            db, "key", CHOICE, tmp_path, "Task", folder / "lanes.toml", host=Host.CODEX
        )


def test_lanes_file_points_at_a_broken_preview_link_only_when_needed(
    tmp_path: Path,
) -> None:
    (tmp_path / "tjterm").symlink_to(tmp_path / "moved")
    assert lanes_file(tmp_path) == tmp_path / "tjterm" / "lanes.toml"
    current = tmp_path / "tjentic" / "lanes.toml"
    current.parent.mkdir()
    current.write_text("", encoding="utf-8")
    assert lanes_file(tmp_path) == current


def test_lanes_file_keeps_a_broken_current_link_over_the_preview(
    tmp_path: Path,
) -> None:
    (tmp_path / "tjentic").symlink_to(tmp_path / "moved")
    preview = tmp_path / "tjterm" / "lanes.toml"
    preview.parent.mkdir()
    preview.write_text("", encoding="utf-8")
    assert lanes_file(tmp_path) == tmp_path / "tjentic" / "lanes.toml"


def test_select_records_nothing_until_the_launch_does(
    db: sqlite3.Connection, config: Path, tmp_path: Path
) -> None:
    decision = select(db, "key", CHOICE, tmp_path, "Task", config)
    assert db.execute("SELECT count(*) FROM lane_decisions").fetchone()[0] == 0
    record_launch(db, "key", decision, decision.settings, "thread")
    saved = db.execute("SELECT * FROM lane_decisions WHERE id='key'").fetchone()
    assert (saved["lane"], saved["model"], saved["effort"]) == (
        "L4",
        decision.settings.model,
        "low",
    )
    assert (saved["reason"], saved["thread"]) == ("Specific scope.", "thread")
    assert saved["input_hash"] == decision.input_hash


def test_select_reuses_the_recorded_decision_on_retry(
    db: sqlite3.Connection, config: Path, tmp_path: Path
) -> None:
    first = select(db, "key", CHOICE, tmp_path, "Task", config)
    record_launch(db, "key", first, first.settings, None)
    config.unlink()
    assert select(db, "key", None, tmp_path, "Task", config) == first
    assert select(db, "key", CHOICE, tmp_path, "Task", config) == recorded(db, "key")


@pytest.mark.parametrize(
    "stated",
    [LaneChoice(Lane.L1, "Specific scope."), LaneChoice(Lane.L4, "Another reason.")],
)
def test_select_refuses_a_retry_with_a_different_lane_or_reason(
    db: sqlite3.Connection, config: Path, tmp_path: Path, stated: LaneChoice
) -> None:
    first = select(db, "key", CHOICE, tmp_path, "Task", config)
    record_launch(db, "key", first, first.settings, None)
    with pytest.raises(TjenticError, match="different assignment, lane or reason"):
        select(db, "key", stated, tmp_path, "Task", config)
    assert recorded(db, "key").lane == "L4"


@pytest.mark.parametrize(
    ("directory", "task"), [("other", "Task"), ("repo", "A different task")]
)
def test_select_refuses_a_decision_that_belongs_to_a_different_assignment(
    db: sqlite3.Connection, config: Path, tmp_path: Path, directory: str, task: str
) -> None:
    first = select(db, "key", CHOICE, tmp_path / "repo", "Task", config)
    record_launch(db, "key", first, first.settings, None)
    with pytest.raises(TjenticError, match="different assignment"):
        select(db, "key", None, tmp_path / directory, task, config)


def test_select_refuses_a_retry_that_has_no_recorded_decision(
    db: sqlite3.Connection, config: Path, tmp_path: Path
) -> None:
    with pytest.raises(TjenticError, match=UNRECORDED_LANE):
        select(db, "key", None, tmp_path, "Task", config)


@pytest.mark.parametrize(
    ("lane", "reason"),
    [(None, "Why."), (Lane.L4, None), (Lane.L4, ""), (Lane.L4, "  ")],
)
def test_stated_refuses_a_missing_lane_or_blank_reason(
    lane: Lane | None, reason: str | None
) -> None:
    assert LaneChoice.stated(lane, reason) is None


def test_stated_trims_the_reason() -> None:
    assert LaneChoice.stated(Lane.L2, "  Why.  ") == LaneChoice(Lane.L2, "Why.")


def test_record_offer_records_once_and_keeps_the_launched_thread(
    db: sqlite3.Connection, config: Path, tmp_path: Path
) -> None:
    record_offer(db, "key", CHOICE, tmp_path, "Task", config, host=Host.CODEX)
    pending = db.execute("SELECT * FROM lane_decisions WHERE id='key'").fetchone()
    assert (pending["lane"], pending["thread"]) == ("L4", None)
    assert recorded(db, "key").settings == ModelSettings(codex.Model.TERRA, "low")
    launched = ModelSettings("gpt-6.1-terra", "low")
    record_launch(db, "key", recorded(db, "key"), launched, "thread")
    record_offer(db, "key", CHOICE, tmp_path, "Task", config, host=Host.CODEX)
    saved = db.execute("SELECT * FROM lane_decisions WHERE id='key'").fetchone()
    assert (saved["model"], saved["thread"]) == ("gpt-6.1-terra", "thread")


def test_record_offer_refuses_a_different_lane_and_changes_nothing(
    db: sqlite3.Connection, config: Path, tmp_path: Path
) -> None:
    record_offer(db, "key", CHOICE, tmp_path, "Task", config, host=Host.CODEX)
    with pytest.raises(TjenticError, match="different assignment"):
        record_offer(
            db,
            "key",
            LaneChoice(Lane.L1, "Specific scope."),
            tmp_path,
            "Task",
            config,
            host=Host.CODEX,
        )
    assert recorded(db, "key").lane == "L4"
