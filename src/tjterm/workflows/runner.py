import argparse
import json
import sqlite3
from collections.abc import Sequence
from pathlib import Path
from uuid import UUID, uuid4

from tjterm.errors import TjtermError
from tjterm.sessions.codex import connect
from tjterm.workflows.assignment import launch_assignment
from tjterm.workflows.checks import git, run_check, verify_tree
from tjterm.workflows.delivery import deliver, deliver_to
from tjterm.workflows.lanes import bind_launch, recorded, select
from tjterm.workflows.store import claim, database, item, latest_check


async def bind(
    db: sqlite3.Connection,
    name: str,
    thread: UUID,
    check: list[str],
    command: Sequence[str],
) -> None:
    async with connect(command) as codex:
        session = await codex.find(thread, workflow=True)
    directory = session.directory.resolve()
    root = Path(git(directory, "rev-parse", "--show-toplevel")).resolve()
    if Path(git(Path.cwd(), "rev-parse", "--show-toplevel")).resolve() != root:
        raise TjtermError("Start the item from its Codex session's worktree.")
    with db:
        _bind(
            db,
            name,
            str(session.id),
            directory,
            root,
            check,
            "check" if check else "assigned",
        )


def bind_worktree(db: sqlite3.Connection, name: str, directory: Path) -> None:
    root = Path(git(directory, "rev-parse", "--show-toplevel")).resolve()
    with db:
        _bind(db, name, "", root, root, [], "assigned")


def _bind(
    db: sqlite3.Connection,
    name: str,
    thread: str,
    directory: Path,
    root: Path,
    check: list[str],
    phase: str,
) -> None:
    git_dir = git(root, "rev-parse", "--absolute-git-dir")
    metadata = Path(git_dir).stat()
    cursor = db.execute(
        "INSERT INTO items VALUES(?,?,?,?,?,?,?,NULL,NULL) "
        "ON CONFLICT(name) DO NOTHING",
        (
            name,
            thread,
            str(directory),
            str(root),
            git_dir,
            json.dumps(check),
            phase,
        ),
    )
    if not cursor.rowcount:
        raise TjtermError(f"Item {name!r} already exists. Use workflow resume.")
    db.execute(
        "INSERT INTO worktree_ids VALUES(?,?,?)",
        (name, str(metadata.st_dev), str(metadata.st_ino)),
    )


async def _begin(
    db: sqlite3.Connection,
    args: argparse.Namespace,
    command: Sequence[str],
    config: Path,
) -> None:
    name = args.item
    if db.execute("SELECT 1 FROM items WHERE name=?", (name,)).fetchone():
        raise TjtermError(f"Item {name!r} already exists. Use workflow resume.")
    root = Path(git(Path.cwd(), "rev-parse", "--show-toplevel")).resolve()
    key = "item:" + name
    lane = await select(db, key, command, root, args.task, config)
    delivery = str(uuid4())
    prompt = (
        f"TJ implementation {delivery}\nItem: {name}\nWorktree: {root}\n"
        f"Assignment:\n{args.task}\n\n"
        "Implement the authorized task here. This workflow ends at local review. "
        "TJ runs the configured check after implementation. When the change is ready "
        f"reply exactly TJ IMPLEMENTED {delivery}. "
        "If blocked, explain what needs input."
    )
    async with connect(command) as codex:
        opened = await codex.create(
            root, lane.settings.model, effort=lane.settings.effort
        )
        session = opened.session
        thread = str(session.id)
        with db:
            _bind(db, name, thread, root, root, args.check, "implement")
            db.execute(
                "INSERT INTO deliveries(id,thread,directory,prompt) VALUES(?,?,?,?)",
                (delivery, thread, str(root), prompt),
            )
            db.execute("INSERT INTO intakes VALUES(?,?,?)", (name, args.task, delivery))
            bind_launch(db, key, lane, opened)
        await deliver_to(db, codex, delivery, new_thread=True)


async def _implemented(
    db: sqlite3.Connection, row: sqlite3.Row, root: Path, command: Sequence[str]
) -> None:
    name = row["name"]
    delivery = db.execute(
        "SELECT d.id,d.state FROM deliveries d "
        "JOIN intakes i ON i.delivery=d.id WHERE i.name=?",
        (name,),
    ).fetchone()
    identity = delivery["id"]
    if delivery["state"] == "pending":
        # No turn was submitted and Codex may never have persisted that empty thread.
        key = "item:" + name
        lane = recorded(db, key)
        async with connect(command) as codex:
            opened = await codex.create(
                root, lane.settings.model, effort=lane.settings.effort
            )
            thread = str(opened.session.id)
            with db:
                db.execute("UPDATE items SET thread=? WHERE name=?", (thread, name))
                bind_launch(db, key, lane, opened)
                db.execute(
                    "UPDATE deliveries SET thread=? WHERE id=?", (thread, identity)
                )
            reply = await deliver_to(db, codex, identity, new_thread=True)
    else:
        reply = await deliver(db, command, identity)
    hold = None
    if reply.strip() != f"TJ IMPLEMENTED {identity}":
        hold = reply.strip() or "The implementer did not report a completed change."
    with db:
        db.execute("UPDATE items SET phase='check',hold=? WHERE name=?", (hold, name))


