"""A local Codex process double for history pages and native resume arguments.

Its terminal writes its rollouts after `delay` seconds, then runs on for up to
`linger` seconds, or until `.release` appears beside the scenario, and exits, leaving
`.exited`. Its server answers each listing of a launch's threads as `list_failures`
says in turn: "error" fails it, "die" exits the server, "stall" never answers and
"slow" answers after 1.5 seconds, while any other answer or a listing past the end of
the list is real. The listings are counted across servers, and `after_release` is
the answer to every listing once `.release` exists, as it does when a bind was tried.
A server whose number, from 0 with the terminal's own, is in `stall_initialize` never
answers `initialize`. A server writes its process ID to `.pids` when it gets a
listing. A server that has listed threads leaves `.closed` when its input closes and
takes `server_exit_delay` seconds to exit. A terminal with `announce_stop` says so on
stderr when it is terminated, and with `exit_on_sigint` exits with status 0 on
SIGINT. A terminal sends its parent `signal_parent`, a signal number, just before it
exits.
"""

import json
import os
import signal
import sys
import time
from pathlib import Path


def main() -> int:
    scenario = Path(sys.argv[1])
    config = json.loads(scenario.read_text(encoding="utf-8"))
    log = scenario.with_suffix(".log")
    if "app-server" not in sys.argv[2:]:
        if config.get("exit_on_sigint"):
            # A Ctrl+C ends it at once, cleanly, before TJ can stop it.
            signal.signal(signal.SIGINT, lambda *_: os._exit(0))
        # The interactive terminal: record how TJ started it.
        with log.open("a", encoding="utf-8") as stream:
            launch = {
                "argv": sys.argv[2:],
                "cwd": str(Path.cwd()),
                "host": os.environ.get("TJ_HOST"),
                "inherited_thread": os.environ.get("CODEX_THREAD_ID"),
            }
            print(json.dumps(launch), file=stream)
        if config.get("announce_stop"):

            def stopped(*_: object) -> None:
                print("codex stopped", file=sys.stderr, flush=True)
                os._exit(143)

            signal.signal(signal.SIGTERM, stopped)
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
        release = scenario.with_suffix(".release")
        for _ in range(int(config.get("linger", 0) / 0.02)):
            if release.exists():
                break
            time.sleep(0.02)
        # Tests tell from this whether something happened before Codex exited.
        scenario.with_suffix(".exited").touch()
        if "signal_parent" in config:
            os.kill(os.getppid(), config["signal_parent"])
        return int(config.get("exit_code", 0))
    servers = scenario.with_suffix(".servers")
    # The terminal's own server is the first, and each look starts another.
    started = len(servers.read_text().splitlines()) if servers.exists() else 0
    with servers.open("a", encoding="utf-8") as stream:
        print(json.dumps(sys.argv[2:]), file=stream)
    listed = False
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
            if started in config.get("stall_initialize", []):
                time.sleep(60)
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
            counted = scenario.with_suffix(".lists")
            earlier = len(counted.read_text().splitlines()) if counted.exists() else 0
            with counted.open("a", encoding="utf-8") as stream:
                print(method, file=stream)
            with scenario.with_suffix(".pids").open("a", encoding="utf-8") as stream:
                print(os.getpid(), file=stream)
            plan = config.get("list_failures", [])
            answer = plan[earlier] if earlier < len(plan) else "ok"
            if scenario.with_suffix(".release").exists():
                answer = config.get("after_release", answer)
            listed = True
            if answer == "die":
                return 1
            if answer == "stall":
                time.sleep(60)
            if answer == "slow":
                time.sleep(1.5)
            if answer == "error":
                print(
                    json.dumps(
                        {
                            "id": msg["id"],
                            "error": {"code": -32603, "message": "listing failed"},
                        }
                    ),
                    flush=True,
                )
                continue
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
    if listed:
        # Its input has closed, which is its teardown, and some tests act then.
        scenario.with_suffix(".closed").touch()
        time.sleep(config.get("server_exit_delay", 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
