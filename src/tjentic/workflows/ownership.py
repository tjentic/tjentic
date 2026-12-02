"""The items a session owns, and whether new work refers to them."""

import sqlite3
from collections.abc import Mapping, Sequence
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.references import (
    Reference,
    find_references,
    is_reference,
    mentions_reference,
)
from tjentic.tracker import github_repositories

OWN_ITEM = (
    "This session already owns {name}, so its work stays here: use a subagent for "
    "a part that needs a fresh context."
)
OWN_ITEM_SUCCESSOR = (
    OWN_ITEM
    + " Hand it to another session only when this session's context is spent, with "
    "--successor; this session then stops working on it."
)
MISSING_SESSION = "Run {command} from the session itself; its session ID is missing."

# A live item with a thread. A closed item, whose pull request merged, is finished.
# An item that a handoff created for a task, whose offers were all cancelled or
# declined without one accepted, never became anyone's work. Once any offer of it was
# accepted, a later cancelled offer leaves it with its owner.
_OWNED = """
SELECT * FROM items WHERE (thread=?1 OR (?1 IS NULL AND thread!=''))
AND phase!='closed'
AND NOT (
    id IN (SELECT item FROM offer_items)
    AND (SELECT state FROM transfers WHERE item=items.id ORDER BY rowid DESC LIMIT 1)
        = 'cancelled'
    AND NOT EXISTS (
        SELECT 1 FROM transfers WHERE item=items.id AND state='accepted'
    )
)
"""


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
    db: sqlite3.Connection,
    thread: str | None,
    root: Path,
    texts: Sequence[str],
    *,
    within_text: bool = True,
) -> list[sqlite3.Row]:
    """The live items that `thread` owns, in any worktree, that `texts` refer to.

    With no `thread`, any session's items. A text refers to an item by its exact name
    in this worktree, or by any spelling `tjentic.references` matches of the
    reference that is the item's name, resolving `#N` against the repositories each
    worktree's own tracker selects. A text may name a reference among other words,
    unless `within_text` is false, when only a text that is a reference counts.
    """
    named = [
        text
        for text in texts
        if (mentions_reference(text) if within_text else is_reference(text))
    ]
    mentioned: set[Reference] = set()
    if named:
        repositories = github_repositories(root)
        for text in named:
            mentioned |= find_references(text, repositories)
    owned = []
    rows: list[sqlite3.Row] = db.execute(_OWNED, (thread,)).fetchall()
    for row in rows:
        name: str = row["name"]
        spellings = (
            find_references(name, github_repositories(Path(row["worktree"])))
            if is_reference(name)
            else set()
        )
        if (row["worktree"] == str(root) and name in texts) or mentioned & spellings:
            owned.append(row)
    return owned
