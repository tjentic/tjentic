import argparse
import asyncio
import json
import os
import sqlite3
import sys
from collections.abc import Mapping
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.hosts.terminal import NATIVE
from tjentic.terminal import Kitty
from tjentic.watch.native import Watch
from tjentic.workflows.handoff import HandoffLaunchError, run_handoff

_TOOL = {
    "name": "watch_pull_request",
    "description": (
        "When the user authorizes finishing an item on merge and its sole remaining "
        "condition is one GitHub PR, register the wait before ending your turn. "
        "TJ discovers the linked PR from the GitHub issue, verifies the checked-out "
        "revision, and records local closeout automatically even after terminal exit."
    ),
    "inputSchema": {
        "type": "object",
        "properties": {
            "issue": {"type": "string", "description": "Canonical GitHub issue URL"},
            "item": {"type": "string", "description": "Existing TJ item name, if any"},
        },
        "required": ["issue"],
        "additionalProperties": False,
    },
}


_HANDOFF = {
    "name": "handoff",
    "description": (
        "Transfer an authorized assignment to a separate native Claude or Codex "
        "session in this checkout. Use the recipient the user requested. An offered "
        "transfer is awaiting a native receipt. Repeating the same assignment and "
        "destination returns its existing transfer."
    ),
    "inputSchema": {
        "type": "object",
        "properties": {
            "host": {"type": "string", "enum": [host.value for host in Host]},
            "task": {"type": "string", "minLength": 1, "description": "The assignment"},
            "item": {
                "type": "string",
                "minLength": 1,
                "description": "Tracked item name",
            },
        },
        "required": ["host", "task"],
        "additionalProperties": False,
    },
}


def _handoff(
    args: dict[str, object],
    watch: Watch,
    session: UUID,
    directory: Path,
    environment: Mapping[str, str],
) -> dict[str, object]:
    if set(args) - {"host", "task", "item"}:
        raise TjenticError("Unexpected handoff arguments.")
    target, task = args.get("host"), args.get("task")
    if not isinstance(target, str) or target not in Host:
        raise TjenticError("Choose a recipient host, claude or codex.")
    item = args.get("item", task)
    if (
        not isinstance(task, str)
        or not task.strip()
        or not isinstance(item, str)
        or not item.strip()
    ):
        raise TjenticError("The assignment and item name must contain text.")
    if watch.lanes is None:
        raise TjenticError("Relaunch the managed terminal to load the handoff tool.")
    request = argparse.Namespace(
        item=item,
        next=task,
        host=Host(target),
        retry=None,
        cancel=None,
        accept=None,
        to=None,
    )
    try:
        outcome = asyncio.run(
            run_handoff(
                request,
                Host.command,
                watch.state,
                str(session),
                watch.lanes,
                watch.terminal,
                None,
                watch.host,
                directory=directory,
                environment=environment,
            )
        )
    except HandoffLaunchError as error:
        outcome = error.outcome
    data = outcome.structured()
    return {
        "structuredContent": data,
        "content": [{"type": "text", "text": json.dumps(data)}],
        "isError": bool(outcome.exit_code),
    }


def response(
    request: dict[str, object],
    watch: Watch,
    directory: Path,
    session: UUID | None,
    *,
    environment: Mapping[str, str] | None = None,
    instructions: str | None = None,
) -> dict[str, object] | None:
    if "id" not in request:
        return None
    envelope = {"jsonrpc": "2.0", "id": request["id"]}
    params = request.get("params", {})
    if not isinstance(params, dict):
        return {**envelope, "error": {"code": -32602, "message": "Invalid params"}}
    result: dict[str, object]
    match request.get("method"):
        case "initialize":
            supported = ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25")
            protocol = params.get("protocolVersion")
            result = {
                "protocolVersion": protocol if protocol in supported else supported[-1],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "tj-watch", "version": "1"},
            }
            if instructions:
                result["instructions"] = instructions
        case "ping":
            result = {}
        case "tools/list":
            result = {"tools": [_TOOL, _HANDOFF]}
        case "tools/call":
            try:
                args = params.get("arguments")
                if not isinstance(args, dict):
                    raise TjenticError("Invalid TJ tool arguments.")
                caller = NATIVE[watch.host].caller(session, params.get("_meta"))
                if params.get("name") == "handoff":
                    result = _handoff(args, watch, caller, directory, environment or {})
                    return {**envelope, "result": result}
                if params.get("name") != _TOOL["name"]:
                    raise TjenticError("Unknown TJ tool.")
                issue = args.get("issue")
                item = args.get("item", issue)
                if not isinstance(issue, str) or not isinstance(item, str):
                    raise TjenticError("Expected a GitHub issue URL and item name.")
                text = watch.register(caller, directory, item, issue)
                failed = False
            except (OSError, TjenticError, ValueError, sqlite3.Error) as error:
                text = str(error)
                failed = True
            result = {"content": [{"type": "text", "text": text}], "isError": failed}
        case _:
            return {
                **envelope,
                "error": {"code": -32601, "message": "Method not found"},
            }
    return {**envelope, "result": result}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", type=Host, required=True)
    parser.add_argument("--state", type=Path, required=True)
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--listener", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--session", type=UUID)
    parser.add_argument("--instructions")
    parser.add_argument("--lanes", type=Path)
    parser.add_argument("--terminal", type=json.loads)
    args = parser.parse_args()
    if args.host == Host.CLAUDE and args.session is None:
        parser.error("Claude requires its launch session ID")
    launch_env = args.terminal or {}
    if not isinstance(launch_env, dict) or not all(
        isinstance(key, str) and isinstance(value, str)
        for key, value in launch_env.items()
    ):
        parser.error("Invalid terminal binding")
    # Native MCP processes can inherit a daemon's environment. Use the launcher binding.
    terminal = Kitty.from_environment(launch_env)
    if terminal:
        os.environ.update(terminal.environment)
    environment = {**os.environ, args.host.profile_variable: str(args.profile)}
    watch = Watch(
        args.host, args.state, args.profile, args.listener, args.lanes, terminal
    )
    for line in sys.stdin:
        try:
            message = json.loads(line)
            if not isinstance(message, dict):
                raise ValueError("invalid request")
            reply = response(
                message,
                watch,
                args.directory,
                args.session,
                environment=environment,
                instructions=args.instructions,
            )
        except ValueError:
            reply = {
                "jsonrpc": "2.0",
                "id": None,
                "error": {"code": -32700, "message": "Invalid JSON request"},
            }
        if reply is not None:
            print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    main()
