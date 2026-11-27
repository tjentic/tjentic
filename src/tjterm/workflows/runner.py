import argparse
import json
import sqlite3
from collections.abc import Sequence
from pathlib import Path

from tjterm.errors import TjtermError
from tjterm.sessions.codex import connect
from tjterm.workflows.checks import git, run_check, verify_tree
from tjterm.workflows.delivery import deliver
from tjterm.workflows.store import claim, database, item, latest_check


async def start(
    db: sqlite3.Connection, args: argparse.Namespace, command: Sequence[str]
) -> None:
    async with connect(command) as codex:
        session = await codex.find(args.thread, workflow=True)
    directory = session.directory.resolve()
    root = Path(git(directory, "rev-parse", "--show-toplevel")).resolve()
    if Path(git(Path.cwd(), "rev-parse", "--show-toplevel")).resolve() != root:
        raise TjtermError("Start the item from its Codex session's worktree.")
    git_dir = git(root, "rev-parse", "--absolute-git-dir")
    with db:
        cursor = db.execute(
            "INSERT INTO items VALUES(?,?,?,?,?,?,'check',NULL,NULL) "
            "ON CONFLICT(name) DO NOTHING",
            (
                args.item,
                str(session.id),
                str(directory),
                str(root),
                git_dir,
                json.dumps(args.check),
            ),
        )
        if not cursor.rowcount:
            raise TjtermError(
                f"Item {args.item!r} already exists. Use workflow resume."
            )


async def advance(db: sqlite3.Connection, name: str, command: Sequence[str]) -> None:
    while True:
        row = item(db, name)
        if row["hold"] or row["phase"] == "ready":
            return
        if row["phase"] == "checking":
            raise TjtermError(
                "Check interrupted. Inspect the worktree and use workflow retry-check."
            )
        verify_tree(row)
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
    if check:
        delivery = db.execute(
            "SELECT state FROM deliveries WHERE id=?", (check["delivery"],)
        ).fetchone()
        result["delivery_state"] = delivery["state"]
    return result


async def workflow(
    args: argparse.Namespace, command: Sequence[str], state: Path
) -> int:
    with database(state) as db:
        if args.operation == "status":
            print(json.dumps(status(db, args.item)))
            return 0
        with claim(state, args.item):
            if args.operation == "start":
                await start(db, args, command)
            row = item(db, args.item)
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
