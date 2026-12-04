import argparse
import asyncio
import json
import os
import subprocess
import sys
import sysconfig
import traceback
from collections.abc import Callable, Mapping, Sequence
from datetime import UTC, datetime
from importlib.metadata import distribution, version
from pathlib import Path
from typing import NoReturn
from uuid import UUID

from tjentic import folders, review, standards
from tjentic.errors import TjenticError
from tjentic.forwarding import INTERRUPT, STOPS, run_forwarding
from tjentic.git_environment import forget_git_location
from tjentic.hosts.host import Host
from tjentic.hosts.terminal import NATIVE
from tjentic.listener import launcher_path, listener_path
from tjentic.references import is_reference
from tjentic.sessions.lease import profiles
from tjentic.terminal import wait_for_key
from tjentic.title import Title
from tjentic.update import Installation, require_current
from tjentic.update.check import refusal
from tjentic.update.installation import InstallationError
from tjentic.watch.native import Watch
from tjentic.workflows.lanes import MISSING_LANE, Lane, LaneChoice


def _display(value: str) -> str:
    return "".join(character if character.isprintable() else " " for character in value)


def _product_file(parent: Path, name: str) -> Path:
    current = parent / "tjentic" / name
    previous = parent / "tjterm" / name
    if not current.exists() and previous.is_file():
        return previous
    return current


def _codex_command(codex_command: Sequence[str] | None) -> Sequence[str] | None:
    """The Codex command for reading history, or None if Codex is not installed."""
    if codex_command is not None:
        return codex_command
    try:
        return Host.CODEX.command()
    except TjenticError:
        return None


def recover(
    args: argparse.Namespace,
    codex_command: Sequence[str] | None,
    state: Path,
    environment: Mapping[str, str],
) -> int:
    """Reopen sessions in new tabs, list unfinished work, search conversations, or
    resume one session in this terminal, as a tab TJ opened does."""
    codex = _codex_command(codex_command)
    native = [str(listener_path()), "--state", str(state), "recover"]
    native.extend(profiles(environment, codex))
    if args.session is not None:
        return _resume_here(args.session, codex, native, state, environment)
    if args.list or args.search is not None:
        native.extend(["--limit", str(args.limit or 20)])
        if args.json:
            native.append("--json")
        native.append("--list" if args.list else f"--search={args.search}")
        return subprocess.run(native, env=environment, check=False).returncode
    native.extend(["--launcher", str(launcher_path())])
    if args.open:
        native.append("--open")
    # Ctrl-C reaches the listener through the terminal, which prints what it did and
    # exits 130; the other stops are handed on. Where the terminal doesn't reach the
    # listener, as on Windows, Ctrl-C is handed on too.
    windows = sys.platform == "win32"
    return run_forwarding(
        native,
        Path.cwd(),
        environment,
        forwarded=[*STOPS, *([INTERRUPT] if windows else [])],
        ignored=[] if windows else [INTERRUPT],
    )


def _resume_here(
    session: str,
    codex: Sequence[str] | None,
    native: list[str],
    state: Path,
    environment: Mapping[str, str],
) -> int:
    """Resume the session `session` names, an ID or else a name, in this terminal, in
    the directory its host recorded."""
    found = subprocess.run(
        [*native, "--resolve", session],
        capture_output=True,
        text=True,
        encoding="utf-8",
        env=environment,
        check=False,
    )
    if found.returncode:
        raise TjenticError(found.stderr.strip() or "Could not find the session.")
    resolved = json.loads(found.stdout)
    host = Host(resolved["provider"])
    watch = Watch(
        host,
        state,
        host.profile(environment),
        listener_path(),
        folders.config(environment),
    )
    watch.call("ensure")
    command = (codex if host is Host.CODEX else None) or host.command()
    return NATIVE[host].launch(command, UUID(resolved["id"]), environment, watch=watch)


def _held(run: Callable[[], int]) -> int:
    """Run what a tab TJ opened runs, and keep its last words on screen if it fails.

    The tab has no shell behind it, so it closes with its program. An error TJ expects
    is shown by `main`, which waits too; any other failure is shown here with its
    traceback.
    """
    try:
        status = run()
    except (OSError, TjenticError):
        raise
    except Exception:  # noqa: BLE001 - the tab closes on any failure, so show it first
        traceback.print_exc()
        status = 1
    if status != 0:
        wait_for_key()
    return status


