import argparse
import json
import sqlite3
import subprocess
import sys
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID, uuid4

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.hosts.terminal import NATIVE, SessionLocation
from tjentic.sessions.codex import connect
from tjentic.terminal import Kitty
from tjentic.workflows.assignment import launch_assignment
from tjentic.workflows.checks import verify_tree, worktree
from tjentic.workflows.delivery import deliver_to
from tjentic.workflows.lanes import bind_launch, record_launch, select
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import (
    claim,
    claim_item,
    database,
    find_item,
    item,
    latest_check,
)


def transfer(db: sqlite3.Connection, identity: str) -> sqlite3.Row:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM transfers WHERE id=?", (identity,)
    ).fetchone()
    if row is None:
        raise TjenticError(f"Unknown transfer {identity}.")
    return row


def offer(
    db: sqlite3.Connection,
    row: sqlite3.Row,
    args: argparse.Namespace,
    caller: str | None,
    *,
    sender_host: Host | None,
    recipient_host: Host,
) -> sqlite3.Row:
    target = str(args.to) if args.to else None
    last: sqlite3.Row | None = db.execute(
        "SELECT * FROM transfers WHERE item=? ORDER BY rowid DESC LIMIT 1",
        (row["id"],),
    ).fetchone()
    if (
        last
        and last["state"] in {"offered", "accepted"}
        and last["next_action"] == args.next
        and last["requested_thread"] == target
        and recipient_host == (last["recipient_host"] or row["host"])
        and (
            caller is None
            or (
                caller == last["sender"]
                and (
                    sender_host is None
                    or sender_host == (last["sender_host"] or row["host"])
                )
            )
        )
    ):
        return last
    if caller is not None and (
        caller != row["thread"] or sender_host not in {None, row["host"]}
    ):
        raise TjenticError("This conversation does not own the named item.")
    if last and last["state"] == "offered":
        raise TjenticError(f"Item has an outstanding transfer {last['id']}.")
    if last and last["action_delivery"]:
        action = db.execute(
            "SELECT state FROM deliveries WHERE id=?", (last["action_delivery"],)
        ).fetchone()
        if action["state"] != "done":
            raise TjenticError(
                "The previous recipient's assignment is still outstanding."
            )
    if row["phase"] in {"implement", "deliver", "checking"}:
        raise TjenticError("Resolve the active phase before handing off the item.")
    if target == row["thread"] and recipient_host == row["host"]:
        raise TjenticError("The recipient already owns this item.")
    identity = str(uuid4())
    with db:
        db.execute(
            "INSERT INTO transfers(id,item,sender,requested_thread,next_action,"
            "sender_host,recipient_host) VALUES(?,?,?,?,?,?,?)",
            (
                identity,
                row["id"],
                row["thread"],
                target,
                args.next,
                row["host"] if row["thread"] else None,
                recipient_host,
            ),
        )
    return transfer(db, identity)


async def dispatch(
    db: sqlite3.Connection,
    command: Sequence[str],
    request: sqlite3.Row,
    config: Path,
    profile: Path | None = None,
    *,
    environment: Mapping[str, str],
) -> None:
    if request["state"] != "offered":
        return
    identity = request["id"]
    row = item(db, request["item"])
    root = verify_tree(db, row)
    async with connect(command, environment=environment) as codex:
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
                    db,
                    identity,
                    command,
                    root,
                    request["next_action"],
                    config,
                    environment=environment,
                )
                opened = await codex.create(
                    root, lane.settings.model, effort=lane.settings.effort
                )
                receiver = opened.session
            directory = receiver.directory.resolve()
            if worktree(directory) != root:
                raise TjenticError(
                    "The receiving conversation must be in the item's worktree."
                )
            check = latest_check(db, row["id"])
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
    record_decision(db, request, reply, profile)


