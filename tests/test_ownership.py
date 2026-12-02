from __future__ import annotations

import argparse
import asyncio
import subprocess
from pathlib import Path
from typing import TYPE_CHECKING
from uuid import UUID

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.workflows.lanes import Lane
from tjentic.workflows.runner import bind_worktree, workflow
from tjentic.workflows.store import database, find_item

if TYPE_CHECKING:
    from conftest import SessionHandoff

ISSUE_150 = "https://github.com/tjentic/tjentic/issues/150"
KITTY = "Kitty launch failed"
RECEIVER = UUID("019a0000-0000-7000-8000-000000000002")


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


def _own(session: SessionHandoff, name: str, worktree: Path | None = None) -> None:
    with database(session.state) as db:
        bind_worktree(
            db, name, worktree or session.repo, thread=session.sender, host=Host.CODEX
        )


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_may_not_hand_off_an_item_it_owns(
    session_handoff: SessionHandoff,
) -> None:
    # 2 December 2026: a session that owned tjentic#150 handed the same design work
    # to a new tab and carried on with other work, leaving two tabs on one item.
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match=r"already owns .*--successor"):
        session_handoff.run(session_handoff.arguments(ISSUE_150))

    with database(session_handoff.state) as db:
        owned = find_item(db, session_handoff.repo, ISSUE_150)
        assert owned is not None
        assert owned["thread"] == session_handoff.sender
    assert _transfers(session_handoff.state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_successor_handoff_tells_the_sender_to_stop(
    session_handoff: SessionHandoff, capsys: pytest.CaptureFixture[str]
) -> None:
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments(ISSUE_150, successor=True))

    assert "this session no longer owns it: stop working" in capsys.readouterr().err
    with database(session_handoff.state) as db:
        offered = db.execute("SELECT * FROM transfers").fetchone()
        assert (offered["sender"], offered["state"]) == (
            session_handoff.sender,
            "offered",
        )


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_reruns_its_handoff_of_a_new_task_after_a_failed_launch(
    session_handoff: SessionHandoff,
) -> None:
    # The sender owns a new task until the recipient accepts it.
    args = session_handoff.arguments("Review the parser change")

    for _ in range(2):
        with pytest.raises(TjenticError, match=KITTY):
            session_handoff.run(args)

    with database(session_handoff.state) as db:
        assert db.execute("SELECT COUNT(*) FROM transfers").fetchone()[0] == 1
        task = find_item(db, session_handoff.repo, args.item)
        assert task is not None
        assert task["thread"] == session_handoff.sender


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_reruns_its_handoff_of_a_task_that_names_an_issue(
    session_handoff: SessionHandoff,
) -> None:
    _select_github(session_handoff.repo)
    args = session_handoff.arguments("Fix the failing check in #151")

    for _ in range(2):
        with pytest.raises(TjenticError, match=KITTY):
            session_handoff.run(args)

    assert _transfers(session_handoff.state) == 1


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "spelling",
    [
        "https://github.com/tjentic/tjentic/pull/150",
        "github.com/tjentic/tjentic/issues/150",
        "www.github.com/tjentic/tjentic/pull/150/files",
        "https://api.github.com/repos/tjentic/tjentic/issues/150",
        "https://api.github.com/repos/tjentic/tjentic/pulls/150",
        "tjentic/tjentic#150",
        "TJentic/TJentic#150",
        "tjentic#150",
        "#150",
    ],
)
def test_a_session_may_not_hand_off_an_owned_item_under_another_spelling(
    session_handoff: SessionHandoff, spelling: str
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}.*--successor"):
        session_handoff.run(session_handoff.arguments(spelling))
    # A successor must name the item exactly: another spelling would be a new item.
    with pytest.raises(TjenticError, match="already owns"):
        session_handoff.run(session_handoff.arguments(spelling, successor=True))

    assert _transfers(session_handoff.state) == 0
    with database(session_handoff.state) as db:
        assert find_item(db, session_handoff.repo, spelling) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("spelling", ["#150", "tjentic/tjentic#150", ISSUE_150])
