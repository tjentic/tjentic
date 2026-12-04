import os
import signal
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from uuid import UUID

import pytest

from tjentic import tracker
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.watch.native import Watch
from tjentic.watch.tools import response

OWNER = UUID("019a0000-0000-7000-8000-000000000001")
OTHER = UUID("019a0000-0000-7000-8000-000000000002")
ISSUE = "https://github.com/paper/widget/issues/7"


@pytest.mark.parametrize("host", [Host.CODEX, Host.CLAUDE])
def test_injected_tool_uses_native_identity_and_ignores_model_supplied_owner(
    host: Host, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    watch = Watch(
        host, tmp_path, tmp_path / "profile", tmp_path / "listener", tmp_path / "config"
    )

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
    watch = Watch(Host.CODEX, tmp_path, tmp_path, tmp_path / "missing", tmp_path)
    reply = response(request, watch, tmp_path, None)
    assert reply is not None
    assert reply["result"] == {
        "isError": True,
        "content": [
            {"type": "text", "text": "Codex did not supply the calling thread ID."}
        ],
    }


@pytest.mark.parametrize("host", [Host.CODEX, Host.CLAUDE])
def test_both_hosts_offer_item_creation_without_needing_a_session(
    host: Host, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    watch = Watch(
        host,
        tmp_path / "state",
        tmp_path / "profile",
        tmp_path / "tj",
        tmp_path / "config",
    )
    listed = response({"id": 1, "method": "tools/list"}, watch, tmp_path, None)
    assert listed is not None
    tools = listed["result"]
    assert isinstance(tools, dict)
    assert [tool["name"] for tool in tools["tools"]] == [
        "watch_pull_request",
        "create_item",
    ]
    created = '{"ref":"github:github.com/paper/widget:1"}'

    def create(called: Watch, directory: Path, request: dict[str, object]) -> str:
        assert (called, directory) == (watch, tmp_path)
        assert request == {"title": "Fix the login"}
        return created

    monkeypatch.setattr(tracker, "create", create)
    request: dict[str, object] = {
        "id": 2,
        "method": "tools/call",
        "params": {"name": "create_item", "arguments": {"title": "Fix the login"}},
    }
    # Neither a pinned Claude session nor a Codex thread ID is required.
    assert response(request, watch, tmp_path, None) == {
        "jsonrpc": "2.0",
        "id": 2,
        "result": {"content": [{"type": "text", "text": created}], "isError": False},
    }


def test_item_creation_reports_why_nothing_was_created(tmp_path: Path) -> None:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    watch = Watch(
        Host.CODEX, tmp_path / "state", tmp_path, listener_path(), tmp_path / "config"
    )
    request: dict[str, object] = {
        "id": 3,
        "method": "tools/call",
        "params": {"name": "create_item", "arguments": {"title": "Fix the login"}},
    }
    reply = response(request, watch, project, None)
    assert reply is not None
    result = reply["result"]
    assert isinstance(result, dict)
    assert result["isError"] is True
    assert "this project selects no tracker" in result["content"][0]["text"]


@pytest.mark.skipif(
    sys.platform == "win32", reason="the fake listener is a shell script"
)
def test_a_call_returns_while_a_runtime_it_started_keeps_the_listener_output(
    tmp_path: Path,
) -> None:
    listener = tmp_path / "listener"
    stays = tmp_path / "runtime.pid"
    listener.write_text(
        "#!/bin/sh\n"
        f"sleep 600 & echo $! >> {stays}\n"
        "echo Registered\n"
        'echo "it went wrong" >&2\n'
        'test "$5" = ensure\n'
    )
    listener.chmod(0o755)
    watch = Watch(Host.CODEX, tmp_path, tmp_path, listener, tmp_path)
    try:
        with ThreadPoolExecutor() as pool:
            # With pipes, each call would wait for the lingering child to exit.
            captured = pool.submit(watch.call, "ensure", capture=True)
            assert captured.result(timeout=30) == "Registered\n"
            failed = pool.submit(watch.call, "register")
            with pytest.raises(TjenticError, match="it went wrong"):
                failed.result(timeout=30)
    finally:
        # Repeats the skip for mypy, which doesn't read it.
        if sys.platform != "win32":
            for pid in stays.read_text().split():
                os.kill(int(pid), signal.SIGKILL)


@pytest.mark.skipif(
    sys.platform == "win32", reason="the fake listener is a shell script"
)
def test_a_session_starts_without_the_runtime_and_says_why(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    listener = tmp_path / "listener"
    listener.write_text(
        "#!/bin/sh\necho 'no runtime answered within 5 seconds' >&2\nexit 1\n"
    )
    listener.chmod(0o755)

    Watch(Host.CODEX, tmp_path, tmp_path, listener, tmp_path).ensure()

    assert "no runtime answered within 5 seconds" in capsys.readouterr().err
