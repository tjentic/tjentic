import asyncio
import json
import os
import signal
import sqlite3
import subprocess
import sys
from functools import partial
from pathlib import Path
from uuid import UUID, uuid4

import pytest

from tjentic import folders, standards
from tjentic.errors import TjenticError
from tjentic.hosts.claude import terminal
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.plugins.startup import Installation
from tjentic.sessions.claude import (
    HANDOFF_HINT,
    launch,
)
from tjentic.sessions.history import SubmittedPrompt
from tjentic.sessions.launch import ModelSettings, RecipientLaunch
from tjentic.sessions.lease import lease
from tjentic.watch.native import Watch
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database

NO_VENDOR_FEEDBACK = "--disallowedTools=SendFeedback"
NO_STATUS = "--disallowedTools=Bash(gh api *statuses*)"


def environment(private: Path) -> dict[str, str]:
    return {
        "XDG_STATE_HOME": str(private / "xdg_state_home"),
        "LOCALAPPDATA": str(private / "localappdata"),
        "CLAUDE_CONFIG_DIR": str(private / "claude"),
    }


def managed(tmp_path: Path, private: Path) -> Watch:
    return Watch(
        Host.CLAUDE,
        tmp_path / "state",
        private / "claude",
        listener_path(),
        tmp_path / "config",
    )


def save_transcript(private: Path, identity: UUID, directory: Path) -> None:
    projects = private / "claude" / "projects" / "saved"
    projects.mkdir(parents=True)
    record = {
        "type": "user",
        "sessionId": str(identity),
        "cwd": str(directory),
        "message": {"content": "Fix the parser"},
    }
    (projects / f"{identity}.jsonl").write_text(json.dumps(record) + "\n")


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_resumes_in_the_recorded_directory_with_tools_and_identity(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
    private_state: Path,
) -> None:
    recorded = tmp_path / "recorded"
    elsewhere = tmp_path / "elsewhere"
    recorded.mkdir()
    elsewhere.mkdir()
    if session_id is not None:
        save_transcript(private_state, session_id, recorded)
    monkeypatch.chdir(elsewhere if session_id else recorded)
    script = (
        "import json, os, sys; print(json.dumps([os.getcwd(), sys.argv[1:], "
        "os.getenv('CLAUDE_CODE_SESSION_ID'), os.getenv('TJ_HOST'), "
        "os.getenv('CODEX_THREAD_ID')])); sys.exit(23)"
    )
    inherited = {**environment(private_state), "CODEX_THREAD_ID": "parent"}
    watch = managed(tmp_path, private_state)
    assert (
        launch([sys.executable, "-c", script], session_id, inherited, watch=watch) == 23
    )
    directory, arguments, caller, host, parent = json.loads(capfd.readouterr().out)
    assert directory == str(recorded)
    assert (host, parent) == (Host.CLAUDE, None)
    assert UUID(caller) == (session_id or UUID(arguments[1]))
    assert arguments[:2] == ["--resume" if session_id else "--session-id", caller]
    assert arguments[arguments.index("--system-prompt-snapshot") + 1] == "off"
    assert arguments[arguments.index("--append-system-prompt") + 1] == HANDOFF_HINT
    assert "at most 6 words and 32 characters" in HANDOFF_HINT
    # The project selects no plugins, so it has no conventions.
    assert not any("--append-system-prompt-file" in argument for argument in arguments)
    assert NO_VENDOR_FEEDBACK in arguments
    assert NO_STATUS in arguments
    # TJ gave this terminal's tab no title, so it names no session.
    assert not any(argument.startswith("--name") for argument in arguments)
    config = json.loads(arguments[arguments.index("--mcp-config") + 1])
    server = config["mcpServers"]["tj_watch"]
    assert server["alwaysLoad"] is True
    assert "--instructions" not in server["args"]
    with sqlite3.connect(tmp_path / "state" / "workflows.sqlite3") as db:
        rows = db.execute(
            "SELECT s.native_id, s.cwd, l.end_reason FROM launches l"
            " JOIN sessions s ON s.id=l.session"
        ).fetchall()
    assert rows == [(caller, str(recorded), "closed")]


