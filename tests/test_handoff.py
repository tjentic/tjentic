import argparse
import asyncio
import json
import sqlite3
import subprocess
import sys
from collections.abc import Callable, Mapping
from datetime import UTC, datetime
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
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
from tjentic.workflows.handoff import dispatch, handoff, offer, transfer
from tjentic.workflows.lanes import Lane, LaneChoice
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree, workflow
from tjentic.workflows.store import database, find_item, item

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
        successor=False,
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
    assert command[5] == "codex"
    assert command.count("--no-daemon") == 1
    assert any(arg.startswith("mcp_servers.tj_watch.command=") for arg in command)
    assert command[-2:] == ["resume", str(RECEIVER)]
    host.create.assert_awaited_once()
    host.name.assert_awaited_once_with(RECEIVER, task)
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
                run_recipient(state, identity, ["must-not-run"], {})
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
            state, identity, [sys.executable, "-c", "raise SystemExit(1)"], {}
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
        successor=False,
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


def _session_handoff(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> tuple[Path, Path, Callable[..., int]]:
    """A repository, TJ's state and a `tj handoff` run from session SENDER, whose
    recipient tab fails to open, so a run ends at that boundary."""
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    monkeypatch.chdir(repo)
    config = tmp_path / "lanes.toml"
    config.write_text(
        "".join(f'[codex.L{i}]\neffort="low"\n' for i in range(1, 7)), encoding="utf-8"
    )
    state = tmp_path / "state"
    host = AsyncMock(spec=Codex)
    host.find.return_value = Session(
        UUID(SENDER), repo, "", datetime(2026, 1, 1, tzinfo=UTC)
    )
    host.create.return_value = OpenedSession(
        Session(RECEIVER, repo, "", datetime(2026, 1, 1, tzinfo=UTC)),
        ModelSettings("gpt-6.2-sol", "low"),
    )
    host.transcript.return_value = tmp_path / "codex.jsonl"
    host.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(RECEIVER)), ModelSettings("gpt-6.2-sol", "low")
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = host
    for module in ("workflows.handoff", "workflows.runner", "sessions.codex"):
        monkeypatch.setattr(f"tjentic.{module}.connect", connection)
    terminal = MagicMock(spec=Kitty)
    terminal.open_tab.side_effect = TjenticError("Kitty launch failed.")

    def run(
        args: argparse.Namespace,
        caller: str | None = SENDER,
        environment: Mapping[str, str] | None = None,
    ) -> int:
        return asyncio.run(
            handoff(
                args,
                ["codex"],
                state,
                caller,
                config,
                terminal,
                None,
                Host.CODEX,
                environment=environment or {},
            )
        )

    return repo, state, run


def _handoff_args(name: str, *, successor: bool) -> argparse.Namespace:
    return argparse.Namespace(
        item=name,
        next=name,
        accept=None,
        retry=None,
        cancel=None,
        to=None,
        lane=Lane.L1,
        reason="Consequential design.",
        successor=successor,
    )


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_may_not_hand_off_an_item_it_owns(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # 2 December 2026: a session that owned tjentic#150 handed the same design work
    # to a new tab and carried on with other work, leaving two tabs on one item.
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    name = "https://github.com/tjentic/tjentic/issues/150"
    with database(state) as db:
        bind_worktree(db, name, repo, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match=r"already owns .*--successor"):
        run(_handoff_args(name, successor=False))

    with database(state) as db:
        owned = find_item(db, repo, name)
        assert owned is not None
        assert owned["thread"] == SENDER
        assert db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0] == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_successor_handoff_tells_the_sender_to_stop(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    name = "https://github.com/tjentic/tjentic/issues/150"
    with database(state) as db:
        bind_worktree(db, name, repo, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        run(_handoff_args(name, successor=True))

    assert "this session no longer owns it: stop working" in capsys.readouterr().err
    with database(state) as db:
        offered = db.execute("SELECT * FROM transfers").fetchone()
        assert (offered["sender"], offered["state"]) == (SENDER, "offered")


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_reruns_its_handoff_of_a_new_task_after_a_failed_launch(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The sender owns a new task until the recipient accepts it.
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    args = _handoff_args("Review the parser change", successor=False)

    for _ in range(2):
        with pytest.raises(TjenticError, match="Kitty launch failed"):
            run(args)

    with database(state) as db:
        assert db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0] == 1
        task = find_item(db, repo, args.item)
        assert task is not None
        assert task["thread"] == SENDER


ISSUE_150 = "https://github.com/tjentic/tjentic/issues/150"


def _select_github(repo: Path, repository: str = "tjentic/tjentic") -> None:
    (repo / ".tjentic").mkdir(exist_ok=True)
    (repo / ".tjentic" / "tracker.toml").write_text(
        f'[trackers.issues]\nprovider = "github"\nrepository = "{repository}"\n',
        encoding="utf-8",
    )


def _other_worktree(tmp_path: Path) -> Path:
    other = tmp_path / "other"
    subprocess.run(["git", "init", "-q", str(other)], check=True)
    return other


def _transfers(state: Path) -> int:
    with database(state) as db:
        count: int = db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0]
        return count


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "spelling",
    [
        "https://github.com/tjentic/tjentic/pull/150",
        "tjentic/tjentic#150",
        "TJentic/TJentic#150",
        "#150",
    ],
)
def test_a_session_may_not_hand_off_an_owned_item_under_another_spelling(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, spelling: str
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}.*--successor"):
        run(_handoff_args(spelling, successor=False))
    # A successor must name the item exactly: another spelling would be a new item.
    with pytest.raises(TjenticError, match="already owns"):
        run(_handoff_args(spelling, successor=True))

    assert _transfers(state) == 0
    with database(state) as db:
        assert find_item(db, repo, spelling) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("spelling", ["#150", "tjentic/tjentic#150", ISSUE_150])
