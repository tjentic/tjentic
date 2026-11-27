import sqlite3
from collections.abc import Sequence
from pathlib import Path
from uuid import UUID

from tjterm.errors import TjtermError
from tjterm.sessions.codex import connect


async def deliver(db: sqlite3.Connection, command: Sequence[str], delivery: str) -> str:
    row = db.execute("SELECT * FROM deliveries WHERE id=?", (delivery,)).fetchone()
    assert row is not None
    if row["state"] == "done":
        return str(row["reply"])
    identity = UUID(row["thread"])
    async with connect(command) as codex:
        await codex.acquire(identity, Path(row["directory"]))
        if row["state"] == "dispatching":
            reply = await codex.received(identity, row["prompt"])
            if reply is None:
                raise TjtermError(
                    "Delivery unconfirmed in native history. Inspect the bound thread."
                )
        else:
            with db:
                db.execute(
                    "UPDATE deliveries SET state='dispatching' WHERE id=?", (delivery,)
                )
            await codex.send(identity, delivery, row["prompt"])
            reply = await codex.received(identity, row["prompt"])
            if reply is None:
                raise TjtermError(
                    "Codex completed without a matching delivery receipt."
                )
        with db:
            db.execute(
                "UPDATE deliveries SET state='done', reply=? WHERE id=?",
                (reply, delivery),
            )
        return reply