def sessions(
    operation: Sequence[str],
    codex_command: Sequence[str] | None,
    state: Path,
    environment: Mapping[str, str],
) -> int:
    """Run a session store command against this user's TJ state."""
    native = [str(listener_path()), "--state", str(state), "sessions", *operation]
    if operation[:1] == ["link"]:
        # A native session found outside TJ is recorded from its host's history first.
        native.extend(profiles(environment, _codex_command(codex_command)))
    return subprocess.run(native, env=environment, check=False).returncode


def items(operation: Sequence[str], state: Path, config: Path, directory: Path) -> int:
    """Create or resolve tracker items for the project containing `directory`."""
    native = [
        str(listener_path()),
        "--state",
        str(state),
        "items",
        f"--config={config}",
        *operation,
    ]
    if operation[:1] == ["create"] and not any(
        word == "--directory" or word.startswith("--directory=") for word in operation
    ):
        native.append(f"--directory={directory}")
    return subprocess.run(native, check=False).returncode


def _command_override(
    host: Host | None, codex_command: Sequence[str] | None
) -> Sequence[str] | None:
    return codex_command if host is Host.CODEX else None


def _installed(
    arguments: Sequence[str], environment: Mapping[str, str]
) -> Installation:
    """This running `tj`'s own install."""
    try:
        return Installation.read(
            distribution("tjentic"), Path(sysconfig.get_path("scripts"))
        )
    except InstallationError as error:
        raise refusal(
            f"can't read how tj was installed: {error}. Nothing started.",
            arguments,
            environment,
        ) from error


def _checks_first(args: argparse.Namespace) -> bool:
    """Whether the command starts a session, writes plugin settings or runs a review."""
    match args.command:
        case "claude" | "codex":
            return True
        case "recover":
            return not (args.list or args.search is not None)
        case "handoff":
            return (
                args.item is not None or args.retry is not None or args.to is not None
            )
        case "workflow":
            return bool(args.operation != "status")
        case "plugins":
            return bool(args.plugins_action == "update" and not args.dry_run)
        case "review":
            return True
        case _:
            return False


