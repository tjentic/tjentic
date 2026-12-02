import hashlib
import json
import logging
import os
import re
import sqlite3
from collections.abc import Iterator
from contextlib import closing, contextmanager
from datetime import UTC, datetime
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.locking import exclusive
from tjentic.title import Title

_SCHEMA = Path(__file__).with_name("schema.sql").read_text(encoding="utf-8")
_UPDATE_COPY = re.compile(r"workflows\.sqlite3\.\d{8}T\d{6}Z\.[0-9a-f]{12}\.bak")
_UPDATE_COPIES_KEPT = 3
_log = logging.getLogger(__name__)


# Python-only: the Rust listener embeds schema.sql as its baseline, and its Diesel
# schema must match what it migrates. Until core step 8 moves handoffs to Rust, this
# table lives here. The first lists the items a handoff created for a new task, and
# the second holds the tab title the caller gave an untracked task.
_PYTHON_SCHEMA = """
CREATE TABLE IF NOT EXISTS offer_items(
    item TEXT PRIMARY KEY REFERENCES items(id)
);
CREATE TABLE IF NOT EXISTS item_titles(
    item TEXT PRIMARY KEY REFERENCES items(id),
    title TEXT NOT NULL
);
"""


@contextmanager
def database(path: Path) -> Iterator[sqlite3.Connection]:
    if not path.is_absolute():
        raise TjenticError("The workflow state directory must be absolute.")
    path.mkdir(parents=True, exist_ok=True, mode=0o700)
    db = sqlite3.connect(path / "workflows.sqlite3")
    try:
        db.row_factory = sqlite3.Row
        db.execute("PRAGMA foreign_keys=ON")
        db.executescript(_SCHEMA)
        if not any(
            column["name"] == "id" for column in db.execute("PRAGMA table_info(items)")
        ):
            with db:
                db.execute("BEGIN IMMEDIATE")
                columns = {
                    column["name"] for column in db.execute("PRAGMA table_info(items)")
                }
                if "id" not in columns:
                    upgrade = (
                        Path(__file__)
                        .with_name("item_ids.sql")
                        .read_text(encoding="utf-8")
                    )
                    for statement in upgrade.splitlines():
                        db.execute(statement)
        db.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS item_name_in_worktree "
            "ON items(worktree,name)"
        )
        db.executescript(_PYTHON_SCHEMA)
        yield db
    finally:
        db.close()


def preserve(state: Path, commit: str, now: datetime) -> None:
    """Copy the database before an update installs a build that may change its data.

    The copy is named for `now` and the first 12 characters of `commit`, the build that
    wrote the data, and only the three newest such copies are kept. The store's own
    `.vN.bak` copies are never touched. With no database yet, there is nothing to copy.
    """
    source = state / "workflows.sqlite3"
    if not source.is_file():
        return
    name = f"workflows.sqlite3.{now.astimezone(UTC):%Y%m%dT%H%M%SZ}.{commit[:12]}.bak"
    partial = state / f"{name}.partial"
    try:
        with closing(
            sqlite3.connect(f"{source.absolute().as_uri()}?mode=ro", uri=True)
        ) as db:
            version = db.execute("PRAGMA user_version").fetchone()[0]
            db.execute("VACUUM INTO ?", (str(partial),))
        with partial.open("rb") as written:
            os.fsync(written.fileno())
        with closing(sqlite3.connect(partial)) as copy:
            copied = copy.execute("PRAGMA user_version").fetchone()[0]
        if copied != version:
            raise TjenticError(f"the copy has schema version {copied}, not {version}")
        partial.replace(state / name)
    except (OSError, sqlite3.Error) as error:
        raise TjenticError(str(error)) from error
    finally:
        partial.unlink(missing_ok=True)
    _prune_update_copies(state)


def _prune_update_copies(state: Path) -> None:
    """Delete all but the newest update copies. The new copy stands without this."""
    try:
        copies = sorted(
            entry for entry in state.iterdir() if _UPDATE_COPY.fullmatch(entry.name)
        )
    except OSError as error:
        _log.warning("Could not list the workflow database copies: %s", error)
        return
    for old in copies[:-_UPDATE_COPIES_KEPT]:
        try:
            old.unlink(missing_ok=True)
        except OSError as error:
            _log.warning(
                "Could not remove the workflow database copy %s: %s", old, error
            )


@contextmanager
def claim(path: Path, name: str) -> Iterator[None]:
    """Serialize foreground changes to one item. The OS releases this lock on exit."""
    key = hashlib.sha256(name.encode()).hexdigest()
    with exclusive(
        path / f"{key}.lock", busy_message=f"Workflow item {name!r} is busy."
    ):
        yield


@contextmanager
def claim_item(path: Path, root: Path, name: str) -> Iterator[None]:
    with claim(path, json.dumps([str(root), name])):
        yield


def item(db: sqlite3.Connection, identity: str) -> sqlite3.Row:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM items WHERE id=?", (identity,)
    ).fetchone()
    if row is None:
        raise TjenticError(f"Unknown workflow item {identity!r}.")
    return row


def find_item(db: sqlite3.Connection, root: Path, name: str) -> sqlite3.Row | None:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM items WHERE worktree=? AND name=?", (str(root), name)
    ).fetchone()
    return row


def item_title(db: sqlite3.Connection, item_id: str) -> str | None:
    """The tab title stored with an untracked task, if it has one."""
    row = db.execute(
        "SELECT title FROM item_titles WHERE item=?", (item_id,)
    ).fetchone()
    return None if row is None else str(row["title"])


def save_item_title(db: sqlite3.Connection, item_id: str, title: Title) -> None:
    db.execute(
        "INSERT OR IGNORE INTO item_titles(item,title) VALUES(?,?)",
        (item_id, title.text),
    )


def latest_check(db: sqlite3.Connection, name: str) -> sqlite3.Row | None:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM checks WHERE item=? ORDER BY attempt DESC LIMIT 1", (name,)
    ).fetchone()
    return row
