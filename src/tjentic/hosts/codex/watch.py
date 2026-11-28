import json
import sys
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.watch.native import Watch


def caller(pinned: UUID | None, metadata: object) -> UUID:
    if not isinstance(metadata, dict) or not isinstance(metadata.get("threadId"), str):
        raise TjenticError("Codex did not supply the calling thread ID.")
    identity = UUID(metadata["threadId"])
    if pinned is not None and identity != pinned:
        raise TjenticError("The calling thread differs from the managed session.")
    return identity


def options(watch: Watch, directory: Path, session: UUID | None = None) -> list[str]:
    return [
        "-c",
        "mcp_servers.tj_watch.command=" + json.dumps(sys.executable),
        "-c",
        'mcp_servers.tj_watch.env_vars=["PATH","GH_CONFIG_DIR",'
        '"GH_TOKEN","GITHUB_TOKEN","XDG_CONFIG_HOME"]',
        "-c",
        "mcp_servers.tj_watch.args=" + json.dumps(watch.tool_args(directory, session)),
    ]
