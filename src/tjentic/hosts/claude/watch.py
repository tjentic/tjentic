import json
import sys
from importlib.resources import files
from pathlib import Path
from uuid import UUID

from tjentic.watch.native import Watch

# Claude keeps a resumed session's original system prompt, so a flag added on resume
# never arrives. The workflow tool's server supplies this on every start instead.
HANDOFF_HINT = (
    "When the user asks to hand off a task, run tj handoff 'TASK'. "
    "For a tracked item run tj handoff ITEM --next ACTION. "
    "Continue the user's other work here."
)


def options(watch: Watch, directory: Path, session: UUID) -> list[str]:
    server = {
        "command": sys.executable,
        "args": watch.tool_args(directory, session, HANDOFF_HINT),
    }
    return [
        "--mcp-config",
        json.dumps({"mcpServers": {"tj_watch": server}}),
        "--plugin-dir",
        str(files("tjentic.watch").joinpath("plugin")),
    ]
