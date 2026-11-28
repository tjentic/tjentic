import json
import subprocess
import sys
from pathlib import Path
from typing import Any
from unittest.mock import AsyncMock
from uuid import UUID

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.terminal import Kitty
from tjentic.watch.native import Watch
from tjentic.watch.tools import response
from tjentic.workflows.handoff import assign_recipient, transfer
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database

OWNER = UUID("019a0000-0000-7000-8000-000000000001")
OTHER = UUID("019a0000-0000-7000-8000-000000000002")
ISSUE = "https://github.com/paper/widget/issues/7"


@pytest.mark.parametrize("host", [Host.CODEX, Host.CLAUDE])
def test_injected_tool_uses_native_identity_and_ignores_model_supplied_owner(
    host: Host, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    watch = Watch(host, tmp_path, tmp_path / "profile", tmp_path / "listener")

    def register(
        self: Watch, session: UUID, directory: Path, item: str, issue: str
    ) -> str:
        assert self is watch
        assert (session, directory, item, issue) == (OWNER, tmp_path, ISSUE, ISSUE)
        return "Registered"

    monkeypatch.setattr(Watch, "register", register)
    pinned = OWNER if host is Host.CLAUDE else None
    request: dict[str, object] = {
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "watch_pull_request",
            "arguments": {"issue": ISSUE, "thread": str(OTHER)},
            "_meta": {"threadId": str(OWNER if host is Host.CODEX else OTHER)},
        },
    }
    assert response(request, watch, tmp_path, pinned) == {
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "content": [{"type": "text", "text": "Registered"}],
            "isError": False,
        },
    }


def test_codex_registration_without_a_native_thread_fails_before_binding(
    tmp_path: Path,
) -> None:
    request: dict[str, object] = {
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "watch_pull_request",
            "arguments": {"issue": ISSUE},
        },
    }
    watch = Watch(Host.CODEX, tmp_path, tmp_path, tmp_path / "missing")
    reply = response(request, watch, tmp_path, None)
    assert reply is not None
    assert reply["result"] == {
        "isError": True,
        "content": [
            {"type": "text", "text": "Codex did not supply the calling thread ID."}
        ],
    }


def test_managed_hosts_advertise_an_explicit_handoff_destination(
    tmp_path: Path,
) -> None:
    for host in Host:
        watch = Watch(host, tmp_path, tmp_path, tmp_path / "unused")
        reply = response({"id": 1, "method": "tools/list"}, watch, tmp_path, OWNER)
        assert reply is not None
        payload = reply["result"]
        assert isinstance(payload, dict)
        tools = {tool["name"]: tool for tool in payload["tools"]}
        assert set(tools) == {"handoff", "watch_pull_request"}
        schema = tools["handoff"]["inputSchema"]
        assert set(schema["required"]) == {"task", "host"}
        assert set(schema["properties"]) == {"task", "host", "item"}
        assert set(schema["properties"]["host"]["enum"]) == {
            host.value for host in Host
        }
        assert not schema["additionalProperties"]


@pytest.mark.parametrize(
    ("host", "pinned", "metadata", "arguments", "message"),
    [
        (Host.CLAUDE, None, {"threadId": str(OWNER)}, {}, "launch session ID"),
        (Host.CODEX, None, {}, {}, "calling thread ID"),
        (Host.CODEX, OWNER, {"threadId": str(OTHER)}, {}, "differs from"),
        (Host.CLAUDE, OWNER, {}, {"task": "go"}, "recipient host"),
        (Host.CLAUDE, OWNER, {}, {"host": "codex", "task": "  "}, "contain text"),
        (
            Host.CLAUDE,
            OWNER,
            {},
            {"host": "codex", "task": "go", "session": str(OTHER)},
            "Unexpected",
        ),
    ],
)
def test_handoff_rejects_invalid_identity_or_selection_before_creating_state(
    tmp_path: Path,
    host: Host,
    pinned: UUID | None,
    metadata: dict[str, str],
    arguments: dict[str, str],
    message: str,
) -> None:
    state = tmp_path / "state"
    watch = Watch(host, state, tmp_path, tmp_path / "unused")
    reply = response(
        {
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "handoff",
                "arguments": arguments,
                "_meta": metadata,
            },
        },
        watch,
        tmp_path,
        pinned,
    )
    assert reply is not None
    payload = reply["result"]
    assert isinstance(payload, dict)
    assert payload["isError"] and message in payload["content"][0]["text"]
    assert not state.exists()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("source", "target"), [(Host.CLAUDE, Host.CODEX), (Host.CODEX, Host.CLAUDE)]
)
def test_handoff_returns_durable_failure_offer_and_native_receipt_on_replay(
    source: Host, target: Host, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    state = tmp_path / "state"
    lanes = tmp_path / "lanes.toml"
    terminal = Kitty("unix:fixture", "37", {})
    watch = Watch(source, state, tmp_path / "profile", listener_path(), lanes, terminal)
    name = "parser"
    assignment = "Inspect this: $(touch nope); keep 'quotes' and\nnewlines."
    with database(state) as db:
        bind_worktree(db, name, root, thread=str(OWNER), host=source)
    launch = AsyncMock(side_effect=TjenticError("The native tab could not start."))
    monkeypatch.setattr("tjentic.workflows.handoff.open_recipient", launch)
    monkeypatch.setattr(Host, "command", lambda host: [host.value])
    request: dict[str, object] = {
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "handoff",
            "arguments": {"host": target.value, "task": assignment, "item": name},
            "_meta": {"threadId": str(OWNER if source is Host.CODEX else OTHER)},
        },
    }

    def invoke() -> dict[str, Any]:
        result = response(
            request, watch, root, OWNER if source is Host.CLAUDE else None
        )
        assert result is not None and isinstance(result["result"], dict)
        return result["result"]

    failed = invoke()
    assert failed["isError"]
    receipt = failed["structuredContent"]
    identity = receipt["transfer_id"]
    assert UUID(identity)
    assert receipt == {
        "transfer_id": identity,
        "state": "offered",
        "item": name,
        "recipient_host": target.value,
        "message": "The native tab could not start.",
    }
    assert json.loads(failed["content"][0]["text"]) == receipt
    assert launch.await_args is not None
    _, actual_state, command, row, config, tab, host, _ = launch.await_args.args
    assert (actual_state, command, config, tab, host) == (
        state,
        [target.value],
        lanes,
        terminal,
        target,
    )
    assert (row["sender"], row["sender_host"], row["next_action"]) == (
        str(OWNER),
        source,
        assignment,
    )
    launch.side_effect = None
    offered = invoke()
    assert not offered["isError"] and offered["structuredContent"]["state"] == "offered"
    assert offered["structuredContent"]["transfer_id"] == identity
    with database(state) as db, db:
        db.execute(
            "INSERT INTO recipient_launches VALUES(?,?,?,?,?)",
            (identity, target, assignment, str(root), str(tmp_path / "history")),
        )
    assert invoke()["structuredContent"]["state"] == "offered"
    assert launch.await_count == 2
    with database(state) as db, db:
        assign_recipient(db, transfer(db, identity), str(OTHER), root, target)
    accepted = invoke()["structuredContent"]
    assert accepted["state"] == "accepted" and accepted["transfer_id"] == identity
    assert launch.await_count == 2
    with database(state) as db:
        assert db.execute("SELECT count(*) FROM transfers").fetchone()[0] == 1


