import asyncio
import json
import sqlite3
import subprocess
import sys
import tomllib
from datetime import UTC, datetime
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import pytest

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.codex.plugins import launch_options
from tjentic.hosts.codex.terminal import recipient
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.sessions import codex
from tjentic.sessions.codex import (
    Codex,
    Model,
    ModelSettings,
    Session,
    TerminalLaunch,
    receipt,
)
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


def settings(options: list[str]) -> dict[str, object]:
    """The configuration Codex reads from `-c` pairs."""
    assert options[::2] == ["-c"] * (len(options) // 2)
    return tomllib.loads("\n".join(options[1::2]))


def profile(checkout: Path) -> dict[str, str]:
    return {"CODEX_HOME": str(checkout.parent / "codex-profile")}


STALE_SELECTION = {
    "marketplaces": {
        "tjentic": {"source_type": "git", "source": "https://example.org/tjentic.git"}
    },
    "plugins": {
        "rust@tjentic": {"enabled": True},
        "rust@tjentic-project": {"enabled": False},
    },
}


def test_launch_options_load_the_current_selection_in_a_stale_branch(
    stale_branch: Path,
) -> None:
    options = launch_options(stale_branch, profile(stale_branch))
    assert settings(options) == STALE_SELECTION


@pytest.mark.parametrize(
    ("levels", "loads"),
    [
        ({}, False),
        ({"project": "trusted"}, True),
        ({"project": "untrusted"}, False),
        ({"stale": "trusted"}, True),
        ({"project": "trusted", "stale": "untrusted"}, False),
        ({"project": "untrusted", "stale": "trusted"}, True),
    ],
)
def test_launch_options_keep_codex_project_trust(
    stale_branch: Path, levels: dict[str, str], loads: bool
) -> None:
    environment = profile(stale_branch)
    (Path(environment["CODEX_HOME"]) / "config.toml").write_text(
        "".join(
            f"[projects.{json.dumps(str(stale_branch.parent / name))}]\n"
            f'trust_level = "{level}"\n'
            for name, level in levels.items()
        ),
        encoding="utf-8",
    )
    assert bool(launch_options(stale_branch, environment)) is loads


def test_launch_options_keep_dotted_names_local_sources_and_refs(
    stale_branch: Path,
) -> None:
    (stale_branch / ".codex/config.toml").write_text(
        '[marketplaces.workshop]\nsource_type = "local"\nsource = "tools"\n'
        'ref = "candidate"\n[plugins."draft.two@workshop"]\nenabled = true\n',
        encoding="utf-8",
    )
    loaded = settings(launch_options(stale_branch, profile(stale_branch)))
    assert loaded["plugins"] == {
        "draft.two@workshop": {"enabled": True},
        "rust@tjentic": {"enabled": True},
    }
    assert isinstance(loaded["marketplaces"], dict)
    assert loaded["marketplaces"]["workshop"] == {
        "source_type": "local",
        "source": str(stale_branch / "tools"),
        "ref": "candidate",
    }


def test_launch_options_are_empty_for_a_missing_directory(tmp_path: Path) -> None:
    assert launch_options(tmp_path / "gone", {}) == []


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_server_that_only_reads_threads_skips_the_selection(
    stale_branch: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (stale_branch / ".codex/config.toml").write_text("not [valid", encoding="utf-8")
    monkeypatch.chdir(stale_branch)
    scenario = tmp_path / "read.json"
    scenario.write_text("{}", encoding="utf-8")
    fake = Path(__file__).parent / "fixtures/codex.py"
    command = [sys.executable, str(fake), str(scenario)]

    async def read_only() -> None:
        async with codex.connect(command, environment=profile(stale_branch)):
            pass

    asyncio.run(read_only())
    started = scenario.with_suffix(".servers").read_text(encoding="utf-8")
    assert json.loads(started) == ["app-server"]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_recipient_in_a_subdirectory_loads_that_directorys_selection(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    nested = root / "captions"
    nested.mkdir()
    identity = UUID("019a0000-0000-7000-8000-000000000002")
    client = AsyncMock(spec=Codex)
    updated = datetime(2026, 1, 1, tzinfo=UTC)
    client.find.return_value = Session(identity, nested, "", updated)
    client.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(identity)), ModelSettings("gpt-6-luna", "low")
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = client
    monkeypatch.setattr(codex, "connect", connection)
    opened = asyncio.run(
        recipient(
            ["codex"],
            root,
            "Check the captions",
            ModelSettings("gpt-6-luna", "low"),
            "Assignment",
            None,
            str(identity),
            {},
            Watch(Host.CODEX, tmp_path, tmp_path, tmp_path, tmp_path),
        )
    )
    assert opened.directory == nested
    served = [call.kwargs.get("directory") for call in connection.call_args_list]
    assert served == [None, nested]
    client.acquire.assert_awaited_once_with(identity, nested)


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
def test_missing_codex_terminal_after_successful_preflight_ends_as_not_started(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, private_state: Path
) -> None:
    monkeypatch.chdir(tmp_path)
    server = MagicMock()
    client = server.return_value.__aenter__.return_value
    client.request = AsyncMock(return_value={"config": {}})
    monkeypatch.setattr(codex, "connect", server)
    watch = Watch(
        Host.CODEX,
        tmp_path / "state",
        private_state / "codex",
        listener_path(),
        tmp_path / "config",
    )
    with pytest.raises(FileNotFoundError, match=r".+"):
        asyncio.run(
            codex.terminal([str(tmp_path / "missing-codex")], None, {}, watch=watch)
        )
    client.request.assert_awaited_once_with("config/read", {"cwd": str(tmp_path)})
    with sqlite3.connect(watch.state / "workflows.sqlite3") as db:
        assert db.execute("SELECT end_reason FROM launches").fetchall() == [
            ("not-started",)
        ]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("selects", [True, False], ids=["selection", "none"])
def test_codex_terminal_says_when_a_selection_gets_no_conventions(
    selects: bool,
    stale_branch: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    private_state: Path,
) -> None:
    directory = stale_branch
    if not selects:
        directory = tmp_path / "plain"
        directory.mkdir()
    monkeypatch.chdir(directory)
    server = MagicMock()
    client = server.return_value.__aenter__.return_value
    client.request = AsyncMock(return_value={"config": {}})
    monkeypatch.setattr(codex, "connect", server)
    # Installing and checking the selection is the plugin check's own test.
    installs = {"rust@tjentic": MagicMock()} if selects else {}
    monkeypatch.setattr(standards, "verified", MagicMock(return_value=installs))
    watch = Watch(
        Host.CODEX,
        tmp_path / "state",
        private_state / "codex",
        listener_path(),
        tmp_path / "config",
    )
    missing = [str(tmp_path / "missing-codex")]
    with pytest.raises(FileNotFoundError, match=r".+"):
        asyncio.run(codex.terminal(missing, None, profile(stale_branch), watch=watch))
    notices = capsys.readouterr().err.count("get no selected conventions")
    assert notices == int(selects)


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("opening", ["create", "acquire"])
def test_thread_opened_through_the_app_server_says_it_gets_no_conventions(
    opening: str,
    stale_branch: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    identity = UUID("019a0000-0000-7000-8000-000000000001")
    directory = stale_branch.resolve()
    thread = {"id": str(identity), "cwd": str(directory), "updatedAt": 1}
    replies: dict[str, dict[str, object]] = {
        "model/list": {"data": [{"model": "gpt-6-luna"}]},
        "thread/start": {
            "model": "gpt-6-luna",
            "reasoningEffort": "low",
            "thread": thread,
        },
        "thread/list": {"data": [thread]},
        "thread/resume": {"thread": thread, "cwd": str(directory)},
    }
    client = Codex(MagicMock(), MagicMock(), profile(stale_branch))
    monkeypatch.setattr(
        client, "request", AsyncMock(side_effect=lambda method, _: replies[method])
    )
    # Installing and checking the selection is the plugin check's own test.
    installs = {"rust@tjentic": MagicMock()}
    monkeypatch.setattr(standards, "verified", MagicMock(return_value=installs))

    if opening == "create":
        asyncio.run(client.create(directory, Model.LUNA, effort="low"))
    else:
        asyncio.run(client.acquire(identity, directory))

    assert capsys.readouterr().err.count("get no selected conventions") == 1


def test_launch_options_read_no_selection_in_an_untrusted_folder(
    stale_branch: Path,
) -> None:
    environment = profile(stale_branch)
    (Path(environment["CODEX_HOME"]) / "config.toml").write_text(
        f'[projects.{json.dumps(str(stale_branch))}]\ntrust_level = "untrusted"\n',
        encoding="utf-8",
    )
    (stale_branch / ".codex/config.toml").write_text("not [valid", encoding="utf-8")
    assert launch_options(stale_branch, environment) == []
