import sqlite3
from contextlib import closing
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest
from fake_install import Rig, posix, write_database

from tjentic.errors import TjenticError
from tjentic.workflows.store import claim, database, find_item


def test_claim_releases_item_without_blocking_independent_work(tmp_path: Path) -> None:
    with (
        claim(tmp_path, "widgets"),
        claim(tmp_path, "other"),
        pytest.raises(TjenticError, match="busy"),
        claim(tmp_path, "widgets"),
    ):
        pytest.fail("same item had two foreground workers")
    with claim(tmp_path, "widgets"):
        pass


def test_database_upgrades_existing_items_without_losing_transfer_links(
    tmp_path: Path,
) -> None:
    filename = tmp_path / "workflows.sqlite3"
    with sqlite3.connect(filename) as old:
        old.executescript("""
            CREATE TABLE items(
                name TEXT PRIMARY KEY, thread TEXT NOT NULL, directory TEXT NOT NULL,
                worktree TEXT NOT NULL, git_dir TEXT NOT NULL, command TEXT NOT NULL,
                phase TEXT NOT NULL, hold TEXT, last_error TEXT
            );
            CREATE TABLE old_link(
                transfer TEXT PRIMARY KEY, item REFERENCES items(name)
            );
        """)
        old.execute(
            "INSERT INTO items VALUES('task','owner',? ,?,?,'[]','assigned',NULL,NULL)",
            (str(tmp_path), str(tmp_path), str(tmp_path / ".git")),
        )
        old.execute("INSERT INTO old_link VALUES('saved','task')")
    old.close()
    with database(tmp_path) as current:
        row = find_item(current, tmp_path, "task")
        assert row is not None
        assert row["id"] == "task" and row["thread"] == "owner"
        assert current.execute("SELECT item FROM old_link").fetchone()["item"] == "task"
        assert not current.execute("PRAGMA foreign_key_check").fetchall()


def copies(state: Path) -> list[str]:
    return sorted(path.name for path in state.glob("workflows.sqlite3.2*.bak"))


@posix
def test_database_is_copied_before_an_update(rig: Rig) -> None:
    write_database(rig.state, rows=4)
    store_copy = rig.state / "workflows.sqlite3.v3.bak"
    store_copy.write_bytes(b"the store's own copy")
    start = datetime(2026, 12, 1, 14, 30, 5, tzinfo=UTC)
    builds = [rig.first]

    for hour in range(4):
        builds.append(rig.advance())
        rig.require(start + timedelta(hours=hour))
        if hour == 0:
            (call,) = rig.uv_calls()
            name = f"workflows.sqlite3.20261201T143005Z.{rig.first[:12]}.bak"
            assert call["copies"] == [name]
            with closing(sqlite3.connect(rig.state / name)) as saved:
                assert saved.execute("SELECT count(*) FROM marks").fetchone() == (4,)
                assert saved.execute("PRAGMA user_version").fetchone() == (3,)

    assert copies(rig.state) == [
        f"workflows.sqlite3.{(start + timedelta(hours=hour)):%Y%m%dT%H%M%SZ}"
        f".{builds[hour][:12]}.bak"
        for hour in (1, 2, 3)
    ]
    assert store_copy.read_bytes() == b"the store's own copy"


@posix
def test_copy_finds_the_older_state_folder(rig: Rig) -> None:
    older = rig.state.parent / "tjterm"
    write_database(older, rows=1)
    rig.advance()

    assert rig.run("claude") is None

    assert len(copies(older)) == 1
    assert not rig.state.exists()


def test_the_python_only_offer_table_stays_out_of_the_shared_schema(
    tmp_path: Path,
) -> None:
    # The Rust listener embeds schema.sql as its baseline and checks its own schema.
    shared = (Path(__file__).parents[1] / "src/tjentic/workflows/schema.sql").read_text(
        encoding="utf-8"
    )
    assert "offer_items" not in shared
    with database(tmp_path) as db:
        table = db.execute("SELECT 1 FROM sqlite_master WHERE name='offer_items'")
        assert table.fetchone() is not None
        assert db.execute("SELECT COUNT(*) FROM offer_items").fetchone()[0] == 0
