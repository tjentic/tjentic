import json
import sys
from importlib.resources import files
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.sessions.launch import ROUTING_POLICY
from tjentic.watch.native import Watch


def caller(pinned: UUID | None, metadata: object) -> UUID:
    if pinned is None:
        raise TjenticError("Claude requires its launch session ID.")
    return pinned


def options(watch: Watch, directory: Path, session: UUID) -> list[str]:
    # Claude keeps its original system prompt on resume and reloads MCP instructions.
    server = {
        "alwaysLoad": True,
        "command": sys.executable,
        "args": watch.tool_args(directory, session, instructions=ROUTING_POLICY),
    }
    return [
        "--mcp-config",
        json.dumps({"mcpServers": {"tj_watch": server}}),
        "--plugin-dir",
        str(files("tjentic.watch").joinpath("plugin")),
    ]