def select_python(monkeypatch: pytest.MonkeyPatch, root: Path) -> None:
    """Stand in for the native host's check of a project that selects `python`."""
    skill = root / "skills" / "conventions" / "domain-design" / "SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text("---\nname: domain-design\n---\n# Records\n", encoding="utf-8")
    (root / "skills" / "tasks" / "review").mkdir(parents=True)
    (root / "skills" / "tasks" / "review" / "SKILL.md").write_text("A task")

    def verified(
        host: Host, directory: Path, environment: object, *, personal: bool
    ) -> dict[str, Installation]:
        assert host is Host.CLAUDE
        return {"python@tjentic": Installation(root, "0" * 40)}

    monkeypatch.setattr(standards, "verified", verified)


def conventions_text(arguments: list[str], private: Path) -> str:
    [option] = [
        argument
        for argument in arguments
        if argument.startswith("--append-system-prompt-file=")
    ]
    path = Path(option.partition("=")[2])
    assert (
        path.parent == folders.state(environment(private)) / "tjentic" / "conventions"
    )
    return path.read_text(encoding="utf-8")


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_puts_the_selected_conventions_in_the_system_prompt(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
    private_state: Path,
) -> None:
    select_python(monkeypatch, tmp_path / "python")
    if session_id is not None:
        save_transcript(private_state, session_id, tmp_path)
    monkeypatch.chdir(tmp_path)
    script = "import json, sys; print(json.dumps(sys.argv[1:]))"
    watch = managed(tmp_path, private_state)
    assert (
        launch(
            [sys.executable, "-c", script],
            session_id,
            environment(private_state),
            watch=watch,
        )
        == 0
    )
    arguments = json.loads(capfd.readouterr().out)
    assert arguments[arguments.index("--append-system-prompt") + 1] == HANDOFF_HINT
    assert conventions_text(arguments, private_state) == (
        '<convention name="python:domain-design">\n# Records\n</convention>\n'
    )


def test_resume_names_the_session_as_the_tab_tj_opened_for_it(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
    private_state: Path,
) -> None:
    identity = uuid4()
    save_transcript(private_state, identity, tmp_path)
    monkeypatch.chdir(tmp_path)
    inherited = environment(private_state)
    watch = managed(tmp_path, private_state)
    title = "-tjentic#310 A tab's name = the session's…"
    with lease(watch, identity, inherited, directory=tmp_path, title=title):
        pass
    script = "import json, sys; print(json.dumps(sys.argv[1:]))"
    assert launch([sys.executable, "-c", script], identity, inherited, watch=watch) == 0
    arguments = json.loads(capfd.readouterr().out)
    assert f"--name={title}" in arguments


def test_missing_claude_executable_ends_its_lease_as_not_started(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, private_state: Path
) -> None:
    identity = uuid4()
    save_transcript(private_state, identity, tmp_path)
    monkeypatch.chdir(tmp_path)
    watch = managed(tmp_path, private_state)
    with pytest.raises(FileNotFoundError, match=r".+"):
        launch(
            [str(tmp_path / "missing-claude")],
            identity,
            environment(private_state),
            watch=watch,
        )
    with sqlite3.connect(watch.state / "workflows.sqlite3") as db:
        assert db.execute("SELECT end_reason FROM launches").fetchall() == [
            ("not-started",)
        ]


