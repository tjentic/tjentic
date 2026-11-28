import asyncio
import json
import sys
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import pytest

from tjentic.errors import SessionNotFoundError, TjenticError
from tjentic.hosts.codex import terminal
from tjentic.hosts.host import Host
from tjentic.sessions.codex import Codex, Model, Session, connect, receipt
from tjentic.sessions.launch import HANDOFF_HINT, ModelSettings
from tjentic.watch.native import Watch


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_create_resolves_current_release_in_each_family(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    client = Codex(MagicMock(), MagicMock(), {})
    families = [
        (Model.SOL, "gpt-6.10-sol"),
        (Model.ASTRA, "gpt-6.10-astra"),
        (Model.TERRA, "gpt-6.2-terra"),
        (Model.LUNA, "gpt-6-luna"),
    ]
    root = tmp_path.resolve()
    thread = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(root),
        "updatedAt": 1,
    }
    request = AsyncMock(
        side_effect=[
            {
                "data": [{"model": "gpt-6.9-sol"}, {"model": "gpt-6.1-terra"}],
                "nextCursor": "next",
            },
            {
                "data": [
                    {"model": "gpt-6.10-sol"},
                    {"model": "gpt-6.10-astra"},
                    {"model": "gpt-6.2-terra"},
                    {"model": "gpt-6-luna"},
                    {"model": "gpt-9"},
                ],
            },
            *(
                {"model": slug, "reasoningEffort": "high", "thread": thread}
                for _, slug in families
            ),
        ],
    )
    monkeypatch.setattr(client, "request", request)

    async def lookup() -> None:
        for family, slug in families:
            opened = await client.create(root, family, effort="high")
            assert opened.settings.model == slug

    asyncio.run(lookup())
    calls = [call.args for call in request.await_args_list]
    assert [method for method, _ in calls] == ["model/list"] * 2 + ["thread/start"] * 4
    assert [params["model"] for _, params in calls[2:]] == [
        slug for _, slug in families
    ]


@pytest.mark.parametrize("value", [10**40, True, "yesterday"])
def test_invalid_history_dates_are_reported(tmp_path: Path, value: object) -> None:
    metadata = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(tmp_path),
        "updatedAt": value,
    }
    with pytest.raises(TjenticError, match="timestamp"):
        Session.from_thread(metadata)


def test_delivery_requires_matching_user_turn_and_completed_reply() -> None:
    user = {"type": "userMessage", "content": [{"type": "text", "text": "check A"}]}
    reply = {"type": "agentMessage", "text": "check B"}
    items = [user, reply]
    assert receipt([{"status": "completed", "items": items}], "check A") == "check B"
    assert receipt([{"status": "completed", "items": items}], "check B") is None
    with pytest.raises(TjenticError, match="interrupted"):
        receipt([{"status": "interrupted", "items": items}], "check A")


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "case",
    ["reserved", "different-id", "native-origin", "has-turn", "archived", "relative"],
)
def test_retry_reads_only_an_unsubmitted_tj_recipient_in_the_active_profile(
    tmp_path: Path, case: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    identity = UUID("019a0000-0000-7000-8000-000000000001")
    directory = tmp_path / "project"
    profile = tmp_path / "profile"
    directory.mkdir()
    profile.mkdir()
    monkeypatch.chdir(profile)
    folder = "archived_sessions" if case == "archived" else "sessions"
    thread = {
        "id": str(UUID(int=2)) if case == "different-id" else str(identity),
        "cwd": str(directory),
        "updatedAt": 1,
        "originator": "native" if case == "native-origin" else "tjentic",
        "turns": [{"status": "completed"}] if case == "has-turn" else [],
        "path": "sessions/rollout.jsonl"
        if case == "relative"
        else str(profile / folder / "rollout.jsonl"),
    }
    scenario = tmp_path / "native.json"
    scenario.write_text(json.dumps({"thread": thread}), encoding="utf-8")
    fixture = Path(__file__).with_name("fixtures") / "codex.py"

    async def read() -> Session:
        async with connect(
            [sys.executable, str(fixture), str(scenario)],
            directory=directory,
            environment={"CODEX_HOME": str(profile)},
        ) as client:
            return await client.unsubmitted_recipient(identity)

    if case == "reserved":
        assert asyncio.run(read()).id == identity
    else:
        with pytest.raises(
            TjenticError, match=r"requested thread|unsubmitted TJ recipient"
        ):
            asyncio.run(read())
    requests = [
        json.loads(line)
        for line in scenario.with_suffix(".log")
        .read_text(encoding="utf-8")
        .splitlines()
    ]
    assert requests[-1]["params"] == {"threadId": str(identity), "includeTurns": True}


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("previous_launch", [False, True])
def test_explicit_codex_recipient_must_be_in_active_native_history(
    tmp_path: Path, previous_launch: bool
) -> None:
    identity = "019a0000-0000-7000-8000-000000000001"
    scenario = tmp_path / "native.json"
    scenario.write_text('{"pages":[[]]}', encoding="utf-8")
    fixture = Path(__file__).with_name("fixtures") / "codex.py"
    with pytest.raises(SessionNotFoundError, match="active-history Codex session"):
        asyncio.run(
            terminal.recipient(
                [sys.executable, str(fixture), str(scenario)],
                tmp_path,
                "test",
                ModelSettings("model", "low"),
                "review",
                identity if previous_launch else None,
                identity,
                {},
                Watch(Host.CODEX, tmp_path, tmp_path, tmp_path / "unused"),
            )
        )
    log = scenario.with_suffix(".log").read_text(encoding="utf-8")
    assert '"thread/list"' in log
    assert '"thread/read"' not in log


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("role", ["developer", "user"])
def test_retry_injects_the_handoff_hint_once_as_a_developer_message(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, role: str
) -> None:
    identity = UUID(int=1)
    client = Codex(MagicMock(), MagicMock(), {})
    request = AsyncMock()
    monkeypatch.setattr(client, "request", request)
    content = [{"type": "input_text", "text": HANDOFF_HINT}]
    message = {"type": "message", "role": role, "content": content}
    history = tmp_path / "history.jsonl"
    history.write_text(
        json.dumps({"type": "response_item", "payload": message}) + "\n",
        encoding="utf-8",
    )
    asyncio.run(client.inject_handoff(identity, prepared_history=history))
    if role == "developer":
        request.assert_not_awaited()
    else:
        request.assert_awaited_once_with(
            "thread/inject_items",
            {"threadId": str(identity), "items": [{**message, "role": "developer"}]},
        )
