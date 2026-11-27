import argparse
import asyncio
import sqlite3
import subprocess
from datetime import UTC, datetime
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import pytest

from tjterm.errors import TjtermError
from tjterm.sessions.codex import Codex, Model, ModelSettings, Session
from tjterm.workflows.handoff import dispatch, offer, transfer
from tjterm.workflows.store import database, item

SENDER = "019a0000-0000-7000-8000-000000000001"
RECEIVER = UUID("019a0000-0000-7000-8000-000000000002")


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("accept", [True, False])
def test_retry_reconciles_the_receiver_reply_and_only_moves_one_item(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, accept: bool
) -> None:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    host = AsyncMock(spec=Codex)
    host.create.return_value = Session(
        RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC)
    )
    host.model.return_value = "gpt-6.2-sol"
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjterm.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjterm.workflows.lanes.codex.connect", connection)
    config = tmp_path / "tjterm"
    config.mkdir()
    presets = config / "lanes.toml"
    presets.write_text(
        "".join(
            f'[codex.L{lane}]\ntier="sol"\nmodel="gpt-6.1-sol"\neffort="low"\n'
            for lane in range(1, 7)
        ),
        encoding="utf-8",
    )
    assessment = AsyncMock(
        return_value='{"kind":"implementation","reason":"Needs code judgment."}'
    )
    monkeypatch.setattr("tjterm.workflows.lanes._classify", assessment)
    args = argparse.Namespace(to=None, next="Review the repaired file.")
    with database(tmp_path / "state") as db:
        with db:
            for name in ("X", "Y"):
                db.execute(
                    "INSERT INTO items VALUES(?,?,?,?,?,'[]','assigned',NULL,NULL)",
                    (name, SENDER, str(repo), str(repo), str(repo / ".git")),
                )
        request = offer(db, item(db, "X"), args, SENDER)
        identity = request["id"]
        reply = f"TJ ACCEPT {identity}" if accept else "Need the review criteria first."
        host.received.return_value = reply
        db.execute("""
            CREATE TRIGGER cut_power BEFORE UPDATE OF state ON deliveries
            WHEN NEW.state='done' BEGIN SELECT RAISE(ABORT,'interrupt receipt'); END
        """)
        with pytest.raises(sqlite3.IntegrityError, match="interrupt receipt"):
            asyncio.run(dispatch(db, ["codex"], request, presets))
        assert item(db, "X")["thread"] == SENDER
        assert transfer(db, identity)["state"] == "offered"
        assert transfer(db, identity)["receiver"] == str(RECEIVER)

        presets.unlink()
        db.execute("DROP TRIGGER cut_power")
        for _ in range(2):
            asyncio.run(dispatch(db, ["codex"], transfer(db, identity), presets))
        assessment.assert_awaited_once_with(
            ["codex"], repo, args.next, ModelSettings("gpt-6.2-sol", "low")
        )
        assert [call.args for call in host.model.await_args_list] == [
            (Model.SOL,),
            (Model.SOL,),
        ]
        selected = ModelSettings("gpt-6.2-sol", "low")
        host.create.assert_awaited_once_with(repo, selected)
        offer_delivery = db.execute(
            "SELECT prompt FROM deliveries WHERE id=?", (identity,)
        ).fetchone()
        host.send.assert_awaited_once_with(
            RECEIVER, identity, offer_delivery["prompt"], selected
        )
        host.acquire.assert_awaited_once_with(RECEIVER, repo)
        final = transfer(db, identity)
        assert final["state"] == ("accepted" if accept else "declined")
        assert bool(final["action_delivery"]) is accept
        assert item(db, "X")["thread"] == (str(RECEIVER) if accept else SENDER)
        assert item(db, "Y")["thread"] == SENDER
        if accept:
            assert offer(db, item(db, "X"), args, SENDER)["id"] == identity
            with pytest.raises(TjtermError, match="does not own"):
                offer(
                    db,
                    item(db, "X"),
                    argparse.Namespace(to=None, next="Different"),
                    SENDER,
                )
