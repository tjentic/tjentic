"""Obtain the reference text from selected publishers in the disposable CI profile:
each startup hook's context and, for Claude, each selected convention as `tj` composes
it into the system prompt."""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

from native_hosts.registry import Client
from tjentic.hosts.host import Host
from tjentic.standards import conventions


def main() -> None:
    host = Client(sys.argv[1])
    publisher = host.publisher()
    project = Path.cwd()
    env = dict(os.environ)
    selected = publisher.selection(project, env)
    if "--selected" in sys.argv:
        print(json.dumps(selected))
        return
    event = {
        "hook_event_name": "SessionStart",
        "source": "startup",
        "cwd": str(project),
        "session_id": "00000000-0000-4000-b000-000000000001",
    }
    contexts = {}
    for index, (plugin, root, matcher, command) in enumerate(
        publisher.commands(project, set(selected), env)
    ):
        if matcher not in ("", "*") and re.search(matcher, "startup") is None:
            continue
        result = subprocess.run(
            command,
            shell=isinstance(command, str),
            cwd=project,
            env=env | {"PLUGIN_ROOT": str(root), "CLAUDE_PLUGIN_ROOT": str(root)},
            input=json.dumps(event) + "\n",
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
            timeout=30,
        )
        text = result.stdout.strip()
        try:
            payload = json.loads(text)
        except json.JSONDecodeError:
            context = text
        else:
            context = payload.get("hookSpecificOutput", {}).get("additionalContext", "")
        if context.strip():
            contexts[f"{host}/{plugin}/{index}"] = context.strip()
    if host is Client.CLAUDE:
        for convention in conventions(Host.CLAUDE, project, env).items:
            contexts[f"{host}/{convention.plugin}:{convention.name}"] = str(convention)
    print(json.dumps(contexts))


if __name__ == "__main__":
    main()