def test_a_session_may_not_hand_off_an_item_it_owns_in_another_worktree(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, spelling: str
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    other = _other_worktree(tmp_path)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, other, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        run(_handoff_args(spelling, successor=True))

    assert _transfers(state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("successor", [False, True])
def test_a_new_task_that_mentions_an_owned_item_is_refused(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, successor: bool
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread=SENDER, host=Host.CODEX)
    task = "Carry on with the design revision from #150, and address its review"

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        run(_handoff_args(task, successor=successor))

    assert _transfers(state) == 0
    with database(state) as db:
        assert find_item(db, repo, task) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "task",
    [
        "#151",
        "tjentic/other#150",
        "Review the parser change",
        "Review the parser change after tjentic/tjentic#151",
    ],
)
def test_a_session_hands_off_separate_work_while_it_owns_another_item(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, task: str
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        run(_handoff_args(task, successor=False))

    assert _transfers(state) == 1


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_bare_number_names_the_issue_of_each_worktrees_own_repository(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    other = _other_worktree(tmp_path)
    _select_github(other, "tjentic/other")
    with database(state) as db:
        # #150 here is tjentic/other#150, a different issue from this worktree's.
        bind_worktree(db, "#150", other, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        run(_handoff_args("#150", successor=False))
    with pytest.raises(TjenticError, match=r"already owns #150"):
        run(_handoff_args("tjentic/other#150", successor=False))


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_reruns_its_handoff_of_a_task_that_names_an_issue(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    args = _handoff_args("Fix the failing check in #151", successor=False)

    for _ in range(2):
        with pytest.raises(TjenticError, match="Kitty launch failed"):
            run(args)

    assert _transfers(state) == 1


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_handoff_inside_a_client_session_needs_the_session_id(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # `env -u CLAUDE_CODE_SESSION_ID tj handoff` leaves CLAUDECODE set.
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match="Run tj handoff from the session itself"):
        run(_handoff_args(ISSUE_150, successor=True), None, {"CLAUDECODE": "1"})

    assert _transfers(state) == 0


def _run_args(item: str, task: str) -> argparse.Namespace:
    return argparse.Namespace(
        operation="run",
        item=item,
        task=task,
        check=["true"],
        lane=Lane.L1,
        reason="Consequential design.",
    )


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("item", "task"),
    [
        ("#150", "Revise the design"),
        ("design-revision", "Carry on with the design revision from #150"),
        (ISSUE_150, "Revise the design"),
    ],
)
def test_a_session_may_not_run_a_workflow_on_work_it_owns(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, item: str, task: str
) -> None:
    repo, state, _ = _session_handoff(tmp_path, monkeypatch)
    _select_github(repo)
    other = _other_worktree(tmp_path)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, other, thread=SENDER, host=Host.CODEX)

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        asyncio.run(
            workflow(
                _run_args(item, task),
                lambda: ["codex"],
                state,
                tmp_path / "lanes.toml",
                caller=SENDER,
                environment={},
            )
        )

    with database(state) as db:
        assert find_item(db, repo, item) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_workflow_run_inside_a_client_session_needs_the_session_id(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo, state, _ = _session_handoff(tmp_path, monkeypatch)

    with pytest.raises(TjenticError, match="Run tj workflow run from the session"):
        asyncio.run(
            workflow(
                _run_args("#151", "Revise the design"),
                lambda: ["codex"],
                state,
                tmp_path / "lanes.toml",
                caller=None,
                environment={"CLAUDECODE": "1"},
            )
        )

    with database(state) as db:
        assert find_item(db, repo, "#151") is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("successor", [False, True])
def test_a_shell_moves_an_item_a_session_owns_only_as_a_successor(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, successor: bool
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread=SENDER, host=Host.CODEX)

    if successor:
        with pytest.raises(TjenticError, match="Kitty launch failed"):
            run(_handoff_args(ISSUE_150, successor=True), None)
        assert _transfers(state) == 1
    else:
        with pytest.raises(TjenticError, match=rf"Session {SENDER} owns {ISSUE_150}"):
            run(_handoff_args(ISSUE_150, successor=False), None)
        assert _transfers(state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_shell_hands_off_an_item_no_session_owns(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    repo, state, run = _session_handoff(tmp_path, monkeypatch)
    with database(state) as db:
        bind_worktree(db, ISSUE_150, repo, thread="", host=Host.CODEX)

    with pytest.raises(TjenticError, match="Kitty launch failed"):
        run(_handoff_args(ISSUE_150, successor=False), None)