@pytest.mark.parametrize("host", [Host.CLAUDE, Host.CODEX])
def test_recipient_binds_its_own_kitty_window_before_starting_the_native_cli(
    host: Host, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "checkout"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    state, profile = tmp_path / "state", tmp_path / "native-profile"
    lanes = tmp_path / "lanes.toml"
    prompt = "Keep this assignment intact: 'single quotes', --flags, and $HOME."
    history = profile / "projects" / "native-bucket" / f"{OWNER}.jsonl"
    history.parent.mkdir(parents=True)
    data = (
        {
            "type": "user",
            "sessionId": str(OWNER),
            "cwd": str(root),
            "message": {"role": "user", "content": prompt},
        }
        if host is Host.CLAUDE
        else {
            "type": "response_item",
            "payload": {
                "role": "user",
                "content": [{"type": "input_text", "text": prompt}],
            },
        }
    )
    marker = tmp_path / "actual-argv.json"
    child = tmp_path / "child.py"
    child.write_text(
        "import json,sys\nfrom pathlib import Path\n"
        f"Path({str(marker)!r}).write_text(json.dumps(sys.argv[1:]),encoding='utf-8')\n"
        f"Path({str(history)!r}).write_text({(json.dumps(data) + chr(10))!r},"
        "encoding='utf-8')\n",
        encoding="utf-8",
    )
    with database(state) as db, db:
        record = bind_worktree(db, "native item", root, thread=str(OTHER), host=host)
        db.execute(
            "INSERT INTO transfers(id,item,sender,sender_host,receiver,recipient_host,"
            "next_action) "
            "VALUES(?,?,?,?,?,?,?)",
            (str(OTHER), record["id"], str(OTHER), host, str(OWNER), host, prompt),
        )
        location = profile / "projects" if host is Host.CLAUDE else history
        db.execute(
            "INSERT INTO recipient_launches VALUES(?,?,?,?,?)",
            (str(OTHER), host, prompt, str(root), str(location)),
        )
    monkeypatch.setattr(Watch, "call", lambda *args, **kwargs: "")
    env = {
        host.profile_variable: str(profile),
        "KITTY_LISTEN_ON": "unix:recipient",
        "KITTY_WINDOW_ID": "48",
    }
    assert (
        run_recipient(
            state,
            str(OTHER),
            [sys.executable, str(child), "--", prompt],
            env,
            native_prefix=2,
            lanes=lanes,
        )
        == 0
    )
    argv = json.loads(marker.read_text(encoding="utf-8"))
    assert argv[-2:] == ["--", prompt]
    if host is Host.CLAUDE:
        server = json.loads(argv[argv.index("--mcp-config") + 1])["mcpServers"][
            "tj_watch"
        ]
        args = server["args"]
    else:
        entry = next(
            arg for arg in argv if arg.startswith("mcp_servers.tj_watch.args=")
        )
        args = json.loads(entry.partition("=")[2])
    assert args[args.index("--directory") + 1] == str(root)
    assert args[args.index("--profile") + 1] == str(profile)
    assert args[args.index("--session") + 1] == str(OWNER)
    assert args[args.index("--lanes") + 1] == str(lanes)
    bound = json.loads(args[args.index("--terminal") + 1])
    assert (bound["KITTY_LISTEN_ON"], bound["KITTY_WINDOW_ID"]) == (
        "unix:recipient",
        "48",
    )

    header = {"id": 1, "method": "tools/list"}
    invalid = {
        "id": 2,
        "method": "tools/call",
        "params": {"name": "handoff", "arguments": {"task": "x"}},
    }
    server_run = subprocess.run(
        [sys.executable, *args],
        text=True,
        capture_output=True,
        input=json.dumps(header) + "\n" + json.dumps(invalid) + "\n",
        check=True,
        timeout=8,
    )
    listed, rejected = map(json.loads, server_run.stdout.splitlines())
    assert {tool["name"] for tool in listed["result"]["tools"]} == {
        "watch_pull_request",
        "handoff",
    }
    assert rejected["result"]["isError"]
