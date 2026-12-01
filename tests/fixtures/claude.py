"""A local Claude plugin CLI double with the native client's repository-wide installs.

Like Claude Code, it loads the first record of a repository, updates that record from
any worktree only when the plugin's version changed, ignores an install that is already
registered for a directory and uninstalls only the running directory's own record.
"""

import json
import shutil
import subprocess
import sys
from pathlib import Path


def main() -> int:
    scenario = Path(sys.argv[1])
    config = json.loads(scenario.read_text(encoding="utf-8"))
    registry = Path(config["registry"])
    publisher = Path(config["publisher"])
    command, *options = [arg for arg in sys.argv[3:] if arg != "--json"]
    data = (
        json.loads(registry.read_text(encoding="utf-8"))
        if registry.is_file()
        else {"plugins": {}}
    )
    if config.get("noisy"):
        sys.stderr.buffer.write(b"notice \xff\n")
    if command == "list":
        rows = []
        for identity, records in data["plugins"].items():
            rows += [{"enabled": True, **record, "id": identity} for record in records]
        print(json.dumps(rows))
        return 0
    identity = options[0]
    scope = options[options.index("--scope") + 1]
    here = str(Path.cwd())
    with scenario.with_suffix(".log").open("a", encoding="utf-8") as log:
        print(json.dumps([command, scope, here]), file=log)
    records = data["plugins"].setdefault(identity, [])
    own = [r for r in records if (r["scope"], r.get("projectPath")) == (scope, here)]
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        cwd=publisher,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    installed = Path(config["cache"]) / head
    manifest = publisher / ".claude-plugin/plugin.json"
    version = json.loads(manifest.read_text(encoding="utf-8")).get("version", head)
    current = {
        "installPath": str(installed),
        "gitCommitSha": head,
        "version": version,
    }

    def copy() -> None:
        shutil.rmtree(installed, ignore_errors=True)
        shutil.copytree(publisher, installed, ignore=shutil.ignore_patterns(".git"))

    if command == "install" and here == config.get("refuse_install"):
        # Native output is not always valid UTF-8.
        sys.stderr.buffer.write(b"publisher unreachable \xff\n")
        return 1
    if command == "install" and not own:
        copy()
        records.append({"scope": scope, "projectPath": here, **current})
        for record in records:
            record.pop("enabled", None)
    elif command == "update":
        loaded = next(r for r in records if r["scope"] == scope)
        if loaded["version"] != version:
            copy()
            loaded.update(current)
    elif command == "uninstall":
        if here == config.get("refuse_uninstall"):
            sys.stderr.buffer.write(b"removal refused \xff")
            return 1
        if not own:
            print("not installed in local scope", file=sys.stderr)
            return 1
        records.remove(own[0])
    registry.parent.mkdir(parents=True, exist_ok=True)
    registry.write_text(json.dumps(data), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
