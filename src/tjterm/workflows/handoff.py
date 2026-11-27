import argparse
import json
import sqlite3
import sys
from collections.abc import Sequence
from pathlib import Path
from uuid import UUID, uuid4

from tjterm.errors import TjtermError
from tjterm.sessions.codex import connect
from tjterm.workflows.assignment import launch_assignment
from tjterm.workflows.checks import git, verify_tree
from tjterm.workflows.delivery import deliver_to
from tjterm.workflows.lanes import bind_launch, select
from tjterm.workflows.runner import bind
from tjterm.workflows.store import claim, database, item, latest_check


def transfer(db: sqlite3.Connection, identity: str) -> sqlite3.Row:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM transfers WHERE id=?", (identity,)
    ).fetchone()
    if row is None:
        raise TjtermError(f"Unknown transfer {identity}.")
    return row


def offer(
    db: sqlite3.Connection,
    row: sqlite3.Row,
    args: argparse.Namespace,
    caller: str | None,
) -> sqlite3.Row:
    target = str(args.to) if args.to else None
    last: sqlite3.Row | None = db.execute(
        "SELECT * FROM transfers WHERE item=? ORDER BY rowid DESC LIMIT 1",
        (row["name"],),
    ).fetchone()
    if (
        last
        and last["state"] in {"offered", "accepted"}
        and last["next_action"] == args.next
        and last["requested_thread"] == target
    ) and (caller is None or caller == last["sender"]):
        return last
    if caller is not None and caller != row["thread"]:
        raise TjtermError("This conversation does not own the named item.")
    if last and last["state"] == "offered":
        raise TjtermError(f"Item has an outstanding transfer {last['id']}.")
    if last and last["action_delivery"]:
        action = db.execute(
            "SELECT state FROM deliveries WHERE id=?", (last["action_delivery"],)
        ).fetchone()
        if action["state"] != "done":
            raise TjtermError(
                "The previous recipient's assignment is still outstanding."
            )
    if row["phase"] in {"implement", "deliver", "checking"}:
        raise TjtermError("Resolve the active phase before handing off the item.")
    if target == row["thread"]:
        raise TjtermError("The recipient already owns this item.")
    identity = str(uuid4())
    with db:
        db.execute(
            "INSERT INTO transfers(id,item,sender,requested_thread,next_action) "
            "VALUES(?,?,?,?,?)",
            (identity, row["name"], row["thread"], target, args.next),
        )
    return transfer(db, identity)


async def dispatch(
    db: sqlite3.Connection, command: Sequence[str], request: sqlite3.Row, config: Path
) -> None:
    if request["state"] != "offered":
        return
    identity = request["id"]
    row = item(db, request["item"])
    root = verify_tree(db, row)
    async with connect(command) as codex:
        delivery = db.execute(
            "SELECT * FROM deliveries WHERE id=?", (identity,)
        ).fetchone()
        opened = None
        lane = None
        if delivery is None or (
            request["requested_thread"] is None and delivery["state"] == "pending"
        ):
            if request["requested_thread"]:
                receiver = await codex.find(
                    UUID(request["requested_thread"]), workflow=True
                )
            else:
                lane = await select(
                    db, identity, command, root, request["next_action"], config
                )
                opened = await codex.create(
                    root, lane.settings.model, effort=lane.settings.effort
                )
                receiver = opened.session
            directory = receiver.directory.resolve()
            if Path(git(directory, "rev-parse", "--show-toplevel")).resolve() != root:
                raise TjtermError(
                    "The receiving conversation must be in the item's worktree."
                )
            check = latest_check(db, row["name"])
            summary = json.dumps(dict(check)) if check else "No check yet."
            prompt = (
                f"TJ handoff {identity}\nItem: {row['name']}\nWorktree: {root}\n"
                f"Sender: {request['sender']}\nLast check: {summary}\n"
                f"Next action: {request['next_action']}\n"
                f"To take ownership of this item, reply exactly TJ ACCEPT {identity}. "
                "Otherwise explain why you decline. Wait for acceptance."
            )
            with db:
                if opened is not None and lane is not None:
                    bind_launch(db, identity, lane, opened)
                db.execute(
                    "INSERT INTO deliveries(id,thread,directory,prompt) "
                    "VALUES(?,?,?,?) "
                    "ON CONFLICT(id) DO UPDATE SET thread=excluded.thread, "
                    "directory=excluded.directory",
                    (identity, str(receiver.id), str(directory), prompt),
                )
                db.execute(
                    "UPDATE transfers SET receiver=? WHERE id=?",
                    (str(receiver.id), identity),
                )
        reply = await deliver_to(db, codex, identity, new_thread=opened is not None)
    record_decision(db, request, reply)


