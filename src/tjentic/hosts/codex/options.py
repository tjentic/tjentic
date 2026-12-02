import json
import sys
from pathlib import Path

from tjentic.watch.native import Watch


def interactive_options(watch: Watch, directory: Path) -> list[str]:
    """Keep the native writer with the terminal and inject its TJ tools."""
    return [
        "--no-daemon",
        # The tab keeps the title TJ gave it, which is also the session's name.
        "-c",
        "tui.terminal_title=[]",
        "-c",
        "mcp_servers.tj_watch.command=" + json.dumps(sys.executable),
        "-c",
        'mcp_servers.tj_watch.env_vars=["PATH","GH_CONFIG_DIR",'
        '"GH_TOKEN","GITHUB_TOKEN","XDG_CONFIG_HOME",'
        '"AZURE_DEVOPS_EXT_PAT","AZURE_CONFIG_DIR"]',
        # Codex allows a tool 60 seconds by default; creating an item can wait for
        # another caller's create, then for each tracker request's own timeout.
        "-c",
        "mcp_servers.tj_watch.tool_timeout_sec=300",
        "-c",
        "mcp_servers.tj_watch.args=" + json.dumps(watch.tool_args(directory)),
    ]