def main(
    argv: Sequence[str] | None = None,
    *,
    codex_command: Sequence[str] | None = None,
    installation: Installation | None = None,
    replace: Callable[[str, list[str]], NoReturn] = os.execv,
) -> int:
    forget_git_location(os.environ)
    parser = argparse.ArgumentParser(prog="tj", description="TJentic")
    parser.add_argument(
        "--version", action="version", version=f"tj {version('tjentic')}"
    )
    commands = parser.add_subparsers(dest="command", required=True)
    standards.add_command(commands)
    review.add_command(commands)
    recovery = commands.add_parser(
        "recover",
        help="reopen sessions in new tabs, list unfinished work or search "
        "conversations",
    )
    recovery.add_argument(
        "session",
        nargs="?",
        metavar="SESSION",
        help="resume this session in this terminal: its ID, or else its name. "
        "With nothing given, every session with unfinished work in this folder "
        "and below is reopened, each in a new tab",
    )
    recovery.add_argument("--limit", type=int, help="maximum results (default 20)")
    recovery.add_argument(
        "--json", action="store_true", help="print structured results"
    )
    recovery.add_argument(
        "--search",
        metavar="TEXT",
        help="search the text of saved conversations in this folder and below",
    )
    recovery.add_argument(
        "--list",
        action="store_true",
        help="list the unfinished work in this folder and below, and reopen nothing",
    )
    recovery.add_argument(
        "--open",
        action="store_true",
        help="reopen the sessions in this folder and below whose tab stopped while "
        "open, as at a shutdown or a crash, each in a tab of the current Kitty window",
    )
    # TJ puts this on each tab's command, so a failed start stays on screen.
    recovery.add_argument(
        "--pause-on-error", action="store_true", help=argparse.SUPPRESS
    )
    for name, description in (
        ("codex", "open a TJ-enabled Codex terminal"),
        ("claude", "open a native Claude Code terminal"),
    ):
        launcher = commands.add_parser(name, help=description)
        launcher.add_argument("--resume", type=UUID, metavar="SESSION_ID")
    watch_parser = commands.add_parser(
        "watch", help="receive actionable events for this native session"
    )
    watch_parser.add_argument(
        "--once", action="store_true", help="return after the first event"
    )
    transfer = commands.add_parser("handoff", help="give a task to a new agent tab")
    target = transfer.add_mutually_exclusive_group(required=True)
    target.add_argument("item", nargs="?", metavar="TASK")
    target.add_argument("--retry", type=UUID, metavar="TRANSFER_ID")
    target.add_argument("--cancel", type=UUID, metavar="TRANSFER_ID")
    target.add_argument("--accept", type=UUID, help=argparse.SUPPRESS)
    transfer.add_argument(
        "--to", type=UUID, metavar="THREAD", help="existing recipient in this worktree"
    )
    transfer.add_argument(
        "--next", metavar="ACTION", help="the recipient's next action"
    )
    transfer.add_argument(
        "--title",
        help="a short name for the tab of a task without a tracker item. "
        "A tracked item is named from its tracker",
    )
    transfer.add_argument(
        "--lane",
        type=Lane,
        choices=list(Lane),
        help="the delegation's lane, chosen with agent:lanes; TJ sets the model "
        "and effort. Required with a task or item",
    )
    transfer.add_argument(
        "--reason", help="why the delegation has that lane. Required with --lane"
    )
    transfer.add_argument(
        "--host",
        type=Host,
        choices=list(Host),
        help="provider when starting a handoff from the shell",
    )
    store = commands.add_parser(
        "sessions",
        help="link a session to a tracker item, show sessions, or import TJ Agents",
        add_help=False,
    )
    store.add_argument("operation", nargs=argparse.REMAINDER)
    tracked = commands.add_parser(
        "item",
        help="create a tracker item once in the tracker this project selects, or "
        "approve an Azure DevOps server",
        add_help=False,
    )
    tracked.add_argument("operation", nargs=argparse.REMAINDER)
    managed = commands.add_parser(
        "workflow", help="run an opt-in local check in a bound Codex session"
    )
    operations = managed.add_subparsers(dest="operation", required=True)
    start = operations.add_parser("start", help="bind an item and run its chosen check")
    start.add_argument("item")
    start.add_argument("--thread", required=True, type=UUID)
    run = operations.add_parser(
        "run", help="choose a lane and carry a task through checks"
    )
    run.add_argument("item")
    run.add_argument("--task", required=True, help="the authorized assignment")
    run.add_argument(
        "--lane",
        type=Lane,
        choices=list(Lane),
        help="the delegation's lane, chosen with agent:lanes; TJ sets the model "
        "and effort",
    )
    run.add_argument("--reason", help="why the delegation has that lane")
    for entry in (start, run):
        entry.add_argument(
            "--check", required=True, nargs=argparse.REMAINDER, metavar="ARG"
        )
    for operation in ("resume", "status", "hold", "release", "retry-check"):
        action = operations.add_parser(operation)
        action.add_argument("item")
        if operation == "hold":
            action.add_argument("reason")
    transfer.add_argument(
        "--from",
        dest="sender",
        type=UUID,
        help="sender for an ad hoc item from the shell",
    )
    args = parser.parse_args(argv)
    if args.command == "workflow":
        if args.operation == "start" and not args.check:
            start.error("--check requires a command and its arguments")
        if args.operation == "run" and not args.check:
            run.error("--check requires a command and its arguments")
        if args.operation == "run" and not args.task.strip():
            run.error("--task requires an assignment")
        if (
            args.operation == "run"
            and LaneChoice.stated(args.lane, args.reason) is None
        ):
            run.error(MISSING_LANE)
    if args.command == "handoff":
        if args.item is not None and args.next is None:
            args.next = args.item
        if args.item is not None and (
            not args.item.strip() or not (args.next or "").strip()
        ):
            transfer.error("supply --next ACTION with the item")
        if args.item is not None and LaneChoice.stated(args.lane, args.reason) is None:
            transfer.error(MISSING_LANE)
        if args.title is not None:
            if args.item is None:
                transfer.error("--title goes with a task")
            if is_reference(args.item):
                transfer.error("a tracked item's tab is named from its tracker")
            try:
                Title(args.title)
            except TjenticError as error:
                transfer.error(str(error))
        if (args.retry or args.cancel or args.accept) and (
            args.to
            or args.next
            or args.sender
            or args.host
            or args.title
            or args.lane
            or args.reason
        ):
            transfer.error("retry or cancel takes the saved transfer ID alone")
    if args.command == "recover":
        if args.limit is not None and args.limit < 1:
            recovery.error("--limit must be positive")
        if (args.json or args.limit is not None) and not (
            args.list or args.search is not None
        ):
            recovery.error(
                "--json and --limit shape a list: use them with --list or --search"
            )
        if (
            sum(
                (
                    args.session is not None,
                    args.open,
                    args.list,
                    args.search is not None,
                )
            )
            > 1
        ):
            recovery.error("give one of SESSION, --open, --list and --search")
        if args.pause_on_error and args.session is None:
            recovery.error("--pause-on-error goes with a session")
    try:
        config = folders.config(os.environ)
        workflow_state = _product_file(
            folders.state(os.environ), "workflows.sqlite3"
        ).parent
        if _checks_first(args):
            arguments = list(sys.argv[1:] if argv is None else argv)
            require_current(
                installation or _installed(arguments, os.environ),
                arguments,
                os.environ,
                workflow_state,
                datetime.now(UTC),
                replace,
            )
        if args.command == "plugins":
            standards.run(args, Path.cwd(), os.environ)
            return 0
        if args.command == "review":
            workflow_state.mkdir(mode=0o700, parents=True, exist_ok=True)
            return review.run(
                args, Path.cwd(), os.environ, state=workflow_state, config=config
            )
        if args.command in {"codex", "claude", "watch"}:
            owner = None
            if args.command == "watch":
                host = Host.current(os.environ)
                if host is None:
                    raise TjenticError("Run tj watch inside a managed native session.")
                try:
                    owner = UUID(os.environ.get(host.session_variable, ""))
                except ValueError as error:
                    raise TjenticError(
                        "Run tj watch inside a managed native session."
                    ) from error
            else:
                host = Host(args.command)
            workflow_state.mkdir(mode=0o700, parents=True, exist_ok=True)
            watch = Watch(
                host,
                workflow_state,
                host.profile(os.environ),
                listener_path(),
                config,
            )
            watch.call("ensure")
            if owner is not None:
                watch.call(
                    "watch",
                    "--host",
                    host,
                    "--profile",
                    str(watch.profile),
                    "--thread",
                    str(owner),
                    *(["--once"] if args.once else []),
                )
                return 0
            return NATIVE[host].launch(
                _command_override(host, codex_command) or host.command(),
                args.resume,
                os.environ,
                watch=watch,
            )
        if args.command in {"workflow", "handoff"}:
            import sqlite3

            from tjentic.workflows.runner import workflow

            lanes = _product_file(config.parent, "lanes.toml")
            try:
                if args.command == "handoff":
                    from tjentic.terminal import Kitty
                    from tjentic.workflows.handoff import handoff

                    current = Host.current(os.environ)
                    caller = (
                        os.environ.get(current.session_variable) if current else None
                    )
                    host = args.host or current
                    if current and host is not current:
                        raise TjenticError(
                            "Start the handoff using the sender's provider."
                        )
                    if caller and args.sender and str(args.sender) != caller:
                        raise TjenticError("The sender does not match this session.")
                    socket = os.environ.get("KITTY_LISTEN_ON")
                    window = os.environ.get("KITTY_WINDOW_ID")
                    terminal_target = (
                        Kitty(
                            socket,
                            window,
                            {
                                key: os.environ[key]
                                for key in (
                                    "PATH",
                                    "CODEX_HOME",
                                    "CLAUDE_CONFIG_DIR",
                                    "XDG_CONFIG_HOME",
                                    "XDG_STATE_HOME",
                                    "LOCALAPPDATA",
                                    "APPDATA",
                                )
                                if key in os.environ
                            },
                        )
                        if socket and window and window.isdecimal()
                        else None
                    )
                    return asyncio.run(
                        handoff(
                            args,
                            _command_override(host, codex_command),
                            workflow_state,
                            caller or (str(args.sender) if args.sender else None),
                            lanes,
                            terminal_target,
                            os.environ.get("TJ_HANDOFF"),
                            host,
                            environment=os.environ,
                        )
                    )
                # Only a new task has an owner to check, so other operations
                # ignore the session markers.
                running = Host.current(os.environ) if args.operation == "run" else None
                session = os.environ.get(running.session_variable) if running else None
                return asyncio.run(
                    workflow(
                        args,
                        lambda: codex_command or Host.CODEX.command(),
                        workflow_state,
                        lanes,
                        caller=session or None,
                        environment=os.environ,
                    )
                )
            except sqlite3.Error as error:
                raise TjenticError(str(error)) from error
        workflow_state.mkdir(mode=0o700, parents=True, exist_ok=True)
        if args.command == "sessions":
            return sessions(args.operation, codex_command, workflow_state, os.environ)
        if args.command == "item":
            return items(args.operation, workflow_state, config, Path.cwd())
        if args.pause_on_error:
            return _held(
                lambda: recover(args, codex_command, workflow_state, os.environ)
            )
        return recover(args, codex_command, workflow_state, os.environ)
    except (OSError, TjenticError) as error:
        print(f"tj: {_display(str(error))}", file=sys.stderr)
        if args.command == "recover" and args.pause_on_error:
            wait_for_key()
        # `tj review` keeps 1 for a finding that blocks the merge.
        return 2 if args.command == "review" else 1
    except KeyboardInterrupt:
        return 2 if args.command == "review" else 130
