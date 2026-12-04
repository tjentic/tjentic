import argparse
import asyncio
import json
import sqlite3
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock, call
from uuid import UUID

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.sessions.codex import (
    Codex,
    Model,
    ModelSettings,
    OpenedSession,
    Session,
    TerminalLaunch,
)
from tjentic.terminal import Kitty
from tjentic.workflows.delivery import deliver
from tjentic.workflows.handoff import dispatch, handoff, offer, transfer
from tjentic.workflows.lanes import Lane, LaneChoice
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import (
    database,
    find_item,
    item,
    item_title,
)

SENDER = "019a0000-0000-7000-8000-000000000001"
RECEIVER = UUID("019a0000-0000-7000-8000-000000000002")


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("fail_first", [False, True])
def test_handoff_assigns_once_and_opens_the_recipient_with_the_task(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    fail_first: bool,
) -> None:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    monkeypatch.chdir(repo)
    config = tmp_path / "lanes.toml"
    config.write_text(
        "".join(f'[codex.L{i}]\neffort="low"\n' for i in range(1, 7)), encoding="utf-8"
    )
    state = tmp_path / "state"
    host = AsyncMock(spec=Codex)
    session = Session(RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC))
    host.create.return_value = OpenedSession(
        session, ModelSettings("gpt-6.2-sol", "low")
    )
    host.find.return_value = session
    history = tmp_path / "codex.jsonl"
    host.transcript.return_value = history
    host.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(RECEIVER)), ModelSettings("gpt-6.2-sol", "low")
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjentic.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjentic.sessions.codex.connect", connection)
    terminal = MagicMock(spec=Kitty)
    task = "Review the parser change"
    args = argparse.Namespace(
        item=task,
        next=task,
        accept=None,
        retry=None,
        cancel=None,
        to=None,
        lane=Lane.L3,
        reason="Inspect parser.",
        title="Parser review",
    )

    async def run() -> None:
        if fail_first:
            terminal.open_tab.side_effect = TjenticError("Kitty launch failed.")
            with pytest.raises(TjenticError, match="Kitty launch failed"):
                await handoff(
                    args,
                    ["codex"],
                    state,
                    None,
                    config,
                    terminal,
                    None,
                    Host.CODEX,
                    environment={},
                )
            with database(state) as db:
                pending = db.execute("SELECT * FROM transfers").fetchone()
                assert pending["state"] == "offered"
                assert pending["receiver"] == str(RECEIVER)
                assert not item(db, pending["item"])["thread"]
            terminal.open_tab.side_effect = None
        for _ in range(2):
            assert (
                await handoff(
                    args,
                    ["codex"],
                    state,
                    None,
                    config,
                    terminal,
                    None,
                    Host.CODEX,
                    environment={},
                )
                == 0
            )

    asyncio.run(run())
    assert terminal.open_tab.call_count == (2 if fail_first else 1)
    command = terminal.open_tab.call_args.args[2]
    assert command[2] == "tjentic.workflows.recipient"
    assert command[5:7] == ["Parser review", "codex"]
    assert command.count("--no-daemon") == 1
    assert any(arg.startswith("mcp_servers.tj_watch.command=") for arg in command)
    assert command[-2:] == ["resume", str(RECEIVER)]
    host.create.assert_awaited_once()
    # A retry reuses the thread, and names it again once its tab opens.
    named = call(RECEIVER, "Parser review")
    assert host.name.await_args_list == [named] * (2 if fail_first else 1)
    assert terminal.open_tab.call_args.args[1] == "Parser review"
    prompt = host.terminal_launch.await_args.args[3]
    assert prompt.endswith(f"Assignment:\n{task}")
    assert "--accept" not in prompt
    host.send.assert_not_awaited()
    assert task in capsys.readouterr().out
    identity = command[4]
    with database(state) as db:
        pending = transfer(db, identity)
        assert pending["state"] == "offered"
        assert not item(db, pending["item"])["thread"]
    if fail_first:
        # Kitty's own environment and working directory can differ from the sender's.
        selection = repo / ".tjentic" / "standards.toml"
        selection.parent.mkdir()
        selection.write_text("", encoding="utf-8")
        with monkeypatch.context() as child:
            child.chdir(tmp_path)
            with pytest.raises(TjenticError, match=r"standards\.toml"):
                run_recipient(state, identity, "Tab", ["must-not-run"], {})
        with database(state) as db:
            pending = transfer(db, identity)
            assert pending["state"] == "offered"
            assert not item(db, pending["item"])["thread"]
        selection.unlink()
        asyncio.run(
            handoff(
                args,
                ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                Host.CODEX,
                environment={},
            )
        )
    with pytest.raises(TjenticError, match="closed before submitting"):
        run_recipient(
            state, identity, "Tab", [sys.executable, "-c", "raise SystemExit(1)"], {}
        )
    with database(state) as db:
        pending = transfer(db, identity)
        assert pending["state"] == "offered"
        assert not item(db, pending["item"])["thread"]
    assert (
        asyncio.run(
            handoff(
                args,
                ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                Host.CODEX,
                environment={},
            )
        )
        == 0
    )
    message = {
        "type": "response_item",
        "payload": {
            "role": "user",
            "content": [{"type": "input_text", "text": prompt}],
        },
    }
    script = (
        "from pathlib import Path; import sys; "
        "Path(sys.argv[1]).write_text(sys.argv[2] + '\\n', encoding='utf-8')"
    )
    assert (
        run_recipient(
            state,
            identity,
            "Tab",
            [sys.executable, "-c", script, str(history), json.dumps(message)],
            {},
        )
        == 0
    )
    with database(state) as db:
        saved = transfer(db, identity)
        assert saved["state"] == "accepted"
        assert item(db, saved["item"])["thread"] == str(RECEIVER)
    another = tmp_path / "other"
    subprocess.run(["git", "init", "-q", str(another)], check=True)
    monkeypatch.chdir(another)
    assert (
        asyncio.run(
            handoff(
                args,
                ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                Host.CODEX,
                environment={},
            )
        )
        == 0
    )
    with database(state) as db:
        separate = find_item(db, another.resolve(), task)
        assert separate is not None
        assert separate["id"] != saved["item"]
        assert not separate["thread"]
    assert terminal.open_tab.call_args.args[0] == another.resolve()


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("accept", "family", "model", "rung"),
    [
        (True, Model.ASTRA, "gpt-6.2-astra", Lane.L1),
        (False, Model.TERRA, "gpt-6.1-terra", Lane.L4),
    ],
)
def test_retry_reconciles_the_receiver_reply_and_only_moves_one_item(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    accept: bool,
    family: Model,
    model: str,
    rung: Lane,
) -> None:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    host = AsyncMock(spec=Codex)
    selected = ModelSettings(model, "low")
    host.create.return_value = OpenedSession(
        Session(RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC)), selected
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjentic.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjentic.sessions.codex.connect", connection)
    config = tmp_path / "tjentic"
    config.mkdir()
    presets = config / "lanes.toml"
    presets.write_text(
        "".join(f'[codex.L{lane}]\neffort="low"\n' for lane in range(1, 7)),
        encoding="utf-8",
    )
    args = argparse.Namespace(to=None, next="Review the repaired file.")
    choice = LaneChoice(rung, "Specific scope.")
    with database(tmp_path / "state") as db:
        with db:
            for name in ("X", "Y"):
                db.execute(
                    "INSERT INTO items(id,name,thread,directory,worktree,git_dir,"
                    "command,phase) "
                    "VALUES(?,?,?,?,?,?,'[]','assigned')",
                    (name, name, SENDER, str(repo), str(repo), str(repo / ".git")),
                )
        request = offer(db, item(db, "X"), args, SENDER)
        identity = request["id"]
        reply = f"TJ ACCEPT {identity}" if accept else "Need the review criteria first."
        host.received.return_value = reply
        db.execute("""
            CREATE TRIGGER cut_power BEFORE UPDATE OF state ON deliveries
            WHEN NEW.state='done' BEGIN SELECT RAISE(ABORT,'interrupt receipt'); END
        """)
        with pytest.raises(sqlite3.IntegrityError, match="interrupt receipt"):
            asyncio.run(
                dispatch(db, ["codex"], request, presets, choice=choice, environment={})
            )
        assert item(db, "X")["thread"] == SENDER
        assert transfer(db, identity)["state"] == "offered"
        assert transfer(db, identity)["receiver"] == str(RECEIVER)

        presets.unlink()
        db.execute("DROP TRIGGER cut_power")
        for _ in range(2):
            asyncio.run(
                dispatch(db, ["codex"], transfer(db, identity), presets, environment={})
            )
        host.create.assert_awaited_once_with(repo, family, effort="low")
        route = db.execute(
            "SELECT lane,model,reason FROM lane_decisions WHERE id=?", (identity,)
        ).fetchone()
        assert route["lane"] == rung and route["model"] == model
        assert route["reason"] == "Specific scope."
        offer_delivery = db.execute(
            "SELECT prompt FROM deliveries WHERE id=?", (identity,)
        ).fetchone()
        host.send.assert_awaited_once_with(
            RECEIVER, identity, offer_delivery["prompt"], selected
        )
        host.acquire.assert_awaited_once_with(RECEIVER, repo)
        final = transfer(db, identity)
        assert final["state"] == ("accepted" if accept else "declined")
        assert bool(final["action_delivery"]) is accept
        assert item(db, "X")["thread"] == (str(RECEIVER) if accept else SENDER)
        if accept:
            assignment = db.execute(
                "SELECT prompt FROM deliveries WHERE id=?", (final["action_delivery"],)
            ).fetchone()["prompt"]
            # A new task needs a title, so the command a recipient copies names one.
            assert "tj handoff 'TASK' --title 'TAB NAME' --lane LANE" in assignment
        assert item(db, "Y")["thread"] == SENDER
        if accept:
            assert offer(db, item(db, "X"), args, SENDER)["id"] == identity
            with pytest.raises(TjenticError, match="does not own"):
                offer(
                    db,
                    item(db, "X"),
                    argparse.Namespace(to=None, next="Different"),
                    SENDER,
                )


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_retry_after_a_failed_first_launch_uses_the_lane_recorded_with_the_offer(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    monkeypatch.chdir(repo)
    config = tmp_path / "lanes.toml"
    config.write_text(
        "".join(f'[codex.L{i}]\neffort="low"\n' for i in range(1, 7)), encoding="utf-8"
    )
    state = tmp_path / "state"
    host = AsyncMock(spec=Codex)
    session = Session(RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC))
    selected = ModelSettings("gpt-6.1-terra", "low")
    host.create.side_effect = [
        TjenticError("Codex could not start."),
        OpenedSession(session, selected),
    ]
    host.transcript.return_value = tmp_path / "codex.jsonl"
    host.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(RECEIVER)), selected
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjentic.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjentic.sessions.codex.connect", connection)
    terminal = MagicMock(spec=Kitty)
    task = "Implement the agreed parser change"
    new = argparse.Namespace(
        item=task,
        next=task,
        accept=None,
        retry=None,
        cancel=None,
        to=None,
        lane=Lane.L4,
        reason="Agreed design.",
        title="Parser change",
    )

    async def run(args: argparse.Namespace) -> int:
        return await handoff(
            args,
            ["codex"],
            state,
            None,
            config,
            terminal,
            None,
            Host.CODEX,
            environment={},
        )

    with pytest.raises(TjenticError, match="could not start"):
        asyncio.run(run(new))
    with database(state) as db:
        pending = db.execute("SELECT * FROM transfers").fetchone()
        identity = pending["id"]
        recorded_lane = db.execute("SELECT * FROM lane_decisions").fetchone()
        assert recorded_lane["id"] == identity
        assert (recorded_lane["lane"], recorded_lane["reason"]) == (
            "L4",
            "Agreed design.",
        )
        assert recorded_lane["thread"] is None

    retry = argparse.Namespace(
        item=None,
        next=None,
        accept=None,
        retry=UUID(identity),
        cancel=None,
        to=None,
        lane=None,
        reason=None,
    )
    assert asyncio.run(run(retry)) == 0
    assert host.create.await_args_list[-1].args == (repo, Model.TERRA)
    assert host.create.await_args_list[-1].kwargs == {"effort": "low"}
    with database(state) as db:
        launched = db.execute("SELECT * FROM lane_decisions").fetchone()
        assert launched["lane"] == "L4"
        assert launched["thread"] == str(RECEIVER)
        assert launched["model"] == "gpt-6.1-terra"
    # Repeating the original command with another lane stays refused.
    other = argparse.Namespace(**{**vars(new), "lane": Lane.L1})
    with pytest.raises(TjenticError, match="different assignment, lane or reason"):
        asyncio.run(run(other))


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_handoff_to_a_thread_in_a_subfolder_starts_the_server_there(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    captions = repo / "captions"
    captions.mkdir()
    host = AsyncMock(spec=Codex)
    host.find.return_value = Session(
        RECEIVER, captions, "", datetime(2026, 1, 1, tzinfo=UTC)
    )
    host.received.return_value = "Need the review criteria first."
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjentic.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjentic.sessions.codex.connect", connection)
    args = argparse.Namespace(to=str(RECEIVER), next="Review the captions.")
    with database(tmp_path / "state") as db:
        with db:
            db.execute(
                "INSERT INTO items(id,name,thread,directory,worktree,git_dir,"
                "command,phase) VALUES('X','X',?,?,?,?,'[]','assigned')",
                (SENDER, str(repo), str(repo), str(repo / ".git")),
            )
        request = offer(db, item(db, "X"), args, SENDER)
        asyncio.run(
            dispatch(db, ["codex"], request, tmp_path / "lanes.toml", environment={})
        )
    served = [call.kwargs.get("directory") for call in connection.call_args_list]
    assert served[-1] == captions.resolve()
    host.acquire.assert_awaited_once_with(RECEIVER, captions.resolve())


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_delivery_that_is_gone_is_a_tj_error(tmp_path: Path) -> None:
    with (
        database(tmp_path / "state") as db,
        pytest.raises(TjenticError, match="No delivery"),
    ):
        asyncio.run(deliver(db, ["codex"], "gone", environment={}))


def _arguments(name: str, title: str | None) -> argparse.Namespace:
    return argparse.Namespace(
        item=name,
        next="Do the work",
        accept=None,
        retry=None,
        cancel=None,
        to=None,
        lane=Lane.L3,
        reason="Specific scope.",
        title=title,
    )


@pytest.fixture
def codex_handoff(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> tuple[Path, Path, MagicMock]:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    monkeypatch.chdir(repo)
    config = tmp_path / "lanes.toml"
    config.write_text(
        "".join(f'[codex.L{i}]\neffort="low"\n' for i in range(1, 7)), encoding="utf-8"
    )
    host = AsyncMock(spec=Codex)
    session = Session(RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC))
    host.create.return_value = OpenedSession(
        session, ModelSettings("gpt-6.2-sol", "low")
    )
    host.find.return_value = session
    host.transcript.return_value = tmp_path / "codex.jsonl"
    host.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(RECEIVER)), ModelSettings("gpt-6.2-sol", "low")
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    monkeypatch.setattr("tjentic.workflows.handoff.connect", connection)
    monkeypatch.setattr("tjentic.sessions.codex.connect", connection)
    return repo, config, MagicMock(spec=Kitty)


