"""The items a session owns, and whether new work refers to them."""

import sqlite3
from collections.abc import Mapping, Sequence
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.tracker import Reference, github_repositories, named_references, references

MISSING_SESSION = "Run {command} from the session itself; its session ID is missing."


def require_session_id(
    caller: str | None, environment: Mapping[str, str], command: str
) -> None:
    """Refuse a caller with no session ID that is running inside a client session.

    A shell has no session, but a session that removed its ID from the command's
    environment would look like one and skip the ownership checks.
    """
    if caller is None and Host.current(environment) is not None:
        raise TjenticError(MISSING_SESSION.format(command=command))


def owned_items_named(
    db: sqlite3.Connection, caller: str, root: Path, texts: Sequence[str]
) -> list[sqlite3.Row]:
    """The items `caller` owns, in any worktree, that `texts` refer to.

    A text refers to an item by its exact name in this worktree, or by any spelling of
    the tracker reference that is the item's name: the full URL, `OWNER/REPO#N`, or
    `#N` for the repository the item's own worktree selects. A text may name a
    reference among other words.
    """
    repositories = github_repositories(root)
    mentioned: set[Reference] = set()
    for text in texts:
        mentioned |= references(text, repositories)
    owned = []
    rows: list[sqlite3.Row] = db.execute(
        "SELECT * FROM items WHERE thread=?", (caller,)
    ).fetchall()
    for row in rows:
        spellings = named_references(
            row["name"], github_repositories(Path(row["worktree"]))
        )
        if (row["worktree"] == str(root) and row["name"] in texts) or (
            mentioned & spellings
        ):
            owned.append(row)
    return owned