def test_a_session_may_not_hand_off_an_item_it_owns_in_another_worktree(
    tmp_path: Path, session_handoff: SessionHandoff, spelling: str
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150, _other_worktree(tmp_path))

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        session_handoff.run(session_handoff.arguments(spelling, successor=True))

    assert _transfers(session_handoff.state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("successor", [False, True])
@pytest.mark.parametrize("in_next_action", [False, True])
def test_a_new_task_that_mentions_an_owned_item_is_refused(
    session_handoff: SessionHandoff, successor: bool, in_next_action: bool
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)
    mention = "Carry on with the design revision from #150, and address its review"
    task = "Review the parser change" if in_next_action else mention
    args = session_handoff.arguments(
        task, successor=successor, next_=mention if in_next_action else None
    )

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        session_handoff.run(args)

    assert _transfers(session_handoff.state) == 0
    with database(session_handoff.state) as db:
        assert find_item(db, session_handoff.repo, task) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    "task",
    [
        "#151",
        "tjentic/other#150",
        "dev-standards#150",
        "Review the parser change",
        "Review the parser change after tjentic/tjentic#151",
        "Review issue 150",
    ],
)
def test_a_session_hands_off_separate_work_while_it_owns_another_item(
    session_handoff: SessionHandoff, task: str
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments(task))

    assert _transfers(session_handoff.state) == 1


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_bare_number_names_the_issue_of_each_worktrees_own_repository(
    tmp_path: Path, session_handoff: SessionHandoff
) -> None:
    _select_github(session_handoff.repo)
    other = _other_worktree(tmp_path)
    _select_github(other, "tjentic/other")
    # #150 here is tjentic/other#150, a different issue from this worktree's.
    _own(session_handoff, "#150", other)

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("#150"))
    with pytest.raises(TjenticError, match=r"already owns #150"):
        session_handoff.run(session_handoff.arguments("tjentic/other#150"))


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_finished_item_is_no_longer_owned(
    session_handoff: SessionHandoff,
) -> None:
    # The local closeout of a merged pull request closes the item.
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)
    with database(session_handoff.state) as db, db:
        db.execute("UPDATE items SET phase='closed'")

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("Review the fix for #150"))


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_cancelling_a_new_tasks_offer_leaves_the_task_unowned(
    session_handoff: SessionHandoff,
) -> None:
    _select_github(session_handoff.repo)
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("#151"))
    with database(session_handoff.state) as db:
        identity = db.execute("SELECT id FROM transfers").fetchone()["id"]
    cancel = argparse.Namespace(
        item=None,
        next=None,
        accept=None,
        retry=None,
        cancel=UUID(identity),
        to=None,
        lane=None,
        reason=None,
        successor=False,
        title=None,
    )
    assert session_handoff.run(cancel) == 0

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("Review the fix for #151"))


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_cancelling_a_successor_offer_leaves_the_item_owned(
    session_handoff: SessionHandoff,
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments(ISSUE_150, successor=True))
    with database(session_handoff.state) as db:
        identity = db.execute("SELECT id FROM transfers").fetchone()["id"]
    cancel = argparse.Namespace(
        item=None,
        next=None,
        accept=None,
        retry=None,
        cancel=UUID(identity),
        to=None,
        lane=None,
        reason=None,
        successor=False,
        title=None,
    )
    assert session_handoff.run(cancel) == 0

    with pytest.raises(TjenticError, match="already owns"):
        session_handoff.run(session_handoff.arguments("Review the fix for #150"))


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_cancelled_successor_offer_leaves_an_accepted_task_with_its_owner(
    session_handoff: SessionHandoff,
) -> None:
    _select_github(session_handoff.repo)
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("#151"))
    # The recipient accepts the task, which moves it to them.
    new_owner = str(RECEIVER)
    with database(session_handoff.state) as db, db:
        db.execute("UPDATE transfers SET state='accepted'")
        db.execute("UPDATE items SET thread=?", (new_owner,))
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(
            session_handoff.arguments("#151", successor=True), new_owner
        )
    with database(session_handoff.state) as db:
        identity = db.execute(
            "SELECT id FROM transfers WHERE state='offered'"
        ).fetchone()["id"]
    cancel = argparse.Namespace(
        item=None,
        next=None,
        accept=None,
        retry=None,
        cancel=UUID(identity),
        to=None,
        lane=None,
        reason=None,
        successor=False,
        title=None,
    )
    assert session_handoff.run(cancel, new_owner) == 0

    with pytest.raises(TjenticError, match=r"already owns #151"):
        session_handoff.run(session_handoff.arguments("#151"), new_owner)


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_session_may_not_send_a_task_to_the_thread_that_owns_its_item(
    session_handoff: SessionHandoff,
) -> None:
    args = session_handoff.arguments("Review the parser change")
    args.to = UUID(session_handoff.sender)

    with pytest.raises(TjenticError, match="already owns this item"):
        session_handoff.run(args)

    assert _transfers(session_handoff.state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_handoff_inside_a_client_session_needs_the_session_id(
    session_handoff: SessionHandoff,
) -> None:
    # `env -u CLAUDE_CODE_SESSION_ID tj handoff` leaves CLAUDECODE set.
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match="Run tj handoff from the session itself"):
        session_handoff.run(
            session_handoff.arguments(ISSUE_150, successor=True),
            None,
            {"CLAUDECODE": "1"},
        )

    assert _transfers(session_handoff.state) == 0


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("spelling", [ISSUE_150, "#150"])
def test_a_shell_moves_an_item_a_session_owns_only_as_a_successor(
    session_handoff: SessionHandoff, spelling: str
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)

    with pytest.raises(
        TjenticError, match=rf"Session {session_handoff.sender} owns {ISSUE_150}"
    ):
        session_handoff.run(session_handoff.arguments(spelling), None)
    assert _transfers(session_handoff.state) == 0

    # Only the exact item can be taken over.
    if spelling != ISSUE_150:
        with pytest.raises(TjenticError, match="owns"):
            session_handoff.run(
                session_handoff.arguments(spelling, successor=True), None
            )
        return
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments(spelling, successor=True), None)
    assert _transfers(session_handoff.state) == 1


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_shell_may_mention_an_owned_item_in_a_task(
    session_handoff: SessionHandoff,
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150)

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments("Review the PR for #150"), None)
    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(
            session_handoff.arguments(
                "Review the parser change", next_="Review the PR for #150"
            ),
            None,
        )

    assert _transfers(session_handoff.state) == 2


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_shell_hands_off_an_item_no_session_owns(
    session_handoff: SessionHandoff,
) -> None:
    with database(session_handoff.state) as db:
        bind_worktree(db, ISSUE_150, session_handoff.repo, thread="", host=Host.CODEX)

    with pytest.raises(TjenticError, match=KITTY):
        session_handoff.run(session_handoff.arguments(ISSUE_150), None)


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
    tmp_path: Path, session_handoff: SessionHandoff, item: str, task: str
) -> None:
    _select_github(session_handoff.repo)
    _own(session_handoff, ISSUE_150, _other_worktree(tmp_path))

    with pytest.raises(TjenticError, match=rf"already owns {ISSUE_150}"):
        asyncio.run(
            workflow(
                _run_args(item, task),
                lambda: ["codex"],
                session_handoff.state,
                tmp_path / "lanes.toml",
                caller=session_handoff.sender,
                environment={},
            )
        )

    with database(session_handoff.state) as db:
        assert find_item(db, session_handoff.repo, item) is None


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_workflow_run_inside_a_client_session_needs_the_session_id(
    tmp_path: Path, session_handoff: SessionHandoff
) -> None:
    with pytest.raises(TjenticError, match="Run tj workflow run from the session"):
        asyncio.run(
            workflow(
                _run_args("#151", "Revise the design"),
                lambda: ["codex"],
                session_handoff.state,
                tmp_path / "lanes.toml",
                caller=None,
                environment={"CLAUDECODE": "1"},
            )
        )

    with database(session_handoff.state) as db:
        assert find_item(db, session_handoff.repo, "#151") is None
