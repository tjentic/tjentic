import argparse
import asyncio
import json
import shutil
import sqlite3
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path
from sysconfig import get_path
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import pytest

from tjentic.cli import main
from tjentic.errors import SessionNotFoundError, TjenticError
from tjentic.hosts.host import Host
from tjentic.sessions.codex import (
    Codex,
    Model,
    ModelSettings,
    OpenedSession,
    Session,
    TerminalLaunch,
)
from tjentic.sessions.launch import ROUTING_POLICY
from tjentic.terminal import Kitty
from tjentic.watch.native import Watch
from tjentic.workflows.handoff import dispatch, handoff, offer, transfer
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree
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
    host.assess.return_value = '{"kind":"investigation","reason":"Inspect parser."}'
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
    monkeypatch.setattr("tjentic.workflows.lanes.codex.connect", connection)
    terminal = MagicMock(spec=Kitty)
    task = "Review the parser change"
    args = argparse.Namespace(
        item=task,
        next=task,
        accept=None,
        retry=None,
        cancel=None,
        to=None,
        host=Host.CODEX,
    )

    async def run() -> None:
        if fail_first:
            terminal.open_tab.side_effect = TjenticError("Kitty launch failed.")
            with pytest.raises(TjenticError, match="Kitty launch failed"):
                await handoff(
                    args,
                    lambda host: ["codex"],
                    state,
                    None,
                    config,
                    terminal,
                    None,
                    None,
                    environment={},
                )
            with database(state) as db:
                pending = db.execute("SELECT * FROM transfers").fetchone()
                assert pending["state"] == "offered"
                assert pending["receiver"] == str(RECEIVER)
                assert not item(db, pending["item"])["thread"]
            terminal.open_tab.side_effect = None
            host.find.side_effect = SessionNotFoundError("No user turn yet.")
            host.unsubmitted_recipient.return_value = session
        for _ in range(2):
            assert (
                await handoff(
                    args,
                    lambda host: ["codex"],
                    state,
                    None,
                    config,
                    terminal,
                    None,
                    None,
                    environment={},
                )
                == 0
            )

    asyncio.run(run())
    assert terminal.open_tab.call_count == (2 if fail_first else 1)
    if fail_first:
        host.unsubmitted_recipient.assert_awaited_once_with(RECEIVER)
    command = terminal.open_tab.call_args.args[2]
    assert command[2] == "tjentic.workflows.recipient"
    assert command[5:9] == ["--native-command", "1", str(config), "codex"]
    assert command[-2:] == ["resume", str(RECEIVER)]
    host.create.assert_awaited_once()
    host.name.assert_awaited_once_with(RECEIVER, task)
    host.ensure_routing_policy.assert_awaited_with(RECEIVER, history)
    prompt = host.terminal_launch.await_args.args[3]
    assert prompt.endswith(f"Assignment:\n{task}")
    assert "--accept" not in prompt
    host.send.assert_not_awaited()
    assert task in capsys.readouterr().out
    identity = command[4]
    with database(state) as db:
        pending = transfer(db, identity)
        assert pending["state"] == "offered"
        assert pending["sender_host"] is None
        assert pending["recipient_host"] == Host.CODEX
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
                lambda host: ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                None,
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
                lambda host: ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                None,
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
                lambda host: ["codex"],
                state,
                None,
                config,
                terminal,
                None,
                None,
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
    ("accept", "kind", "family", "model", "rung"),
    [
        (True, "critical-design", Model.ASTRA, "gpt-6.2-astra", "L1"),
        (False, "implementation", Model.TERRA, "gpt-6.1-terra", "L4"),
    ],
)
def test_retry_reconciles_the_receiver_reply_and_only_moves_one_item(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    accept: bool,
    kind: str,
    family: Model,
    model: str,
    rung: str,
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
    monkeypatch.setattr("tjentic.workflows.lanes.codex.connect", connection)
    config = tmp_path / "tjentic"
    config.mkdir()
    presets = config / "lanes.toml"
    presets.write_text(
        "".join(f'[codex.L{lane}]\neffort="low"\n' for lane in range(1, 7)),
        encoding="utf-8",
    )
    host.assess.return_value = f'{{"kind":"{kind}","reason":"Specific scope."}}'
    args = argparse.Namespace(to=None, next="Review the repaired file.")
    with database(tmp_path / "state") as db:
        with db:
            for name in ("X", "Y"):
                db.execute(
                    "INSERT INTO items(id,name,thread,directory,worktree,git_dir,"
                    "command,phase) "
                    "VALUES(?,?,?,?,?,?,'[]','assigned')",
                    (name, name, SENDER, str(repo), str(repo), str(repo / ".git")),
                )
        request = offer(
            db,
            item(db, "X"),
            args,
            SENDER,
            sender_host=Host.CODEX,
            recipient_host=Host.CODEX,
        )
        identity = request["id"]
        reply = f"TJ ACCEPT {identity}" if accept else "Need the review criteria first."
        host.received.return_value = reply
        db.execute("""
            CREATE TRIGGER cut_power BEFORE UPDATE OF state ON deliveries
            WHEN NEW.state='done' BEGIN SELECT RAISE(ABORT,'interrupt receipt'); END
        """)
        with pytest.raises(sqlite3.IntegrityError, match="interrupt receipt"):
            asyncio.run(dispatch(db, ["codex"], request, presets, environment={}))
        assert item(db, "X")["thread"] == SENDER
        assert transfer(db, identity)["state"] == "offered"
        assert transfer(db, identity)["receiver"] == str(RECEIVER)

        presets.unlink()
        db.execute("DROP TRIGGER cut_power")
        for _ in range(2):
            asyncio.run(
                dispatch(db, ["codex"], transfer(db, identity), presets, environment={})
            )
        host.assess.assert_awaited_once()
        assert host.assess.await_args.args[-1] is Model.LUNA
        assert host.assess.await_args.kwargs["effort"] == "low"
        host.create.assert_awaited_once_with(repo, family, effort="low")
        route = db.execute(
            "SELECT lane,model FROM lane_decisions WHERE id=?", (identity,)
        ).fetchone()
        assert route["lane"] == rung and route["model"] == model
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
            assert (
                offer(
                    db,
                    item(db, "X"),
                    args,
                    SENDER,
                    sender_host=Host.CODEX,
                    recipient_host=Host.CODEX,
                )["id"]
                == identity
            )
            with pytest.raises(TjenticError, match="does not own"):
                offer(
                    db,
                    item(db, "X"),
                    argparse.Namespace(to=None, next="Different"),
                    SENDER,
                    sender_host=Host.CODEX,
                    recipient_host=Host.CODEX,
                )


@pytest.fixture
def handoff_tree(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    repo = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    monkeypatch.chdir(repo)
    for marker in (
        "TJ_HOST",
        "TJ_HANDOFF",
        "CLAUDECODE",
        *(h.session_variable for h in Host),
    ):
        monkeypatch.delenv(marker, raising=False)
    for host in Host:
        monkeypatch.setenv(host.profile_variable, str(tmp_path / host))
    for variable in ("XDG_STATE_HOME", "LOCALAPPDATA"):
        monkeypatch.setenv(variable, str(tmp_path / "state"))
    for variable in ("XDG_CONFIG_HOME", "APPDATA"):
        monkeypatch.setenv(variable, str(tmp_path / "config"))
    monkeypatch.setenv("KITTY_LISTEN_ON", "fixture")
    monkeypatch.setenv("KITTY_WINDOW_ID", "1")
    return repo


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("origin", list(Host))
@pytest.mark.parametrize("destination", list(Host))
@pytest.mark.parametrize("shell_sender", [False, True], ids=["session", "shell"])
def test_handoff_opens_selected_recipient_and_moves_ownership_after_receipt(
    handoff_tree: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    origin: Host,
    destination: Host,
    shell_sender: bool,
) -> None:
    state = tmp_path / "state" / "tjentic"
    config = tmp_path / "config" / "tjentic" / "lanes.toml"
    config.parent.mkdir(parents=True)
    config.write_text(
        "".join(f'[codex.L{i}]\neffort="low"\n' for i in range(1, 7)), encoding="utf-8"
    )
    if not shell_sender:
        monkeypatch.setenv(origin.session_variable, SENDER)
    monkeypatch.setattr(Host, "command", lambda self: [self.value])
    tab = MagicMock()
    monkeypatch.setattr(Kitty, "open_tab", tab)
    monkeypatch.setattr(Watch, "call", lambda *args, **kwargs: "")
    assessment = '{"kind":"implementation","reason":"Apply the agreed change."}'
    claude_assess = AsyncMock(return_value=assessment)
    monkeypatch.setattr("tjentic.sessions.claude.assess", claude_assess)
    codex = AsyncMock(spec=Codex)
    codex.assess.return_value = assessment
    codex.find.side_effect = lambda identity, **_: Session(
        identity, handoff_tree, "widget", datetime(2026, 1, 1, tzinfo=UTC)
    )
    codex.transcript.return_value = tmp_path / "codex.jsonl"
    codex.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(RECEIVER)), ModelSettings("gpt-6.1-terra", "low")
    )
    server = MagicMock()
    server.return_value.__aenter__.return_value = codex
    monkeypatch.setattr("tjentic.sessions.codex.connect", server)
    history = tmp_path / "claude" / "projects" / "native" / f"{RECEIVER}.jsonl"
    history.parent.mkdir(parents=True)
    record = {"sessionId": str(RECEIVER), "cwd": str(handoff_tree)}
    history.write_text(json.dumps(record) + "\n", encoding="utf-8")
    if origin is Host.CLAUDE:
        history.with_name(f"{SENDER}.jsonl").write_text(
            json.dumps({**record, "sessionId": SENDER}) + "\n", encoding="utf-8"
        )

    args = [
        "handoff",
        "widget",
        "--next",
        "Inspect the change",
        "--host",
        destination,
        "--to",
        str(RECEIVER),
    ]
    if shell_sender:
        args.extend(["--from", SENDER, "--from-host", origin])
    assert main(args) == 0
    lookups = [call.args[0] for call in codex.find.await_args_list]
    assert (UUID(SENDER) in lookups) == (origin is Host.CODEX)
    directory, _, argv, identity = tab.call_args.args
    assert directory == handoff_tree
    assert argv[5:9] == ["--native-command", "1", str(config), destination]
    assert str(RECEIVER) in argv
    if destination is Host.CLAUDE:
        assert argv[argv.index("--system-prompt-snapshot") + 1] == "off"
        assert argv[argv.index("--append-system-prompt") + 1] == ROUTING_POLICY
    else:
        codex.ensure_routing_policy.assert_awaited_once_with(
            RECEIVER, codex.transcript.return_value
        )
    (codex.assess if destination is Host.CODEX else claude_assess).assert_awaited_once()
    (claude_assess if destination is Host.CODEX else codex.assess).assert_not_awaited()
    with database(state) as db:
        offer_row = transfer(db, identity)
        source = item(db, offer_row["item"])
        assert (source["host"], source["thread"]) == (origin, SENDER)
        assert (offer_row["sender_host"], offer_row["recipient_host"]) == (
            origin,
            destination,
        )
        launch = db.execute(
            "SELECT * FROM recipient_launches WHERE transfer=?", (identity,)
        ).fetchone()
        assert launch["host"] == destination
        prompt = launch["prompt"]
    assert prompt.endswith("Assignment:\nInspect the change")
    message = {"role": "user", "content": prompt}
    if destination is Host.CLAUDE:
        entry = {**record, "type": "user", "message": message}
    else:
        history = tmp_path / "codex.jsonl"
        entry = {"type": "response_item", "payload": message}
    with history.open("a", encoding="utf-8") as stream:
        print(json.dumps(entry), file=stream)
    assert (
        run_recipient(
            state,
            identity,
            [sys.executable, "-c", "pass", "--", prompt],
            {h.profile_variable: str(tmp_path / h) for h in Host},
        )
        == 0
    )
    with database(state) as db:
        owner = item(db, offer_row["item"])
        assert (owner["host"], owner["thread"]) == (destination, str(RECEIVER))
        assert transfer(db, identity)["state"] == "accepted"
    assert main(args) == 0
    if shell_sender:
        # A shell can identify the saved sender after the item changes host.
        assert main(args[:-2]) == 0
    replay = installed_handoff(handoff_tree, "--retry", identity)
    assert replay.returncode == 0, replay.stderr
    assert json.loads(replay.stdout)["state"] == "accepted"
    tab.assert_called_once()