def record_decision(
    db: sqlite3.Connection,
    request: sqlite3.Row,
    reply: str,
    profile: Path | None = None,
) -> None:
    identity = request["id"]
    key = request["item"]
    with db:
        if reply.strip() == f"TJ ACCEPT {identity}":
            cursor = db.execute(
                "UPDATE items SET thread=(SELECT thread FROM deliveries WHERE id=?), "
                "directory=(SELECT directory FROM deliveries WHERE id=?) "
                "WHERE id=? AND thread=?",
                (identity, identity, key, request["sender"]),
            )
            if cursor.rowcount != 1:
                raise TjenticError("Item ownership changed before acceptance.")
            rebind_watch(db, key, profile)
            action = str(uuid4())
            owner = item(db, key)
            prompt = (
                f"TJ assignment {action}\nTransfer {identity} accepted. "
                f"You own only item {owner['name']} in {owner['worktree']}.\n"
                f"Carry out this next action: {request['next_action']}\n"
                "Report the result here."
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


async def open_recipient(
    db: sqlite3.Connection,
    state: Path,
    command: Sequence[str],
    request: sqlite3.Row,
    config: Path,
    terminal: Kitty,
    host: Host,
    environment: Mapping[str, str],
) -> None:
    identity = request["id"]
    row = item(db, request["item"])
    root = verify_tree(db, row)
    lane = await select(
        db,
        identity,
        command,
        root,
        request["next_action"],
        config,
        host=host,
        environment=environment,
    )
    name = row["name"]
    assignment = (
        f"TJ handoff {identity}\nItem: {name}\nWorktree: {root}\n\n"
        f"Assignment:\n{request['next_action']}"
    )
    launch = await NATIVE[host].recipient(
        command,
        root,
        name,
        lane.settings,
        assignment,
        request["receiver"],
        request["requested_thread"],
        environment,
    )
    with db:
        record_launch(db, identity, lane, launch.settings, str(launch.session))
        db.execute(
            "UPDATE transfers SET receiver=?,detail=? WHERE id=?",
            (
                str(launch.session),
                "Waiting for the recipient to submit the assignment.",
                identity,
            ),
        )
        db.execute(
            "INSERT OR REPLACE INTO recipient_launches VALUES(?,?,?,?,?)",
            (
                identity,
                host.value,
                assignment,
                str(launch.directory),
                str(launch.history_location),
            ),
        )
    try:
        terminal.open_tab(
            launch.directory,
            name[:64],
            [
                sys.executable,
                "-m",
                "tjentic.workflows.recipient",
                str(state),
                identity,
                "--native-command",
                str(len(command)),
                str(config),
                *command,
                *launch.arguments,
            ],
            identity,
        )
    except subprocess.TimeoutExpired as error:
        raise TjenticError(
            "Kitty did not confirm the recipient tab. Check it before retrying."
        ) from error
    except (OSError, TjenticError):
        with db:
            db.execute("DELETE FROM recipient_launches WHERE transfer=?", (identity,))
        raise


def rebind_watch(db: sqlite3.Connection, key: str, profile: Path | None) -> None:
    if (
        profile is None
        or not db.execute(
            "SELECT 1 FROM sqlite_master WHERE name='pr_waits'"
        ).fetchone()
    ):
        return
    db.execute(
        "UPDATE pr_waits SET thread=i.thread,host=i.host,profile=?,state='pending' "
        "FROM items i WHERE i.id=pr_waits.item AND i.id=? AND state='rebind'",
        (str(profile), key),
    )


def assign_recipient(
    db: sqlite3.Connection,
    request: sqlite3.Row,
    receiver: str,
    directory: Path,
    host: Host,
    profile: Path | None = None,
) -> None:
    identity = request["id"]
    if request["recipient_host"] not in {None, host} or request["receiver"] not in {
        None,
        receiver,
    }:
        raise TjenticError("This session is not the intended recipient.")
    cursor = db.execute(
        "UPDATE items SET thread=?, directory=?, host=? WHERE id=? AND thread=? "
        "AND (? IS NULL OR host=?)",
        (
            receiver,
            str(directory),
            host.value,
            request["item"],
            request["sender"],
            request["sender_host"],
            request["sender_host"],
        ),
    )
    if cursor.rowcount != 1:
        raise TjenticError("Item ownership changed before acceptance.")
    rebind_watch(db, request["item"], profile)
    decided = db.execute(
        "UPDATE transfers SET receiver=?,state='accepted',detail=? "
        "WHERE id=? AND state='offered'",
        (receiver, "Recipient received the assignment.", identity),
    )
    if decided.rowcount != 1:
        raise TjenticError("This assignment is no longer open.")
    db.execute("UPDATE lane_decisions SET thread=? WHERE id=?", (receiver, identity))


async def accept_recipient(
    db: sqlite3.Connection,
    command: Callable[[Host], Sequence[str]],
    request: sqlite3.Row,
    caller: str | None,
    ticket: str | None,
    current: Host | None,
    *,
    environment: Mapping[str, str],
) -> None:
    identity = request["id"]
    row = item(db, request["item"])
    recipient_host = Host(request["recipient_host"] or row["host"])
    if (
        not caller
        or current is not recipient_host
        or ticket != identity
        or (
            caller == request["sender"]
            and current == (request["sender_host"] or row["host"])
        )
        or request["requested_thread"] not in {None, caller}
    ):
        raise TjenticError("Accept the assignment from its recipient tab.")
    if request["state"] == "accepted" and request["receiver"] == caller:
        return
    if (
        request["state"] != "offered"
        or request["receiver"] not in {None, caller}
        or not db.execute(
            "SELECT 1 FROM terminal_offers WHERE id=?", (identity,)
        ).fetchone()
    ):
        raise TjenticError("This assignment is no longer open.")
    root = verify_tree(db, row)
    directory = await NATIVE[recipient_host].session_directory(
        UUID(caller), root, command, environment
    )
    if worktree(directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    with db:
        assign_recipient(
            db,
            request,
            caller,
            directory,
            recipient_host,
            recipient_host.profile(environment),
        )


@dataclass(frozen=True, slots=True)
class HandoffResult:
    transfer_id: str
    state: str
    item: str
    recipient_host: Host
    message: str
    exit_code: int = 0
    cli_output: str | None = None

    def structured(self) -> dict[str, str]:
        return {
            "transfer_id": self.transfer_id,
            "state": self.state,
            "item": self.item,
            "recipient_host": self.recipient_host.value,
            "message": self.message,
        }


class HandoffLaunchError(TjenticError):
    def __init__(self, outcome: HandoffResult) -> None:
        super().__init__(outcome.message)
        self.outcome = outcome


async def handoff(
    args: argparse.Namespace,
    command: Callable[[Host], Sequence[str]],
    state: Path,
    caller: str | None,
    config: Path,
    terminal: Kitty | None,
    ticket: str | None,
    current: Host | None,
    *,
    environment: Mapping[str, str],
) -> int:
    def report(identity: str) -> None:
        print(f"TJ transfer {identity}", file=sys.stderr, flush=True)

    result = await run_handoff(
        args,
        command,
        state,
        caller,
        config,
        terminal,
        ticket,
        current,
        directory=Path.cwd(),
        environment=environment,
        on_offer=report,
    )
    print(result.cli_output or result.message)
    return result.exit_code


async def run_handoff(
    args: argparse.Namespace,
    command: Callable[[Host], Sequence[str]],
    state: Path,
    caller: str | None,
    config: Path,
    terminal: Kitty | None,
    ticket: str | None,
    current: Host | None,
    *,
    directory: Path,
    environment: Mapping[str, str],
    on_offer: Callable[[str], None] | None = None,
) -> HandoffResult:
    saved = args.retry or args.cancel or args.accept
    if not saved:
        if args.host is None:
            raise TjenticError(
                "Choose the recipient with --host codex or --host claude."
            )
        if terminal is None:
            raise TjenticError("Run `tj handoff` in a Kitty terminal.")
    with database(state) as db:
        if saved:
            owner = item(db, transfer(db, str(saved))["item"])
            name, root = owner["name"], Path(owner["worktree"])
        else:
            name, root = args.item, worktree(directory)
        with claim_item(state, root, name):
            if saved:
                request = transfer(db, str(saved))
                owner = item(db, request["item"])
                recipient_host = Host(request["recipient_host"] or owner["host"])
                if args.accept:
                    await accept_recipient(
                        db,
                        command,
                        request,
                        caller,
                        ticket,
                        current,
                        environment=environment,
                    )
                    return HandoffResult(
                        request["id"],
                        "accepted",
                        name,
                        recipient_host,
                        f"Accepted {name}.\n\n{request['next_action']}",
                    )
                if caller is not None and (
                    caller != request["sender"]
                    or current != (request["sender_host"] or owner["host"])
                ):
                    raise TjenticError(
                        "Only the originating conversation can retry or cancel "
                        "this transfer."
                    )
            else:
                recipient_host = Host(args.host)
                existing = find_item(db, root, name)
                sender_host = current or getattr(args, "from_host", None)
                if existing is None:
                    directory = directory.resolve()
                    if caller:
                        sender = await SessionLocation.locate(
                            UUID(caller), sender_host, root, command, environment
                        )
                        sender_host = sender.host
                        directory = sender.directory
                        if worktree(directory) != root:
                            raise TjenticError(
                                "The sending session is in a different worktree."
                            )
                    existing = bind_worktree(
                        db,
                        name,
                        directory,
                        thread=caller or "",
                        host=sender_host or recipient_host,
                    )
                request = offer(
                    db,
                    existing,
                    args,
                    caller,
                    sender_host=sender_host,
                    recipient_host=recipient_host,
                )
            identity = request["id"]
            if args.cancel:
                sent = db.execute(
                    "SELECT state FROM deliveries WHERE id=?", (identity,)
                ).fetchone()
                if request["state"] != "offered" or (
                    sent and sent["state"] != "pending"
                ):
                    raise TjenticError("Only an unsent offer can be cancelled.")
                with claim(state, "recipient/" + identity), db:
                    db.execute(
                        "UPDATE transfers SET state='cancelled' WHERE id=?", (identity,)
                    )
                return HandoffResult(
                    identity,
                    "cancelled",
                    name,
                    recipient_host,
                    json.dumps(dict(transfer(db, identity))),
                )
            if on_offer:
                on_offer(identity)
            try:
                legacy_tab = db.execute(
                    "SELECT 1 FROM terminal_offers WHERE id=?", (identity,)
                ).fetchone()
                if request["state"] == "offered":
                    delivery = db.execute(
                        "SELECT 1 FROM deliveries WHERE id=?", (identity,)
                    ).fetchone()
                    if delivery:
                        await dispatch(
                            db,
                            command(recipient_host),
                            request,
                            config,
                            recipient_host.profile(environment),
                            environment=environment,
                        )
                    elif legacy_tab:
                        return HandoffResult(
                            identity,
                            "offered",
                            name,
                            recipient_host,
                            f"The older recipient tab is still open for {name}.",
                        )
                    else:
                        queued = db.execute(
                            "SELECT 1 FROM recipient_launches WHERE transfer=?",
                            (identity,),
                        ).fetchone()
                        if queued and not args.retry:
                            return HandoffResult(
                                identity,
                                "offered",
                                name,
                                recipient_host,
                                f"Waiting for the recipient of {name} "
                                "to submit the assignment.",
                            )
                        with claim(state, "recipient/" + identity):
                            pass
                        if terminal is None:
                            raise TjenticError("Run `tj handoff` in a Kitty terminal.")
                        await open_recipient(
                            db,
                            state,
                            command(recipient_host),
                            request,
                            config,
                            terminal,
                            recipient_host,
                            environment,
                        )
                        status = transfer(db, identity)["state"]
                        message = (
                            f"The recipient accepted {name}."
                            if status == "accepted"
                            else f"Opened the recipient tab for {name}. "
                            "Waiting for the assignment to reach it."
                        )
                        return HandoffResult(
                            identity, status, name, recipient_host, message
                        )
            except (TjenticError, OSError, ValueError) as error:
                with db:
                    db.execute(
                        "UPDATE transfers SET detail=? WHERE id=?",
                        (str(error), identity),
                    )
                raise HandoffLaunchError(
                    HandoffResult(
                        identity,
                        transfer(db, identity)["state"],
                        name,
                        recipient_host,
                        str(error),
                        1,
                    )
                ) from error
            result = transfer(db, identity)
            if (
                result["state"] == "accepted"
                and result["action_delivery"]
                and not item(db, result["item"])["hold"]
            ):
                launch_assignment(
                    db,
                    state,
                    result,
                    command(recipient_host),
                    environment=environment,
                )
            receipt = dict(result)
            receipt["item"] = name
            lane = db.execute(
                "SELECT lane,model,effort,reason FROM lane_decisions WHERE id=?",
                (identity,),
            ).fetchone()
            if lane:
                receipt["lane"] = dict(lane)
            return HandoffResult(
                identity,
                result["state"],
                name,
                recipient_host,
                result["detail"] or f"Transfer {result['state']}.",
                0 if result["state"] == "accepted" else 1,
                json.dumps(receipt),
            )
