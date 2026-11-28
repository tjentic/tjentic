import json
import sys
from importlib.resources import files
from pathlib import Path
from uuid import UUID

from tjentic.watch.native import Watch


def options(watch: Watch, directory: Path, session: UUID) -> list[str]:
    server = {
        "alwaysLoad": True,
        "command": sys.executable,
        "args": watch.tool_args(directory, session),
    }
    return [
        "--mcp-config",
        json.dumps({"mcpServers": {"tj_watch": server}}),
        "--plugin-dir",
        str(files("tjentic.watch").joinpath("plugin")),
    ]
