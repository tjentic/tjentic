import argparse
import asyncio
import json
import os
import shutil
import subprocess
import sys
from collections.abc import Sequence
from importlib.metadata import version
from pathlib import Path
from uuid import UUID

from tjterm.codex import Session, connect
from tjterm.errors import TjtermError
from tjterm.workspaces import Workspace


def _display(value: str) -> str:
    return "".join(character if character.isprintable() else " " for character in value)


def _show(sessions: list[Session], json_output: bool) -> None:
    if json_output:
        print(
            json.dumps(
                [
                    {
                        "provider": "codex",
                        "id": str(session.id),
                        "cwd": str(session.directory),
                        "title": session.title,
                        "updated_at": int(session.updated_at.timestamp()),
                        "directory_exists": session.directory.is_dir(),
                    }
                    for session in sessions
                ]
            )
        )
        return
    if not sessions:
        print("No matching Codex sessions.")
        return
    for session in sessions:
        when = session.updated_at.strftime("%Y-%m-%d %H:%MZ")
        directory = _display(str(session.directory))
        missing = "" if session.directory.is_dir() else " [directory missing]"
        title = " ".join(_display(session.title).split())[:120] or "(untitled)"
        print(f"codex  {session.id}  {when}  {title}\n  {directory}{missing}")
    print("\nResume one with: tj recover --resume SESSION_ID")


async def _lookup(
    command: Sequence[str], args: argparse.Namespace, directory: Path
) -> list[Session]:
    async with connect(command) as codex:
        if args.resume:
            return [await codex.find(args.resume)]
        scope = None if args.all else Workspace.discover(directory)
        return await codex.search(args.query or "", scope, args.limit or 20)


def recover(args: argparse.Namespace, command: Sequence[str], directory: Path) -> int:
    sessions = asyncio.run(_lookup(command, args, directory))
    if not args.resume:
        _show(sessions, args.json)
        return 0
    session = sessions[0]
    if not session.directory.is_dir():
        raise TjtermError(f"Recorded directory is missing: {session.directory}")
    # An independent native client must acquire Codex's exclusive thread writer lock.
    result = subprocess.run(
        [
            *command,
            "resume",
            "--no-daemon",
            "--cd",
            str(session.directory),
            str(session.id),
        ],
        cwd=session.directory,
        check=False,
    )
    return result.returncode if result.returncode >= 0 else 128 - result.returncode


def main(
    argv: Sequence[str] | None = None, *, codex_command: Sequence[str] | None = None
) -> int:
    parser = argparse.ArgumentParser(prog="tj", description="TJ Term")
    parser.add_argument(
        "--version", action="version", version=f"tj {version('tjterm')}"
    )
    commands = parser.add_subparsers(dest="command", required=True)
    recovery = commands.add_parser(
        "recover", help="find a saved Codex conversation or resume its exact session"
    )
    recovery.add_argument("query", nargs="?", help="text from the conversation")
    recovery.add_argument("--all", action="store_true", help="search across projects")
    recovery.add_argument("--limit", type=int, help="maximum results (default 20)")
    recovery.add_argument(
        "--json", action="store_true", help="print structured search results"
    )
    recovery.add_argument(
        "--resume",
        type=UUID,
        metavar="SESSION_ID",
        help="resume in the recorded directory",
    )
    args = parser.parse_args(argv)
    if args.limit is not None and args.limit < 1:
        recovery.error("--limit must be positive")
    if args.resume and (
        args.query is not None or args.all or args.json or args.limit is not None
    ):
        recovery.error(
            "--resume takes an exact session ID and cannot be combined with a search"
        )
    try:
        if codex_command is None:
            executable = shutil.which("codex.exe" if os.name == "nt" else "codex")
            if executable is None:
                raise TjtermError(
                    "Install the native Codex CLI and make it available on PATH."
                )
            codex_command = [str(Path(executable).resolve())]
        return recover(args, codex_command, Path.cwd())
    except (OSError, TjtermError) as error:
        print(f"tj: {_display(str(error))}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
