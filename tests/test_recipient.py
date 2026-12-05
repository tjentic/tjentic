import json
import subprocess
import sys
from pathlib import Path
from unittest.mock import MagicMock
from uuid import uuid4

import pytest

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.hosts.terminal import NATIVE
from tjentic.sessions import claude
from tjentic.workflows.recipient import run
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database

# A stand-in native process tries to open the same session through the store. It only
# records the submitted prompt when the live recipient keeps its exclusive lease.
_COMPETING_OPEN = """
import json
import os
import sys
from pathlib import Path
from uuid import UUID

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.sessions.lease import lease
from tjentic.watch.native import Watch

state, history, session, record, *assignment = sys.argv[1:]
host = Host(os.environ["TJ_HOST"])
watch = Watch(
    host, Path(state), host.profile(os.environ), listener_path(), Path(state)
)
try:
    with lease(watch, UUID(session), os.environ, directory=Path.cwd()):
        sys.exit("duplicate launch succeeded")
except TjenticError as error:
    if "already open" not in str(error):
        raise

if assignment:
    assert assignment == ["--", "Audit this item."]
    Path(history).write_text(record + "\\n", encoding="utf-8")
"""


@pytest.mark.parametrize("host", Host)
@pytest.mark.parametrize("already_submitted", [False, True])
def test_recipient_owns_the_session_until_its_native_process_exits(
    host: Host, already_submitted: bool, tmp_path: Path, private_state: Path
) -> None:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    state = tmp_path / "state"
    request, receiver = str(uuid4()), str(uuid4())
    task = "Audit this item."
    message = {"role": "user", "content": task}
    if host is Host.CLAUDE:
        location = private_state / "claude" / "projects"
        history = location / "fixture" / f"{receiver}.jsonl"
        history.parent.mkdir(parents=True)
        record = {
            "sessionId": receiver,
            "type": "user",
            "cwd": str(project),
            "message": message,
        }
    else:
        location = history = tmp_path / "rollout.jsonl"
        record = {"type": "response_item", "payload": message}
    if already_submitted:
        history.write_text(json.dumps(record) + "\n", encoding="utf-8")
    with database(state) as db, db:
        item = bind_worktree(db, "widget", project, host=host)
        db.execute(
            "INSERT INTO transfers(id,item,sender,receiver,next_action) "
            "VALUES(?,?,'',?,?)",
            (request, item["id"], receiver, task),
        )
        db.execute(
            "INSERT INTO recipient_launches VALUES(?,?,?,?,?)",
            (request, host, task, str(project), str(location)),
        )

    args = [
        sys.executable,
        "-c",
        _COMPETING_OPEN,
        str(state),
        str(history),
        receiver,
        json.dumps(record),
        "--",
        task,
    ]
    inherited = {
        "CLAUDE_CONFIG_DIR": str(private_state / "claude"),
        "CODEX_HOME": str(private_state / "codex"),
    }
    assert run(state, request, "Audit tab", args, inherited) == 0
    with database(state) as db:
        (launch,) = db.execute(
            "SELECT s.native_id, l.host, l.cwd, l.end_reason, s.title"
            " FROM launches l"
            " JOIN sessions s ON l.session=s.id"
        )
        expected = (receiver, host.value, str(project), "closed", "Audit tab")
        assert tuple(launch) == expected
        assert (
            db.execute("SELECT state FROM transfers WHERE id=?", (request,)).fetchone()[
                0
            ]
            == "accepted"
        )


@pytest.mark.parametrize(
    ("passed", "selected"),
    [
        (["--append-system-prompt-file=/state/old.md"], "/state/new.md"),
        ([], "/state/new.md"),
        (["--append-system-prompt-file=/state/old.md"], None),
    ],
)
def test_claude_recipient_refuses_conventions_that_changed_since_it_was_sent(
    passed: list[str],
    selected: str | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    current = Path(selected) if selected else None
    monkeypatch.setattr(claude, "conventions_file", lambda *_: current)

    with pytest.raises(TjenticError, match="conventions changed"):
        NATIVE[Host.CLAUDE].check_recipient(["claude", *passed], tmp_path, {})


def test_claude_recipient_opens_with_the_conventions_still_selected(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    current = tmp_path / "rules.md"
    monkeypatch.setattr(claude, "conventions_file", lambda *_: current)
    command = ["claude", f"--append-system-prompt-file={current}"]

    NATIVE[Host.CLAUDE].check_recipient(command, tmp_path, {})


def test_codex_recipient_tab_says_it_gets_no_conventions(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    installs = {"rust@tjentic": MagicMock()}
    monkeypatch.setattr(standards, "verified", MagicMock(return_value=installs))

    NATIVE[Host.CODEX].check_recipient(["codex"], tmp_path, {})

    assert "get no selected conventions" in capsys.readouterr().err