def test_resume_refuses_a_missing_directory_before_opening_claude(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, private_state: Path
) -> None:
    identity = UUID("019a0000-0000-7000-8000-000000000001")
    save_transcript(private_state, identity, tmp_path / "deleted")
    monkeypatch.chdir(tmp_path)
    watch = managed(tmp_path, private_state)
    with pytest.raises(TjenticError, match="Recorded directory is missing"):
        launch(["must-not-run"], identity, environment(private_state), watch=watch)


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_refuses_incomplete_project_standards_before_opening_claude(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    (tmp_path / ".tjentic").mkdir()
    (tmp_path / ".tjentic" / "standards.toml").write_text("", encoding="utf-8")
    if session_id is not None:
        save_transcript(private_state, session_id, tmp_path)
    monkeypatch.chdir(tmp_path)
    watch = managed(tmp_path, private_state)
    with pytest.raises(TjenticError, match=r"standards\.toml"):
        launch(["must-not-run"], session_id, environment(private_state), watch=watch)


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_handoff_discovers_late_native_history_and_replays_old_launch_rows(
    tmp_path: Path,
) -> None:
    # Exercise shortened transcript names within the Git for Windows path limit.
    checkout_name = "checkout".ljust(205 - len(str(tmp_path)) - 1, "x")
    tree = tmp_path / checkout_name
    subprocess.run(["git", "init", "-q", str(tree)], check=True)
    profile = tmp_path / "claude"
    env = {"CLAUDE_CONFIG_DIR": str(profile)}
    watch = Watch(
        Host.CLAUDE, tmp_path / "state", profile, listener_path(), tmp_path / "config"
    )
    assignment = "Inspect the parser."
    settings = ModelSettings("sonnet", "low")

    def prepare(receiver: str | None, requested: str | None) -> RecipientLaunch:
        return asyncio.run(
            terminal.recipient(
                [], tree, "item", settings, assignment, receiver, requested, env, watch
            )
        )

    opened = prepare(None, None)
    identity = str(opened.session)
    assert not any(
        "--append-system-prompt-file" in option for option in opened.arguments
    )
    assert "--session-id" in opened.arguments
    assert "--session-id" in prepare(identity, None).arguments
    assert NO_VENDOR_FEEDBACK in opened.arguments
    assert NO_STATUS in opened.arguments
    with pytest.raises(TjenticError, match="No unique saved Claude session"):
        prepare(None, identity)
    projects = profile / "projects"
    history = projects / "provider-chosen-short-name" / f"{identity}.jsonl"
    history.parent.mkdir(parents=True)
    receipt = SubmittedPrompt(
        Host.CLAUDE,
        partial(terminal.history_path, opened.history_location, opened.session, tree),
        identity,
        assignment,
    )
    assert not receipt.visible()
    queue = {"type": "queue-operation", "sessionId": identity, "content": assignment}
    history.write_text(json.dumps(queue) + "\n", encoding="utf-8")
    assert not receipt.visible()
    user = {
        "type": "user",
        "sessionId": identity,
        "cwd": str(tree),
        "message": {"role": "user", "content": assignment},
    }
    with history.open("a", encoding="utf-8") as stream:
        stream.write(json.dumps({**user, "sessionId": str(uuid4())}) + "\n")
        stream.write(json.dumps({**user, "message": {"role": "user", "content": "x"}}))
        stream.write("\n" + json.dumps(user))
    assert not receipt.visible()
    with history.open("a", encoding="utf-8") as stream:
        stream.write("\n")
    assert receipt.visible()
    # A replacement history starts with its own offsets.
    rotated = projects / "replacement" / history.name
    rotated.parent.mkdir()
    history.rename(rotated)
    rotated.unlink()
    rotated.write_text(json.dumps(user) + "\n", encoding="utf-8")
    assert receipt.visible()
    rotated.rename(history)

    assert "--resume" in prepare(identity, None).arguments
    assert "--resume" in prepare(None, identity).arguments

    legacy = projects / ("x" * 280) / history.name
    assert terminal.history_path(legacy, opened.session, tree) == history

    stale = tmp_path / "other-checkout"
    subprocess.run(["git", "init", "-q", str(stale)], check=True)
    history.write_text(json.dumps({**user, "cwd": str(stale)}) + "\n", encoding="utf-8")
    with pytest.raises(TjenticError, match="different worktree"):
        prepare(identity, None)
    with pytest.raises(TjenticError, match="different worktree"):
        terminal.history_path(legacy, opened.session, tree)

    duplicate = projects / "provider-chosen-short-name-2" / history.name
    duplicate.parent.mkdir()
    duplicate.write_text(json.dumps(user) + "\n", encoding="utf-8")
    with pytest.raises(TjenticError, match="No unique saved Claude session"):
        prepare(identity, None)
    with pytest.raises(TjenticError, match="No unique saved Claude session"):
        terminal.history_path(legacy, opened.session, tree)


def test_wrong_live_receipt_stops_the_child_and_releases_the_offer(
    tmp_path: Path,
) -> None:
    tree, other = tmp_path / "tree", tmp_path / "other"
    for directory in (tree, other):
        subprocess.run(["git", "init", "-q", str(directory)], check=True)
    profile = tmp_path / "claude"
    state = tmp_path / "state"
    handoff, receiver = str(uuid4()), str(uuid4())
    assignment = "Inspect the parser."
    history = profile / "projects" / "native-bucket" / f"{receiver}.jsonl"
    marker = tmp_path / "child-finished"
    history.parent.mkdir(parents=True)
    with database(state) as db, db:
        item = bind_worktree(db, "widget", tree, host="claude")
        db.execute(
            "INSERT INTO transfers(id,item,sender,receiver,next_action) "
            "VALUES(?,?,'',?,?)",
            (handoff, item["id"], receiver, assignment),
        )
        db.execute(
            "INSERT INTO recipient_launches VALUES(?,?,?,?,?)",
            (handoff, "claude", assignment, str(tree), str(profile / "projects")),
        )
    data = json.dumps(
        {
            "type": "user",
            "sessionId": receiver,
            "cwd": str(other),
            "message": {"role": "user", "content": assignment},
        }
    )
    script = """
import signal
import sys
import time
from pathlib import Path

def close(signum, frame):
    Path(sys.argv[3]).write_bytes(b"terminated")
    sys.exit(0)

signal.signal(signal.SIGTERM, close)
Path(sys.argv[1]).write_bytes((sys.argv[2] + chr(10)).encode())
time.sleep(6)
Path(sys.argv[3]).write_bytes(b"still running")
"""

    with pytest.raises(TjenticError, match="different worktree"):
        run_recipient(
            state,
            handoff,
            "Parser review",
            [sys.executable, "-c", script, str(history), data, str(marker)],
            {"CLAUDE_CONFIG_DIR": str(profile)},
        )
    if os.name == "posix":
        assert marker.read_bytes() == b"terminated"
    else:
        # Windows terminates the process directly.
        assert not marker.exists()
    with database(state) as db:
        row = db.execute(
            "SELECT state,detail FROM transfers WHERE id=?", (handoff,)
        ).fetchone()
        assert row["state"] == "offered"
        assert "different worktree" in row["detail"]
        assert db.execute("SELECT 1 FROM recipient_launches").fetchone() is None


# Windows has no SIGHUP, and its type stubs say so.
HANG_UP: int | None = getattr(signal, "SIGHUP", None)


@pytest.mark.skipif(HANG_UP is None, reason="POSIX tab hang-up")
def test_closing_the_tab_still_records_that_the_terminal_ran(
    tmp_path: Path, private_state: Path
) -> None:
    recorded = tmp_path / "recorded"
    recorded.mkdir()
    state = tmp_path / "state"
    # The host's terminal closes: the launcher receives SIGHUP while the host runs.
    hang_up = (
        "import os, signal, time; os.kill(os.getppid(), signal.SIGHUP); time.sleep(9)"
    )
    launcher = (
        "import sys\n"
        "from pathlib import Path\n"
        "from tjentic.hosts.host import Host\n"
        "from tjentic.listener import listener_path\n"
        "from tjentic.sessions.claude import launch\n"
        "from tjentic.watch.native import Watch\n"
        "state, profile = Path(sys.argv[1]), Path(sys.argv[2])\n"
        "watch = Watch(Host.CLAUDE, state, profile, listener_path(), state)\n"
        "host = [sys.executable, '-c', sys.argv[3]]\n"
        "launch(host, None, {'CLAUDE_CONFIG_DIR': sys.argv[2]}, watch=watch)\n"
    )
    profile = str(private_state / "claude")
    result = subprocess.run(
        [sys.executable, "-c", launcher, str(state), profile, hang_up],
        cwd=recorded,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert HANG_UP is not None
    assert result.returncode == 128 + HANG_UP, result.stderr
    with sqlite3.connect(state / "workflows.sqlite3") as db:
        ended = db.execute("SELECT end_reason FROM launches").fetchall()
    assert ended == [("closed",)]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_handoff_recipient_gets_the_selected_conventions(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, private_state: Path
) -> None:
    select_python(monkeypatch, tmp_path / "python")
    tree = tmp_path / "checkout"
    subprocess.run(["git", "init", "-q", str(tree)], check=True)
    env = environment(private_state)
    watch = managed(tmp_path, private_state)

    opened = asyncio.run(
        terminal.recipient(
            [],
            tree,
            "item",
            ModelSettings("sonnet", "low"),
            "Inspect the parser.",
            None,
            None,
            env,
            watch,
        )
    )

    assert "python:domain-design" in conventions_text(
        list(opened.arguments), private_state
    )