def _run(
    args: argparse.Namespace, state: Path, config: Path, terminal: MagicMock
) -> int:
    return asyncio.run(
        handoff(
            args,
            ["codex"],
            state,
            None,
            config,
            terminal,
            None,
            Host.CODEX,
            environment={},
        )
    )


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_an_existing_named_item_is_handed_on_without_a_title(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    with database(state) as db:
        bind_worktree(db, "parser-work", repo, thread="", host=Host.CODEX)

    assert (
        _run(
            _arguments("parser-work", None),
            state,
            config,
            terminal,
        )
        == 0
    )

    assert terminal.open_tab.call_args.args[1] == "parser-work"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_new_task_without_a_title_is_refused_and_leaves_nothing(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    state = tmp_path / "state"

    with pytest.raises(TjenticError, match="--title"):
        _run(_arguments("Review the parser", None), state, config, terminal)

    with database(state) as db:
        assert db.execute("SELECT * FROM item_titles").fetchall() == []
        assert db.execute("SELECT * FROM transfers").fetchall() == []


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_repeat_handoff_of_a_task_reuses_its_stored_title(
    tmp_path: Path,
    codex_handoff: tuple[Path, Path, MagicMock],
    capsys: pytest.CaptureFixture[str],
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    task = "Review the parser"

    assert _run(_arguments(task, "Parser review"), state, config, terminal) == 0
    assert "--title is ignored" not in capsys.readouterr().err
    assert _run(_arguments(task, None), state, config, terminal) == 0
    capsys.readouterr()
    assert _run(_arguments(task, "Other"), state, config, terminal) == 0
    assert "--title is ignored" in capsys.readouterr().err

    assert terminal.open_tab.call_args.args[1] == "Parser review"
    with database(state) as db:
        stored = find_item(db, repo.resolve(), task)
        assert stored is not None
        assert item_title(db, stored["id"]) == "Parser review"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_retry_of_a_new_task_whose_offer_failed_uses_the_stored_title(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    state = tmp_path / "state"
    task = "Review the parser"
    terminal.open_tab.side_effect = TjenticError("Kitty launch failed.")

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        _run(_arguments(task, "Parser review"), state, config, terminal)
    terminal.open_tab.side_effect = None
    assert _run(_arguments(task, None), state, config, terminal) == 0

    assert terminal.open_tab.call_args.args[1] == "Parser review"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_title_given_for_an_existing_untitled_item_is_stored(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    task = "Review the parser"
    with database(state) as db:
        bind_worktree(db, task, repo, thread="", host=Host.CODEX)

    assert _run(_arguments(task, "Parser review"), state, config, terminal) == 0

    assert terminal.open_tab.call_args.args[1] == "Parser review"


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("host", Host)
@pytest.mark.parametrize("requested", [False, True])
def test_a_handoff_names_the_recipient_session_exactly_as_its_tab(
    tmp_path: Path,
    codex_handoff: tuple[Path, Path, MagicMock],
    capsys: pytest.CaptureFixture[str],
    host: Host,
    requested: bool,
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    profile = tmp_path / "claude"
    args = _arguments(
        "Review the parser",
        "-Parser's errors, = and callers",
    )
    if requested:
        args.to = RECEIVER
        saved = profile / "projects" / "saved" / f"{RECEIVER}.jsonl"
        saved.parent.mkdir(parents=True)
        record = {"type": "user", "sessionId": str(RECEIVER), "cwd": str(repo)}
        saved.write_text(json.dumps(record) + "\n", encoding="utf-8")
    server = sys.modules["tjentic.sessions.codex"].connect
    client = server.return_value.__aenter__.return_value

    asyncio.run(
        handoff(
            args,
            ["codex"],
            state,
            None,
            config,
            terminal,
            None,
            host,
            environment={"CLAUDE_CONFIG_DIR": str(profile)},
        )
    )

    _, tab, command, _ = terminal.open_tab.call_args.args
    assert tab == args.title
    assert command[5] == tab
    assert f'"{tab}"' in capsys.readouterr().out
    if host is Host.CLAUDE:
        assert [a for a in command if a.startswith("--name")] == [f"--name={tab}"]
        assert ("--resume" in command) is requested
    else:
        client.name.assert_awaited_once_with(RECEIVER, tab)


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_tab_that_never_opens_leaves_an_existing_codex_session_unnamed(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    args = _arguments("Review the parser", "Parser review")
    args.to = RECEIVER
    server = sys.modules["tjentic.sessions.codex"].connect
    client = server.return_value.__aenter__.return_value
    terminal.open_tab.side_effect = TjenticError("Kitty launch failed.")

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        _run(args, tmp_path / "state", config, terminal)

    client.name.assert_not_awaited()


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_naming_failure_after_the_tab_opened_is_reported_and_not_fatal(
    tmp_path: Path,
    codex_handoff: tuple[Path, Path, MagicMock],
    capsys: pytest.CaptureFixture[str],
) -> None:
    _, config, terminal = codex_handoff
    args = _arguments("Review the parser", "Parser review")
    args.to = RECEIVER
    server = sys.modules["tjentic.sessions.codex"].connect
    client = server.return_value.__aenter__.return_value
    client.name.side_effect = TjenticError("Codex timed out.")

    assert _run(args, tmp_path / "state", config, terminal) == 0

    assert 'was not named "Parser review"' in capsys.readouterr().err


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_an_unconfirmed_tab_still_names_the_existing_codex_session(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    args = _arguments("Review the parser", "Parser review")
    args.to = RECEIVER
    server = sys.modules["tjentic.sessions.codex"].connect
    client = server.return_value.__aenter__.return_value
    terminal.open_tab.side_effect = subprocess.TimeoutExpired("kitten", 10)

    with pytest.raises(TjenticError, match="did not confirm"):
        _run(args, tmp_path / "state", config, terminal)

    client.name.assert_awaited_once_with(RECEIVER, "Parser review")


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("bound", [False, True])
def test_a_tracked_item_is_named_by_its_reference_and_the_callers_words(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock], bound: bool
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    item_name = "tjentic/tjentic#150"
    (repo / ".tjentic").mkdir()
    (repo / ".tjentic" / "tracker.toml").write_text(
        '[trackers.main]\nprovider = "github"\nrepository = "tjentic/tjentic"\n',
        encoding="utf-8",
    )
    if bound:
        with database(state) as db:
            bind_worktree(db, item_name, repo, thread="", host=Host.CODEX)

    with pytest.raises(TjenticError, match="--title"):
        _run(_arguments(item_name, None), state, config, terminal)
    terminal.open_tab.assert_not_called()
    assert (
        _run(_arguments(item_name, "Closeout and tj recover"), state, config, terminal)
        == 0
    )

    assert terminal.open_tab.call_args.args[1] == "tjentic#150 Closeout and tj recover"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_refused_handoff_leaves_an_untitled_item_without_a_title(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    with database(state) as db:
        bound = bind_worktree(db, "parser-work", repo, thread="", host=Host.CODEX)
    config.write_text('[codex.L1]\neffort = "bogus"\n', encoding="utf-8")

    with pytest.raises(TjenticError, match="lane"):
        _run(_arguments("parser-work", "Parser review"), state, config, terminal)

    with database(state) as db:
        assert item_title(db, bound["id"]) is None


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_refused_first_handoff_takes_a_corrected_title_next_time(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    state = tmp_path / "state"
    lanes = config.read_text(encoding="utf-8")
    config.write_text('[codex.L1]\neffort = "bogus"\n', encoding="utf-8")
    task = "Review the parser"
    with pytest.raises(TjenticError, match="lane"):
        _run(_arguments(task, "Wrong words"), state, config, terminal)
    config.write_text(lanes, encoding="utf-8")

    with pytest.raises(TjenticError, match="--title"):
        _run(_arguments(task, None), state, config, terminal)
    assert _run(_arguments(task, "Parser review"), state, config, terminal) == 0

    assert terminal.open_tab.call_args.args[1] == "Parser review"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_an_offer_made_before_titles_is_repeated_without_one(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock]
) -> None:
    _, config, terminal = codex_handoff
    state = tmp_path / "state"
    assert _run(_arguments("#150", "Closeout"), state, config, terminal) == 0
    with database(state) as db, db:
        # As an older build left it.
        db.execute("DELETE FROM item_titles")

    assert _run(_arguments("#150", None), state, config, terminal) == 0


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "item_name", ["1234", "https://dev.azure.com/org/project/_workitems/edit/1234"]
)
def test_a_bound_item_known_only_by_number_or_url_needs_a_title(
    tmp_path: Path, codex_handoff: tuple[Path, Path, MagicMock], item_name: str
) -> None:
    repo, config, terminal = codex_handoff
    state = tmp_path / "state"
    with database(state) as db:
        bind_worktree(db, item_name, repo, thread="", host=Host.CODEX)

    with pytest.raises(TjenticError, match="--title"):
        _run(_arguments(item_name, None), state, config, terminal)

    terminal.open_tab.assert_not_called()
