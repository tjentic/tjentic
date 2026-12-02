"""A Claude and Codex double for `tj review`'s two passes.

It records where and how each pass ran, then answers as the scenario says: the
built-in review's text, the second pass's findings, a crash, a hang or a write into
the checkout. As `codex app-server` it answers `model/list`.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path


def _record(scenario: dict[str, object], entry: dict[str, object]) -> None:
    files = sorted(
        str(path.relative_to(Path.cwd()))
        for path in Path.cwd().rglob("*")
        if ".git" not in path.parts and path.is_file()
    )
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=False
    ).stdout.strip()
    entry = {**entry, "cwd": str(Path.cwd()), "head": head, "files": files}
    with Path(str(scenario["log"])).open("a", encoding="utf-8") as stream:
        print(json.dumps(entry), file=stream)


def _app_server() -> int:
    for line in sys.stdin:
        message = json.loads(line)
        if "id" not in message:
            continue
        result: object = {}
        if message["method"] == "model/list":
            result = {"data": [{"model": "gpt-5.6-terra"}], "nextCursor": None}
        print(json.dumps({"id": message["id"], "result": result}), flush=True)
    return 0


def _answer(scenario: dict[str, object], step: str, args: list[str]) -> int:
    behaviour = scenario.get(step, "answer")
    if behaviour == "crash":
        print("the reviewer crashed", file=sys.stderr)
        return 1
    if behaviour == "hang":
        time.sleep(60)
    if behaviour == "write":
        Path("stray.txt").write_text("written by the reviewer\n", encoding="utf-8")
    if step == "native":
        text = str(scenario.get("native_text", "No issues found."))
    else:
        text = json.dumps(scenario.get("findings"))
    if "-o" in args:  # Codex writes its last message to a file.
        Path(args[args.index("-o") + 1]).write_text(text, encoding="utf-8")
        return 0
    result: dict[str, object] = {
        "type": "result",
        "subtype": "success",
        "is_error": behaviour == "error",
        "result": text,
    }
    if step == "judge":
        result["structured_output"] = scenario.get("findings")
    print(json.dumps(result))
    return 0


def main() -> int:
    args = sys.argv[1:]
    if "app-server" in args:
        return _app_server()
    scenario = json.loads(Path(os.environ["FAKE_REVIEWER"]).read_text(encoding="utf-8"))
    client = Path(sys.argv[0]).name
    if client == "claude":
        step = "judge" if "--json-schema" in args else "native"
    else:
        step = "native" if "review" in args else "judge"
    stdin = "" if sys.stdin is None else sys.stdin.read()
    entry = {
        "client": client,
        "step": step,
        "args": args,
        "stdin": stdin,
        "state": os.environ.get("XDG_STATE_HOME"),
        "session": os.environ.get("CLAUDE_CODE_SESSION_ID"),
    }
    _record(scenario, entry)
    return _answer(scenario, step, args)


if __name__ == "__main__":
    sys.exit(main())
