"""A local Codex process double for history pages and native resume arguments.

Its terminal writes its rollouts after `delay` seconds, then runs on for `linger`
seconds and exits, leaving `.exited` beside the scenario.
"""

import json
import os
import sys
import time
from pathlib import Path


def main() -> int:
    scenario = Path(sys.argv[1])
    config = json.loads(scenario.read_text(encoding="utf-8"))
    log = scenario.with_suffix(".log")
    if "app-server" not in sys.argv[2:]:
        # The interactive terminal: record how TJ started it.
        with log.open("a", encoding="utf-8") as stream:
            launch = {
                "argv": sys.argv[2:],
                "cwd": str(Path.cwd()),
                "host": os.environ.get("TJ_HOST"),
                "inherited_thread": os.environ.get("CODEX_THREAD_ID"),
            }
            print(json.dumps(launch), file=stream)
        # Codex writes its rollout once the conversation has begun, not at launch.
        time.sleep(config.get("delay", 0))
        for path, roles in config.get("rollouts", {}).items():
            option = next(
                arg for arg in sys.argv if arg.startswith("developer_instructions=")
            )
            instructions = json.loads(option.split("=", 1)[1])
            with Path(path).open("w", encoding="utf-8") as rollout:
                for role in roles:
                    message = {
                        "type": "message",
                        "role": role,
                        "content": [{"type": "input_text", "text": instructions}],
                    }
                    print(
                        json.dumps({"type": "response_item", "payload": message}),
                        file=rollout,
                    )
        time.sleep(config.get("linger", 0))
        # Tests tell from this whether something happened before Codex exited.
        scenario.with_suffix(".exited").touch()
        return int(config.get("exit_code", 0))
    with scenario.with_suffix(".servers").open("a", encoding="utf-8") as stream:
        print(json.dumps(sys.argv[2:]), file=stream)
    for line in sys.stdin:
        msg = json.loads(line)
        method = msg["method"]
        with log.open("a", encoding="utf-8") as stream:
            print(json.dumps(msg), file=stream)
        if method == "initialized":
            continue
        params = msg["params"]
        payload: dict[str, object]
        if method == "initialize":
            payload = {"result": {"userAgent": "synthetic"}}
        elif method == "thread/resume" and "resume_error" in config:
            payload = {"error": {"code": -32600, "message": config["resume_error"]}}
        elif method == "thread/resume":
            thread = {"id": params["threadId"]}
            payload = {"result": {"thread": thread, "cwd": params["cwd"]}}
        elif method in {"thread/inject_items", "config/read"}:
            payload = {"result": {"config": config.get("config", {})}}
        elif method == "thread/read":
            assert set(params) == {"threadId"}
            payload = {"result": {"thread": config["thread"]}}
        elif method == "thread/list" and "cwd" in params:
            assert params["sourceKinds"] == ["cli"]
            pages = config.get("created_pages", [[]])
            index = int(params.get("cursor", 0))
            cursor = str(index + 1) if index + 1 < len(pages) else None
            payload = {"result": {"data": pages[index], "nextCursor": cursor}}
        elif "error" in config:
            payload = {"error": {"code": -32601, "message": config["error"]}}
        else:
            assert params["currentAccountOnly"] is True
            pages = config["pages"]
            index = int(params.get("cursor", 0))
            rows = pages[index]
            if method == "thread/search":
                assert params["searchTerm"] == config["query"]
                rows = [{"thread": row, "snippet": "synthetic hit"} for row in rows]
            else:
                assert method == "thread/list"
                assert params["modelProviders"] == []
            cursor = str(index + 1) if index + 1 < len(pages) else None
            payload = {"result": {"data": rows, "nextCursor": cursor}}
        print(json.dumps({"id": msg["id"], **payload}), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
