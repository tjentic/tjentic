import argparse
import asyncio
import json
import sqlite3
import subprocess
import sys
from collections.abc import Callable, Mapping, Sequence
from functools import partial
from pathlib import Path
from uuid import UUID, uuid4

from tjentic import folders
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.hosts.terminal import NATIVE
from tjentic.listener import listener_path
from tjentic.references import is_reference
from tjentic.sessions import claude
from tjentic.sessions.codex import connect
from tjentic.tabs import title_for_item
from tjentic.terminal import Kitty
from tjentic.title import (
    MAX_LENGTH,
    MAX_WORDS,
    NEEDS_TITLE,
    Title,
    contains_url,
)
from tjentic.watch.native import Watch
from tjentic.workflows.assignment import launch_assignment
from tjentic.workflows.checks import verify_tree, worktree
from tjentic.workflows.delivery import deliver_to
from tjentic.workflows.lanes import (
    MISSING_LANE,
    LaneChoice,
    bind_launch,
    record_launch,
    record_offer,
    select,
)
from tjentic.workflows.ownership import (
    OWN_ITEM,
    owned_items_named,
    require_session_id,
)
from tjentic.workflows.runner import bind, bind_worktree
from tjentic.workflows.store import (
    claim,
    claim_item,
    database,
    find_item,
    item,
    item_title,
    latest_check,
    save_item_title,
)

SHELL_MOVE = (
    "Session {thread} owns {name}, so its work stays in that session's tab: TJ "
    "never moves an item to another tab. Resume that session with "
    "tj recover --resume {thread}."
)


def refuse_owned_work(
    db: sqlite3.Connection,
    args: argparse.Namespace,
    caller: str | None,
    root: Path,
    existing: sqlite3.Row | None,
) -> None:
    """Refuse a handoff of work a session owns: an item stays in its owner's tab.

    A session may only rerun its own unanswered offer of the exact item. A shell may
    never move an item a session owns, and only its item argument counts, so it may
    mention an owned item in a task's text.
    """
    texts = [args.item] if caller is None else [args.item, args.next]
    for owned in owned_items_named(
        db,
        caller,
        root,
        [text for text in texts if text],
        within_text=caller is not None,
    ):
        exact = existing is not None and existing["id"] == owned["id"]
        if caller is None:
            raise TjenticError(
                SHELL_MOVE.format(thread=owned["thread"], name=owned["name"])
            )
        if not (exact and offered_by(db, owned, caller)):
            raise TjenticError(OWN_ITEM.format(name=owned["name"]))


def transfer(db: sqlite3.Connection, identity: str) -> sqlite3.Row:
    row: sqlite3.Row | None = db.execute(
        "SELECT * FROM transfers WHERE id=?", (identity,)
    ).fetchone()
    if row is None:
        raise TjenticError(f"Unknown transfer {identity}.")
    return row


def offered_by(db: sqlite3.Connection, row: sqlite3.Row, caller: str) -> bool:
    """Whether `caller` has an unanswered offer of a new task, which a rerun repeats.

    Only a new task's item qualifies: an older build's offer of an item the caller
    already owned would move that item to another tab.
    """
    last: sqlite3.Row | None = db.execute(
        "SELECT sender,state FROM transfers WHERE item=? "
        "AND item IN (SELECT item FROM offer_items) ORDER BY rowid DESC LIMIT 1",
        (row["id"],),
    ).fetchone()
    return last is not None and last["state"] == "offered" and last["sender"] == caller


def offer(
    db: sqlite3.Connection,
    row: sqlite3.Row,
    args: argparse.Namespace,
    caller: str | None,
    *,
    decide: Callable[[str], None] | None = None,
) -> sqlite3.Row:
    """Offer the item, and run `decide` with the transfer's ID in the same commit."""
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
    ) and (caller is None or caller == last["sender"]):
        if decide is not None:
            with db:
                decide(last["id"])
        return last
    if caller is not None and caller != row["thread"]:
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
    if target == row["thread"]:
        raise TjenticError("The recipient already owns this item.")
    identity = str(uuid4())
    with db:
        db.execute(
            "INSERT INTO transfers(id,item,sender,requested_thread,next_action) "
            "VALUES(?,?,?,?,?)",
            (identity, row["id"], row["thread"], target, args.next),
        )
        if decide is not None:
            decide(identity)
    return transfer(db, identity)


