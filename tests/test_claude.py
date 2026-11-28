import asyncio
import json
import subprocess
import sys
from functools import partial
from pathlib import Path
from uuid import UUID, uuid4

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.claude import terminal
from tjentic.hosts.host import Host
from tjentic.sessions.claude import launch
from tjentic.sessions.history import SubmittedPrompt
from tjentic.sessions.launch import ROUTING_POLICY, ModelSettings, RecipientLaunch
from tjentic.watch.native import Watch
from tjentic.workflows.recipient import run as run_recipient
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_keeps_the_project_and_forwards_native_resume(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(tmp_path)
    script = (
        "import json, os, sys; print(json.dumps([os.getcwd(), sys.argv[1:], "
        "os.getenv('CLAUDE_CODE_SESSION_ID'), os.getenv('TJ_HOST')])); "
        "sys.exit(23)"
    )
    assert launch([sys.executable, "-c", script], session_id, {}) == 23
    directory, arguments, caller, host = json.loads(capfd.readouterr().out)
    assert directory == str(tmp_path)
    assert host == Host.CLAUDE
    assert UUID(caller) == (session_id or UUID(arguments[1]))
    assert arguments[:2] == ["--resume" if session_id else "--session-id", caller]
    assert arguments[arguments.index("--system-prompt-snapshot") + 1] == "off"
    assert arguments[arguments.index("--append-system-prompt") + 1] == ROUTING_POLICY


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_refuses_incomplete_project_standards_before_opening_claude(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    (tmp_path / ".tjentic").mkdir()
    (tmp_path / ".tjentic" / "standards.toml").write_text("", encoding="utf-8")
    monkeypatch.chdir(tmp_path)
    with pytest.raises(TjenticError, match=r"standards\.toml"):
        launch(["must-not-run"], session_id, {})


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
    assignment = "Inspect the parser."
    settings = ModelSettings("sonnet", "low")

    def prepare(receiver: str | None, requested: str | None) -> RecipientLaunch:
        return asyncio.run(
            terminal.recipient(
                [], tree, "item", settings, assignment, receiver, requested, env
            )
        )

    opened = prepare(None, None)
    identity = str(opened.session)
    assert "--session-id" in opened.arguments
    assert "--session-id" in prepare(identity, None).arguments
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
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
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
    # Only the native process lifecycle and its on-disk receipt are under test.
    monkeypatch.setattr(Watch, "call", lambda *args, **kwargs: "")
    data = json.dumps(
        {
            "type": "user",
            "sessionId": receiver,
            "cwd": str(other),
            "message": {"role": "user", "content": assignment},
        }
    )
    script = (
        "import sys,time; from pathlib import Path; "
        "Path(sys.argv[1]).write_bytes((sys.argv[2] + chr(10)).encode()); "
        "time.sleep(6); Path(sys.argv[3]).touch()"
    )
    with pytest.raises(TjenticError, match="different worktree"):
        run_recipient(
            state,
            handoff,
            [sys.executable, "-c", script, str(history), data, str(marker)],
            {"CLAUDE_CONFIG_DIR": str(profile)},
        )
    assert not marker.exists()
    with database(state) as db:
        row = db.execute(
            "SELECT state,detail FROM transfers WHERE id=?", (handoff,)
        ).fetchone()
        assert row["state"] == "offered"
        assert "different worktree" in row["detail"]
        assert db.execute("SELECT 1 FROM recipient_launches").fetchone() is None
