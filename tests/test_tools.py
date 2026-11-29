import subprocess
from pathlib import Path
from uuid import UUID

import pytest

from tjentic import tracker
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