def record_decision(db: sqlite3.Connection, request: sqlite3.Row, reply: str) -> None:
    identity = request["id"]
    name = request["item"]
    with db:
        if reply.strip() == f"TJ ACCEPT {identity}":
            cursor = db.execute(
                "UPDATE items SET thread=(SELECT thread FROM deliveries WHERE id=?), "
                "directory=(SELECT directory FROM deliveries WHERE id=?) "
                "WHERE name=? AND thread=?",
                (identity, identity, name, request["sender"]),
            )
            if cursor.rowcount != 1:
                raise TjtermError("Item ownership changed before acceptance.")
            action = str(uuid4())
            owner = item(db, name)
            prompt = (
                f"TJ assignment {action}\nTransfer {identity} accepted. "
                f"You own only item {name} in {owner['worktree']}.\n"
                f"Carry out this next action: {request['next_action']}\n"
                "Report the result here. This TJ session can hand off an item with "
                "tj handoff ITEM --next ACTION when requested."
            )
            db.execute(
                "INSERT INTO deliveries(id,thread,directory,prompt) VALUES(?,?,?,?)",
                (action, owner["thread"], owner["directory"], prompt),
            )
            db.execute(
                "UPDATE transfers SET action_delivery=? WHERE id=?", (action, identity)
            )
            outcome = "accepted"
        else:
            outcome = "declined"
        db.execute(
            "UPDATE transfers SET state=?, detail=? WHERE id=?",
            (outcome, reply, identity),
        )


async def handoff(
    args: argparse.Namespace,
    command: Sequence[str],
    state: Path,
    caller: str | None,
    config: Path,
) -> int:
    with database(state) as db:
        saved = args.retry or args.cancel
        name = transfer(db, str(saved))["item"] if saved else args.item
        with claim(state, name):
            if saved:
                request = transfer(db, str(saved))
                if caller and caller != request["sender"]:
                    raise TjtermError(
                        "Only the originating conversation can retry this transfer."
                    )
            else:
                if not db.execute(
                    "SELECT 1 FROM items WHERE name=?", (name,)
                ).fetchone():
                    if not caller:
                        raise TjtermError(
                            "Use a TJ terminal or --from THREAD for a new item."
                        )
                    await bind(db, name, UUID(caller), [], command)
                request = offer(db, item(db, name), args, caller)
            identity = request["id"]
            if args.cancel:
                sent = db.execute(
                    "SELECT state FROM deliveries WHERE id=?", (identity,)
                ).fetchone()
                if request["state"] != "offered" or (
                    sent and sent["state"] != "pending"
                ):
                    raise TjtermError("Only an unsent offer can be cancelled.")
                with db:
                    db.execute(
                        "UPDATE transfers SET state='cancelled' WHERE id=?", (identity,)
                    )
                print(json.dumps(dict(transfer(db, identity))))
                return 0
            print(f"TJ transfer {identity}", file=sys.stderr, flush=True)
            try:
                await dispatch(db, command, request, config)
            except (TjtermError, OSError, ValueError) as error:
                with db:
                    db.execute(
                        "UPDATE transfers SET detail=? WHERE id=?",
                        (str(error), identity),
                    )
                raise TjtermError(str(error)) from error
            result = transfer(db, identity)
            if result["state"] == "accepted" and not item(db, name)["hold"]:
                launch_assignment(db, state, result, command)
            receipt = dict(result)
            lane = db.execute(
                "SELECT lane,model,effort,reason FROM lane_decisions WHERE id=?",
                (identity,),
            ).fetchone()
            if lane:
                receipt["lane"] = dict(lane)
            print(json.dumps(receipt))
            return 0 if result["state"] == "accepted" else 1