async def advance(db: sqlite3.Connection, name: str, command: Sequence[str]) -> None:
    while True:
        row = item(db, name)
        if row["hold"] or row["phase"] in {"ready", "assigned"}:
            return
        if row["phase"] == "checking":
            raise TjtermError(
                "Check interrupted. Inspect the worktree and use workflow retry-check."
            )
        root = verify_tree(db, row)
        if row["phase"] == "implement":
            await _implemented(db, row, root, command)
            continue
        if row["phase"] == "check":
            run_check(db, row)
            continue
        check = latest_check(db, name)
        assert check is not None
        reply = await deliver(db, command, check["delivery"])
        hold = None
        if check["exit_code"] == 0:
            phase = "ready"
        else:
            phase = "check"
            if reply.strip() != f"TJ RECHECK {check['delivery']}":
                hold = reply.strip() or "The agent requested developer input."
            else:
                prior = db.execute(
                    "SELECT exit_code,output FROM checks WHERE item=? AND attempt=?",
                    (name, check["attempt"] - 1),
                ).fetchone()
                if (
                    prior
                    and prior["exit_code"] == check["exit_code"]
                    and prior["output"] == check["output"]
                ):
                    hold = "The repair repeated the same failure."
                elif check["attempt"] >= 4:
                    hold = "Automatic repair limit reached."
        with db:
            db.execute(
                "UPDATE items SET phase=?, hold=? WHERE name=?", (phase, hold, name)
            )


def status(db: sqlite3.Connection, name: str) -> dict[str, object]:
    row = item(db, name)
    check = latest_check(db, name)
    result = dict(row)
    result["command"] = json.loads(row["command"])
    result["last_check"] = dict(check) if check else None
    intake = db.execute(
        "SELECT i.task,d.state FROM intakes i JOIN deliveries d ON d.id=i.delivery "
        "WHERE i.name=?",
        (name,),
    ).fetchone()
    if intake:
        result["implementation"] = dict(intake)
    selection = db.execute(
        "SELECT lane,model,effort,reason FROM lane_decisions "
        "WHERE thread=? ORDER BY rowid DESC LIMIT 1",
        (row["thread"],),
    ).fetchone()
    if selection:
        result["lane"] = dict(selection)
    last_transfer = db.execute(
        "SELECT * FROM transfers WHERE item=? ORDER BY rowid DESC LIMIT 1", (name,)
    ).fetchone()
    result["last_transfer"] = dict(last_transfer) if last_transfer else None
    if last_transfer and last_transfer["action_delivery"]:
        action = db.execute(
            "SELECT state,reply FROM deliveries WHERE id=?",
            (last_transfer["action_delivery"],),
        ).fetchone()
        result["assignment"] = dict(action)
    if check:
        delivery = db.execute(
            "SELECT state FROM deliveries WHERE id=?", (check["delivery"],)
        ).fetchone()
        result["delivery_state"] = delivery["state"]
    return result


async def workflow(
    args: argparse.Namespace, command: Sequence[str], state: Path, config: Path
) -> int:
    with database(state) as db:
        if args.operation == "status":
            print(json.dumps(status(db, args.item)))
            return 0
        with claim(state, args.item):
            if args.operation == "start":
                await bind(db, args.item, args.thread, args.check, command)
            if args.operation == "run":
                await _begin(db, args, command, config)
            row = item(db, args.item)
            pending = db.execute(
                "SELECT id FROM transfers WHERE item=? AND state='offered'",
                (args.item,),
            ).fetchone()
            if pending:
                raise TjtermError(
                    f"Outstanding handoff {pending['id']}. Retry or cancel the offer."
                )
            if args.operation == "hold":
                with db:
                    db.execute(
                        "UPDATE items SET hold=? WHERE name=?", (args.reason, args.item)
                    )
            elif args.operation == "release":
                with db:
                    db.execute("UPDATE items SET hold=NULL WHERE name=?", (args.item,))
            elif args.operation == "retry-check":
                if row["phase"] != "checking":
                    raise TjtermError("Only an interrupted check can be retried.")
                with db:
                    db.execute(
                        "UPDATE items SET phase='check' WHERE name=?", (args.item,)
                    )
            active = db.execute(
                "SELECT t.* FROM transfers t JOIN deliveries d "
                "ON t.action_delivery=d.id "
                "WHERE t.item=? AND t.receiver=? AND t.state='accepted' "
                "AND d.state!='done'",
                (args.item, row["thread"]),
            ).fetchone()
            if active and not item(db, args.item)["hold"]:
                launch_assignment(db, state, active, command)
                print(json.dumps(status(db, args.item)))
                return 0
            try:
                await advance(db, args.item, command)
            except (TjtermError, OSError, ValueError) as error:
                with db:
                    db.execute(
                        "UPDATE items SET last_error=? WHERE name=?",
                        (str(error), args.item),
                    )
                raise TjtermError(str(error)) from error
            with db:
                db.execute(
                    "UPDATE items SET last_error=NULL WHERE name=?", (args.item,)
                )
            result = status(db, args.item)
            print(json.dumps(result))
            return 1 if result["hold"] else 0