@pytest.mark.parametrize("origin", [None, *Host])
def test_installed_handoff_requires_explicit_destination_before_starting(
    handoff_tree: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    origin: Host | None,
) -> None:
    if origin:
        monkeypatch.setenv(origin.session_variable, SENDER)
    result = installed_handoff(handoff_tree, "Inspect the parser")
    assert result.returncode
    assert "--host" in result.stderr
    assert not (tmp_path / "state").exists()


def installed_handoff(tree: Path, *args: str) -> subprocess.CompletedProcess[str]:
    executable = shutil.which("tj", path=get_path("scripts"))
    assert executable is not None
    return subprocess.run(
        [executable, "handoff", *args],
        cwd=tree,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
        timeout=15,
    )


def test_installed_handoff_recovers_the_saved_destination_after_an_interrupted_launch(
    handoff_tree: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    state = tmp_path / "state" / "tjentic"
    with database(state) as db:
        bind_worktree(db, "design", handoff_tree, thread=SENDER, host=Host.CODEX)
    # Keep Git available for worktree verification. No native client or model is needed.
    git = shutil.which("git")
    assert git is not None
    monkeypatch.setenv("PATH", str(Path(git).parent))
    config = tmp_path / "config" / "tjentic" / "lanes.toml"
    config.parent.mkdir(parents=True)
    config.write_text("[", encoding="utf-8")
    args = ["design", "--next", "Review the design", "--host", "claude"]
    monkeypatch.setenv(Host.CLAUDE.session_variable, SENDER)
    assert installed_handoff(handoff_tree, *args).returncode != 0
    monkeypatch.delenv(Host.CLAUDE.session_variable)
    monkeypatch.setenv(Host.CODEX.session_variable, str(RECEIVER))
    assert installed_handoff(handoff_tree, *args).returncode != 0
    with database(state) as db:
        assert db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0] == 0

    # The named item identifies the sender's provider when --from is used from a shell.
    monkeypatch.delenv(Host.CODEX.session_variable)
    first = installed_handoff(handoff_tree, *args, "--from", SENDER)
    assert first.returncode == 1
    with database(state) as db:
        row = db.execute("SELECT * FROM transfers").fetchone()
        assert row is not None, first.stderr
        assert (
            row["sender_host"],
            row["sender"],
            row["recipient_host"],
            row["state"],
        ) == (Host.CODEX, SENDER, Host.CLAUDE, "offered")
        identity = row["id"]
    retry = installed_handoff(handoff_tree, "--retry", identity)
    assert retry.returncode == 1
    assert retry.stderr == first.stderr
    for operation in ("--retry", "--cancel", "--accept"):
        explicit = installed_handoff(
            handoff_tree, operation, identity, "--host", "codex"
        )
        assert explicit.returncode == 2
        assert "saved transfer ID alone" in explicit.stderr
    monkeypatch.setenv(Host.CODEX.session_variable, SENDER)
    conflict = installed_handoff(handoff_tree, *args[:-1], "codex")
    assert conflict.returncode != 0
    assert f"outstanding transfer {identity}" in conflict.stderr
    monkeypatch.delenv(Host.CODEX.session_variable)
    monkeypatch.setenv(Host.CLAUDE.session_variable, SENDER)
    assert installed_handoff(handoff_tree, "--cancel", identity).returncode != 0
    monkeypatch.delenv(Host.CLAUDE.session_variable)
    cancel = installed_handoff(handoff_tree, "--cancel", identity)
    assert cancel.returncode == 0, cancel.stderr
    with database(state) as db:
        rows = db.execute("SELECT id,state,recipient_host FROM transfers").fetchall()
        assert [tuple(row) for row in rows] == [(identity, "cancelled", Host.CLAUDE)]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("matches", [[], [Host.CLAUDE], [Host.CODEX], list(Host)])