async def dispatch(
    db: sqlite3.Connection,
    command: Sequence[str],
    request: sqlite3.Row,
    config: Path,
    profile: Path | None = None,
    *,
    choice: LaneChoice | None = None,
    environment: Mapping[str, str],
) -> None:
    if request["state"] != "offered":
        return
    identity = request["id"]
    row = item(db, request["item"])
    root = verify_tree(db, row)
    delivery = db.execute("SELECT * FROM deliveries WHERE id=?", (identity,)).fetchone()
    # The server loads the selection of the directory its thread runs in.
    selected = Path(delivery["directory"]) if delivery else root
    if delivery is None and request["requested_thread"]:
        async with connect(command, environment=environment) as reader:
            found = await reader.find(UUID(request["requested_thread"]), workflow=True)
        if worktree(found.directory.resolve()) == root:
            selected = found.directory.resolve()
    async with connect(command, directory=selected, environment=environment) as codex:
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
                lane = select(
                    db, identity, choice, root, request["next_action"], config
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
                "Report the result here. tj handoff 'TASK' --title 'TAB NAME' --lane "
                "LANE --reason 'WHY' opens a task in a tab of its own, where TAB NAME "
                f"is at most {MAX_WORDS} words and {MAX_LENGTH} characters and LANE is "
                "the lane the agent:lanes skill chose, L1 to L6. TJ sets the model "
                "and effort."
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


async def _name_reused_session(
    host: Host,
    command: Sequence[str],
    session: UUID,
    title: str,
    environment: Mapping[str, str],
) -> None:
    """Name an existing session as its tab, which is open or may be."""
    try:
        await NATIVE[host].name_opened_tab(command, session, title, environment)
    except (OSError, TjenticError) as error:
        # The handoff goes on, and a resume through TJ names the session again.
        print(
            f'tj: the session was not named "{title}": {error}',
            file=sys.stderr,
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
    *,
    choice: LaneChoice | None = None,
) -> str:
    """Open the recipient's tab and return its title, which also names its session."""
    identity = request["id"]
    row = item(db, request["item"])
    root = verify_tree(db, row)
    lane = select(db, identity, choice, root, request["next_action"], config, host=host)
    name = row["name"]
    title = await asyncio.to_thread(
        title_for_item, root, name, item_title(db, row["id"])
    )
    assignment = (
        f"TJ handoff {identity}\nItem: {name}\nWorktree: {root}\n\n"
        f"Assignment:\n{request['next_action']}"
    )
    watch = Watch(
        host,
        state,
        host.profile(environment),
        listener_path(),
        folders.config(environment),
    )
    launch = await NATIVE[host].recipient(
        command,
        root,
        title,
        lane.settings,
        assignment,
        request["receiver"],
        request["requested_thread"],
        environment,
        watch,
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
    # A new session is named as it starts. An existing one waits for its tab, so a
    # tab that never opened leaves its name alone.
    reused = bool(request["receiver"] or request["requested_thread"])
    naming = partial(
        _name_reused_session, host, command, launch.session, title, environment
    )
    try:
        terminal.open_tab(
            launch.directory,
            title,
            [
                sys.executable,
                "-m",
                "tjentic.workflows.recipient",
                str(state),
                identity,
                title,
                *command,
                *launch.arguments,
            ],
            identity,
        )
    except subprocess.TimeoutExpired as error:
        if reused:
            await naming()
        raise TjenticError(
            "Kitty did not confirm the recipient tab. Check it before retrying."
        ) from error
    except (OSError, TjenticError):
        with db:
            db.execute("DELETE FROM recipient_launches WHERE transfer=?", (identity,))
        raise
    if reused:
        await naming()
    return title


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
    cursor = db.execute(
        "UPDATE items SET thread=?, directory=?, host=? WHERE id=? AND thread=?",
        (receiver, str(directory), host.value, request["item"], request["sender"]),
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
    codex_command: Sequence[str] | None,
    request: sqlite3.Row,
    caller: str | None,
    ticket: str | None,
    *,
    environment: Mapping[str, str],
) -> None:
    identity = request["id"]
    if (
        not caller
        or ticket != identity
        or caller == request["sender"]
        or request["requested_thread"] not in {None, caller}
    ):
        raise TjenticError("Accept the assignment from its recipient tab.")
    if request["state"] == "accepted" and request["receiver"] == caller:
        return
    if (
        request["state"] != "offered"
        or not db.execute(
            "SELECT 1 FROM terminal_offers WHERE id=?", (identity,)
        ).fetchone()
    ):
        raise TjenticError("This assignment is no longer open.")
    row = item(db, request["item"])
    root = verify_tree(db, row)
    async with connect(
        codex_command or Host.CODEX.command(), environment=environment
    ) as codex:
        receiver = await codex.find(UUID(caller), workflow=True)
    directory = receiver.directory.resolve()
    if worktree(directory) != root:
        raise TjenticError("The recipient is in a different worktree.")
    with db:
        assign_recipient(
            db,
            request,
            str(receiver.id),
            directory,
            Host.CODEX,
            Host.CODEX.profile(environment),
        )


async def handoff(
    args: argparse.Namespace,
    command: Sequence[str] | None,
    state: Path,
    caller: str | None,
    config: Path,
    terminal: Kitty | None,
    ticket: str | None,
    host: Host | None,
    *,
    environment: Mapping[str, str],
) -> int:
    require_session_id(caller, environment, "tj handoff")
    saved = args.retry or args.cancel or args.accept
    choice = LaneChoice.stated(args.lane, args.reason)
    if not saved:
        if choice is None:
            raise TjenticError(MISSING_LANE)
        if host is None:
            raise TjenticError(
                "Outside a host session, pass --host codex or --host claude."
            )
        if terminal is None:
            raise TjenticError("Run `tj handoff` in a Kitty terminal.")
    with database(state) as db:
        if saved:
            owner = item(db, transfer(db, str(saved))["item"])
            name, root = owner["name"], Path(owner["worktree"])
            saved_host = Host(owner["host"])
            if caller is not None and saved_host is not host and not args.accept:
                raise TjenticError("The originating session uses a different provider.")
            if saved_host is not host:
                command = None
            host = saved_host
        else:
            name, root = args.item, worktree(Path.cwd())
        assert host is not None
        with claim_item(state, root, name):
            if saved:
                request = transfer(db, str(saved))
                if args.accept:
                    await accept_recipient(
                        db,
                        command,
                        request,
                        caller,
                        ticket,
                        environment=environment,
                    )
                    print(f"Accepted {name}.\n\n{request['next_action']}")
                    return 0
                if caller and caller != request["sender"]:
                    raise TjenticError(
                        "Only the originating conversation can retry this transfer."
                    )
            else:
                existing = find_item(db, root, name)
                refuse_owned_work(db, args, caller, root, existing)
                given = None if args.title is None else Title(args.title)
                if existing is None:
                    if given is None:
                        raise TjenticError(NEEDS_TITLE)
                    # Cancelling this offer leaves the item nobody's work.
                    if caller and host is Host.CODEX:
                        existing = await bind(
                            db,
                            name,
                            UUID(caller),
                            [],
                            command or host.command(),
                            environment=environment,
                        )
                    else:
                        directory = Path.cwd().resolve()
                        if caller:
                            sender = claude.saved_session(UUID(caller), environment)
                            if worktree(sender.directory) != root:
                                raise TjenticError(
                                    "The sending session is in a different worktree."
                                )
                            directory = sender.directory
                        existing = bind_worktree(
                            db,
                            name,
                            directory,
                            thread=caller or "",
                            host=host,
                        )
                    with db:
                        db.execute(
                            "INSERT OR IGNORE INTO offer_items VALUES(?)",
                            (existing["id"],),
                        )
                elif host != existing["host"]:
                    raise TjenticError("This item belongs to a different provider.")
                item_id = existing["id"]
                stored_title = item_title(db, item_id)
                if given is not None and stored_title not in (None, given.text):
                    print(
                        f"{name} already has the tab title {stored_title!r}, so "
                        "--title is ignored.",
                        file=sys.stderr,
                        flush=True,
                    )
                # A tracked item, whose reference, URL or number says nothing of the
                # work, and work a handoff created are named by a title.
                untitled = stored_title is None and (
                    is_reference(name)
                    or contains_url(name)
                    or name.strip().isdecimal()
                    or db.execute(
                        "SELECT 1 FROM offer_items WHERE item=?", (item_id,)
                    ).fetchone()
                    is not None
                )

                def decide(key: str) -> None:
                    # An offer made before may be repeated for its receipt as it was.
                    repeated = db.execute(
                        "SELECT 1 FROM lane_decisions WHERE id=?", (key,)
                    ).fetchone()
                    if untitled and given is None and not repeated:
                        raise TjenticError(NEEDS_TITLE)
                    record_offer(db, key, choice, root, args.next, config, host=host)
                    # With the offer, so a refused handoff leaves the item untitled.
                    if given is not None:
                        save_item_title(db, item_id, given)

                request = offer(
                    db,
                    existing,
                    args,
                    caller,
                    decide=decide,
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
                print(json.dumps(dict(transfer(db, identity))))
                return 0
            print(f"TJ transfer {identity}", file=sys.stderr, flush=True)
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
                            command or host.command(),
                            request,
                            config,
                            host.profile(environment),
                            choice=choice,
                            environment=environment,
                        )
                    elif legacy_tab:
                        print(f"The older recipient tab is still open for {name}.")
                        return 0
                    else:
                        queued = db.execute(
                            "SELECT 1 FROM recipient_launches WHERE transfer=?",
                            (identity,),
                        ).fetchone()
                        if queued and not args.retry:
                            print(
                                f"Waiting for the recipient of {name} "
                                "to submit the assignment."
                            )
                            return 0
                        with claim(state, "recipient/" + identity):
                            pass
                        if terminal is None:
                            raise TjenticError("Run `tj handoff` in a Kitty terminal.")
                        tab = await open_recipient(
                            db,
                            state,
                            command or host.command(),
                            request,
                            config,
                            terminal,
                            host,
                            environment,
                            choice=choice,
                        )
                        print(
                            f'Opened the recipient tab "{tab}" for {name}. '
                            "Waiting for the assignment to reach it."
                        )
                        return 0
            except (TjenticError, OSError, ValueError) as error:
                with db:
                    db.execute(
                        "UPDATE transfers SET detail=? WHERE id=?",
                        (str(error), identity),
                    )
                raise TjenticError(str(error)) from error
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
                    command or host.command(),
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
            print(json.dumps(receipt))
            return 0 if result["state"] == "accepted" else 1
