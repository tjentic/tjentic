import json
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from uuid import uuid4

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.workflows import recipient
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


@dataclass(frozen=True)
class Offer:
    """A handoff offered to a recipient, as the sender leaves it."""

    state: Path
    request: str
    receiver: str
    task: str
    history: Path
    record: dict[str, object]
    environment: dict[str, str]


def offer(
    host: Host, already_submitted: bool, tmp_path: Path, private_state: Path
) -> Offer:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    state = tmp_path / "state"
    request, receiver = str(uuid4()), str(uuid4())
    task = "Audit this item."
    message = {"role": "user", "content": task}
    record: dict[str, object]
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
    environment = {
        "CLAUDE_CONFIG_DIR": str(private_state / "claude"),
        "CODEX_HOME": str(private_state / "codex"),
    }
    return Offer(state, request, receiver, task, history, record, environment)


def ending(state: Path) -> tuple[object, ...]:
    with database(state) as db:
        (launch,) = db.execute(
            "SELECT s.native_id, l.host, l.cwd, l.end_reason FROM launches l"
            " JOIN sessions s ON l.session=s.id"
        )
        return tuple(launch)


@pytest.mark.parametrize("host", Host)
@pytest.mark.parametrize("already_submitted", [False, True])
def test_recipient_owns_the_session_until_its_native_process_exits(
    host: Host, already_submitted: bool, tmp_path: Path, private_state: Path
) -> None:
    offered = offer(host, already_submitted, tmp_path, private_state)
    args = [
        sys.executable,
        "-c",
        _COMPETING_OPEN,
        str(offered.state),
        str(offered.history),
        offered.receiver,
        json.dumps(offered.record),
        "--",
        offered.task,
    ]
    assert run(offered.state, offered.request, args, offered.environment) == 0
    project = tmp_path / "project"
    assert ending(offered.state) == (offered.receiver, host.value, str(project), "quit")
    with database(offered.state) as db:
        assert (
            db.execute(
                "SELECT state FROM transfers WHERE id=?", (offered.request,)
            ).fetchone()[0]
            == "accepted"
        )


def test_a_recipient_that_fails_while_its_client_runs_ends_terminated(
    tmp_path: Path, private_state: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # TJ stops the client it started, so the client didn't crash.
    offered = offer(Host.CLAUDE, True, tmp_path, private_state)

    def refuse(*_: object, **__: object) -> None:
        raise TjenticError("The item moved on.")

    monkeypatch.setattr(recipient, "assign_recipient", refuse)
    args = [sys.executable, "-c", "import time; time.sleep(60)", "--", offered.task]
    with pytest.raises(TjenticError, match="moved on"):
        run(offered.state, offered.request, args, offered.environment)
    assert ending(offered.state)[3] == "terminated"