def test_shell_handoff_resolves_only_one_exact_native_sender(
    handoff_tree: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    matches: list[Host],
) -> None:
    fixture = Path(__file__).with_name("fixtures") / "codex.py"
    scenario = tmp_path / "sender.json"
    native = {"id": SENDER, "cwd": str(handoff_tree), "updatedAt": 1735689600}
    scenario.write_text(
        json.dumps({"pages": [[native] if Host.CODEX in matches else []]}),
        encoding="utf-8",
    )
    if Host.CLAUDE in matches:
        history = tmp_path / "claude" / "projects" / "native" / f"{SENDER}.jsonl"
        history.parent.mkdir(parents=True)
        history.write_text(
            json.dumps({"sessionId": SENDER, "cwd": str(handoff_tree)}) + "\n",
            encoding="utf-8",
        )
    # Resolve the source and stop before starting the destination.
    git = shutil.which("git")
    assert git is not None
    monkeypatch.setenv("PATH", str(Path(git).parent))
    config = tmp_path / "config" / "tjentic" / "lanes.toml"
    config.parent.mkdir(parents=True)
    config.write_text("[", encoding="utf-8")
    result = main(
        ["handoff", "review", "--host", "claude", "--from", SENDER],
        codex_command=[sys.executable, str(fixture), str(scenario)],
    )
    assert result == 1
    with database(tmp_path / "state" / "tjentic") as db:
        routes = db.execute(
            "SELECT sender_host,recipient_host FROM transfers"
        ).fetchall()
        assert [tuple(row) for row in routes] == (
            [(matches[0], Host.CLAUDE)] if len(matches) == 1 else []
        )
