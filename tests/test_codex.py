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
from tjentic.sessions import codex
from tjentic.sessions.codex import Codex, Model, Session, connect, receipt
from tjentic.sessions.launch import ROUTING_POLICY, ModelSettings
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
            )
        )
    log = scenario.with_suffix(".log").read_text(encoding="utf-8")
    assert '"thread/list"' in log
    assert '"thread/read"' not in log


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "case", ["developer", "combined", "user", "stale", "compacted"]
)
def test_retry_checks_the_current_developer_routing_policy(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, case: str
) -> None:
    identity = UUID(int=1)
    client = Codex(MagicMock(), MagicMock(), {})
    request = AsyncMock()
    monkeypatch.setattr(client, "request", request)
    content = [{"type": "input_text", "text": ROUTING_POLICY}]
    supplied = {
        "stale": "Earlier TJ policy",
        "combined": "Project guidance.\n\n" + ROUTING_POLICY,
    }.get(case, ROUTING_POLICY)
    message = {
        "type": "message",
        "role": "user" if case == "user" else "developer",
        "content": [{"type": "input_text", "text": supplied}],
    }
    history = tmp_path / "history.jsonl"
    history.write_text(
        json.dumps({"type": "response_item", "payload": message}) + "\n",
        encoding="utf-8",
    )
    if case == "compacted":
        with history.open("a", encoding="utf-8") as stream:
            print(json.dumps({"type": "compacted", "payload": {}}), file=stream)
    asyncio.run(client.ensure_routing_policy(identity, history))
    if case in {"developer", "combined"}:
        request.assert_not_awaited()
    else:
        request.assert_awaited_once_with(
            "thread/inject_items",
            {
                "threadId": str(identity),
                "items": [{**message, "role": "developer", "content": content}],
            },
        )


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("launch", ["fresh", "resume", "busy-current", "busy-old"])
def test_managed_codex_launch_delivers_the_current_routing_policy(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, launch: str
) -> None:
    monkeypatch.chdir(tmp_path)
    identity = UUID(int=3)
    native = AsyncMock(spec=Codex)
    native.find.return_value.directory = tmp_path
    native.request.return_value = {
        "config": {"developer_instructions": "Workspace instructions."}
    }
    history = tmp_path / "rollout.jsonl"
    native.transcript.return_value = history
    server = MagicMock()
    server.return_value.__aenter__.return_value = native
    monkeypatch.setattr(codex, "connect", server)
    terminal_start = AsyncMock()
    terminal_start.return_value.wait.return_value = 0
    monkeypatch.setattr("asyncio.create_subprocess_exec", terminal_start)
    if launch.startswith("busy-"):
        native.acquire.side_effect = TjenticError(
            "This thread already has an active writer"
        )
    if launch == "busy-current":
        history.write_text(
            json.dumps(
                {
                    "type": "response_item",
                    "payload": {
                        "role": "developer",
                        "content": [{"type": "input_text", "text": ROUTING_POLICY}],
                    },
                }
            )
            + "\n",
            encoding="utf-8",
        )
    invocation = codex.terminal(
        ["codex"],
        None if launch == "fresh" else identity,
        {},
        watch=Watch(Host.CODEX, tmp_path, tmp_path, tmp_path / "listener"),
    )
    if launch == "busy-old":
        with pytest.raises(TjenticError, match=f"tj codex --resume {identity}"):
            asyncio.run(invocation)
        terminal_start.assert_not_awaited()
        return
    assert asyncio.run(invocation) == 0
    assert terminal_start.await_args is not None
    args = terminal_start.await_args.args
    if launch == "fresh":
        setting = next(a for a in args if a.startswith("developer_instructions="))
        assert (
            json.loads(setting.split("=", 1)[1])
            == "Workspace instructions.\n\n" + ROUTING_POLICY
        )
    else:
        assert str(identity) == args[-1]
    if launch == "resume":
        native.ensure_routing_policy.assert_awaited_once_with(identity, history)
    else:
        native.ensure_routing_policy.assert_not_awaited()
