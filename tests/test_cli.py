import argparse
import json
import os
import sqlite3
import subprocess
import sys
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from unittest.mock import MagicMock
from uuid import uuid4

import pytest
from fake_install import Rig, posix
from pty_tab import in_a_tab, interrupted_in_a_terminal

from tjentic import standards
from tjentic.cli import main
from tjentic.hosts.codex.plugins import launch_options
from tjentic.listener import launcher_path
from tjentic.workflows import runner
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database

FIRST = "019a0000-0000-7000-8000-000000000001"
SECOND = "019a0000-0000-7000-8000-000000000002"
FAKE = Path(__file__).parent / "fixtures" / "codex.py"


@pytest.fixture
def session_id() -> str:
    """The native writer check sees processes across all pytest workspaces."""
    return str(uuid4())


def thread(session_id: str, cwd: Path) -> dict[str, object]:
    return {
        "id": session_id,
        "cwd": str(cwd),
        "name": "Review widgets",
        "preview": "First prompt",
        "updatedAt": 1735689600,
    }


def workflow_state(private: Path) -> Path:
    """Where TJ keeps its workflow database under the test's private state."""
    return (
        private / ("localappdata" if os.name == "nt" else "xdg_state_home") / "tjentic"
    )


def run_recovery(
    directory: Path, scenario: Path, config: dict[str, object], *options: str
) -> subprocess.CompletedProcess[str]:
    scenario.write_text(json.dumps(config), encoding="utf-8")
    launcher = (
        "import sys; from tjentic.cli import main; "
        "sys.exit(main(sys.argv[3:], codex_command=[sys.executable, *sys.argv[1:3]]))"
    )
    return subprocess.run(
        [sys.executable, "-c", launcher, str(FAKE), str(scenario), "recover", *options],
        cwd=directory,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=15,
        check=False,
    )


def messages(scenario: Path) -> list[dict[str, object]]:
    return [
        json.loads(line)
        for line in scenario.with_suffix(".log")
        .read_text(encoding="utf-8")
        .splitlines()
    ]


def test_search_across_linked_worktrees_paginates_native_results(
    tmp_path: Path,
) -> None:
    repo = tmp_path / "project"
    linked = tmp_path / "project topic"
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    subprocess.run(
        [
            "git",
            "-C",
            str(repo),
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Initial",
        ],
        check=True,
    )
    subprocess.run(
        ["git", "-C", str(repo), "worktree", "add", "-q", "--detach", str(linked)],
        check=True,
    )
    scenario = tmp_path / "pages.json"
    result = run_recovery(
        repo,
        scenario,
        {
            "query": "assistant phrase",
            "pages": [[thread(FIRST, tmp_path)], [thread(SECOND, linked)]],
        },
        "--search",
        "assistant phrase",
        "--json",
        "--limit",
        "1",
    )
    assert result.returncode == 0, result.stderr
    assert json.loads(result.stdout) == [
        {
            "provider": "codex",
            "id": SECOND,
            "cwd": str(linked),
            "title": "Review widgets",
            "updated_at": 1735689600,
            "directory_exists": True,
            "interrupted": False,
            "links": [],
        }
    ]
    assert [row["method"] for row in messages(scenario)] == [
        "initialize",
        "initialized",
        "thread/search",
        "thread/search",
    ]


def test_search_never_resumes_and_cleans_terminal_text(tmp_path: Path) -> None:
    scenario = tmp_path / "lines.json"
    record = thread(FIRST, tmp_path / "old-worktree")
    record["name"] = "Review\x1b[31m\nwidgets"
    result = run_recovery(tmp_path, scenario, {"pages": [[record]]}, "--search", "")
    assert result.returncode == 0, result.stderr
    assert FIRST in result.stdout and "[directory missing]" in result.stdout
    assert "\x1b" not in result.stdout
    assert [row["method"] for row in messages(scenario)] == [
        "initialize",
        "initialized",
        "thread/list",
    ]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_recover_resumes_through_the_managed_terminal_in_the_recorded_directory(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    other_session = str(uuid4())
    recorded = tmp_path / "work tree"
    recorded.mkdir()
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    monkeypatch.setenv("CODEX_THREAD_ID", other_session)
    scenario = tmp_path / "resume.json"
    result = run_recovery(
        elsewhere,
        scenario,
        {"pages": [[thread(session_id, recorded)]], "exit_code": 23},
        session_id,
    )
    assert result.returncode == 23, result.stderr
    log = messages(scenario)
    resumed = [row for row in log if "argv" in row]
    assert len(resumed) == 1
    terminal = resumed[0]
    argv = terminal["argv"]
    assert isinstance(argv, list)
    assert terminal["cwd"] == str(recorded)
    assert argv[-4:] == ["resume", "--cd", str(recorded), session_id]
    assert any("mcp_servers.tj_watch" in arg for arg in argv)
    assert "mcp_servers.tj_watch.tool_timeout_sec=300" in argv
    assert argv.count("--no-daemon") == 1
    assert (terminal["host"], terminal["inherited_thread"]) == ("codex", None)
    methods = [row["method"] for row in log if "method" in row]
    assert "thread/resume" in methods
    assert "thread/inject_items" in methods
    state = workflow_state(private_state)
    with sqlite3.connect(state / "workflows.sqlite3") as db:
        ended = db.execute(
            "SELECT l.ended_at IS NOT NULL, s.native_id, s.cwd FROM launches l"
            " JOIN sessions s ON s.id=l.session"
        ).fetchall()
    assert ended == [(1, session_id, str(recorded))]


def launches(private: Path) -> list[tuple[str | None, str]]:
    with sqlite3.connect(workflow_state(private) / "workflows.sqlite3") as db:
        return db.execute(
            "SELECT s.native_id, l.end_reason FROM launches l"
            " LEFT JOIN sessions s ON s.id=l.session ORDER BY l.id"
        ).fetchall()


def started_launches(private: Path) -> list[bool]:
    """Whether each launch recorded that its client started, oldest first."""
    with sqlite3.connect(workflow_state(private) / "workflows.sqlite3") as db:
        rows = db.execute(
            "SELECT client_started_at IS NOT NULL FROM launches ORDER BY id"
        ).fetchall()
    return [bool(started) for (started,) in rows]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("first_roles", "second_roles", "second_fork", "expected_index"),
    [
        (["user"], [], False, None),
        (["user"], ["developer", "developer"], False, 1),
        (["developer"], ["developer"], False, None),
        (["developer"], ["developer"], True, 0),
    ],
    ids=[
        "idle-with-native-quote",
        "one-attested-thread",
        "ambiguous",
        "inherited-fork",
    ],
)
def test_new_codex_terminal_records_only_the_thread_it_created(
    first_roles: list[str],
    second_roles: list[str],
    second_fork: bool,
    expected_index: int | None,
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    sessions = (session_id, str(uuid4()))
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    rows = [
        {
            **thread(identity, project),
            "createdAt": 4_102_444_800,
            "path": str(tmp_path / identity),
        }
        for identity in sessions
    ]
    if second_fork:
        rows[1]["forkedFromId"] = sessions[0]
    configured = "Keep the repository's existing developer instructions."
    scenario = tmp_path / "new.json"
    scenario.write_text(
        json.dumps(
            {
                "config": {"developer_instructions": configured},
                "created_pages": [[rows[0]], [rows[1]]],
                "rollouts": {
                    str(tmp_path / sessions[0]): first_roles,
                    str(tmp_path / sessions[1]): second_roles,
                },
            }
        ),
        encoding="utf-8",
    )
    monkeypatch.chdir(project)
    assert (
        main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)]) == 0
    )
    argv = next(row["argv"] for row in messages(scenario) if "argv" in row)
    assert isinstance(argv, list)
    assert argv.count("--no-daemon") == 1
    option = next(arg for arg in argv if arg.startswith("developer_instructions="))
    instructions = json.loads(option.split("=", 1)[1])
    existing, marker, policy = instructions.split("\n\n", 2)
    assert existing == configured
    assert "tj handoff" in policy
    with sqlite3.connect(workflow_state(private_state) / "workflows.sqlite3") as db:
        (launch,) = db.execute("SELECT launch_id FROM launches").fetchone()
    assert marker == f"TJ managed launch {launch}"
    expected = sessions[expected_index] if expected_index is not None else None
    assert launches(private_state) == [(expected, "quit")]
    # The stand-in client exits at once, before it has run long enough to count as
    # running, so the launch is marked started as the client exits. `test_lease` covers
    # a client that runs on.
    assert started_launches(private_state) == [True]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_codex_session_still_held_elsewhere_stays_refused_on_retry(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    recorded = tmp_path / "recorded"
    recorded.mkdir()
    scenario = tmp_path / "loaded.json"
    loaded = f"thread {session_id} already has an active writer"
    config: dict[str, object] = {
        "pages": [[thread(session_id, recorded)]],
        "resume_error": loaded,
    }
    for _ in range(2):
        result = run_recovery(
            tmp_path, scenario, config, session_id, "--pause-on-error"
        )
        assert result.returncode == 1
        assert "Codex already has session" in result.stderr
        assert "codex app-server daemon stop" in result.stderr
    assert not [row for row in messages(scenario) if "argv" in row]
    assert launches(private_state) == [(session_id, "not-started")] * 2
    # The launches bound the session, but the client never started: not reopened.
    assert started_launches(private_state) == [False, False]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("changed_since", [False, True])
def test_previously_managed_codex_requires_the_native_writer_to_be_released(
    session_id: str, changed_since: bool, tmp_path: Path
) -> None:
    recorded = tmp_path / "recorded"
    recorded.mkdir()
    scenario = tmp_path / "managed.json"
    first = run_recovery(
        tmp_path,
        scenario,
        {"pages": [[thread(session_id, recorded)]]},
        session_id,
        "--pause-on-error",
    )
    assert first.returncode == 0, first.stderr
    later = thread(session_id, recorded)
    if changed_since:
        later["updatedAt"] = 4_102_444_800
    loaded = f"thread {session_id} already has an active writer"
    second = run_recovery(
        tmp_path,
        scenario,
        {"pages": [[later]], "resume_error": loaded},
        session_id,
        "--pause-on-error",
    )
    assert second.returncode == 1, second.stderr
    assert "Codex already has session" in second.stderr
    assert len([row for row in messages(scenario) if "argv" in row]) == 1
    # Once the native writer is released, this same UUID can resume normally.
    released = run_recovery(
        tmp_path, scenario, {"pages": [[later]]}, session_id, "--pause-on-error"
    )
    assert released.returncode == 0, released.stderr


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("command", "resume"), [("codex", False), ("codex", True), ("recover", True)]
)
def test_every_codex_process_loads_the_current_selection_in_a_stale_branch(
    command: str,
    resume: bool,
    session_id: str,
    stale_branch: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    profile = {"CODEX_HOME": str(tmp_path / "codex-profile")}
    monkeypatch.setenv("CODEX_HOME", profile["CODEX_HOME"])
    monkeypatch.setattr(standards, "verify", MagicMock())
    scenario = tmp_path / "stale.json"
    scenario.write_text(
        json.dumps({"pages": [[thread(session_id, stale_branch)]]}), encoding="utf-8"
    )
    monkeypatch.chdir(tmp_path if resume else stale_branch)
    assert (
        main(
            _launch(command, session_id, resume),
            codex_command=[sys.executable, str(FAKE), str(scenario)],
        )
        == 0
    )
    selection = launch_options(stale_branch, profile)
    assert any("rust@tjentic" in option for option in selection)
    terminal = next(row["argv"] for row in messages(scenario) if "argv" in row)
    assert isinstance(terminal, list)
    assert " ".join(selection) in " ".join(terminal)
    servers = [
        json.loads(line)
        for line in scenario.with_suffix(".servers").read_text("utf-8").splitlines()
    ]
    # A resume ends with the server that takes the writer; the listener's earlier
    # servers only read saved sessions, as does the one that records a new thread.
    if resume:
        assert servers[-1] == ["app-server", *selection]
    else:
        assert servers == [["app-server", *selection], ["app-server"]]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("command", "resume"), [("codex", False), ("codex", True), ("recover", True)]
)
def test_native_launch_checks_its_checkout_before_acquiring_a_writer(
    session_id: str,
    command: str,
    resume: bool,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    recorded = tmp_path / "saved"
    subprocess.run(["git", "init", "-q", str(recorded)], check=True)
    (recorded / ".tjentic").mkdir()
    (recorded / ".tjentic" / "standards.toml").write_text("", encoding="utf-8")
    scenario = tmp_path / "resume.json"
    scenario.write_text(
        json.dumps({"pages": [[thread(session_id, recorded)]]}), encoding="utf-8"
    )
    monkeypatch.chdir(tmp_path if resume else recorded)
    assert (
        main(
            _launch(command, session_id, resume),
            codex_command=[sys.executable, str(FAKE), str(scenario)],
        )
        == 1
    )
    assert ".tjentic/standards.toml" in capsys.readouterr().err
    expected = {"initialize", "initialized"}
    if resume:
        expected.add("thread/list")
    assert {row["method"] for row in messages(scenario)} == expected


@pytest.mark.parametrize(
    "case", ["missing", "unknown", "different", "duplicate", "old-server"]
)
def test_failed_recovery_never_launches_a_session(tmp_path: Path, case: str) -> None:
    config: dict[str, object]
    if case == "old-server":
        config = {"error": "unsupported field in this Codex version"}
    elif case == "missing":
        config = {"pages": [[thread(FIRST, tmp_path / "gone")]]}
    elif case == "different":
        config = {"pages": [[thread(SECOND, tmp_path)]]}
    elif case == "duplicate":
        config = {"pages": [[thread(FIRST, tmp_path), thread(FIRST, tmp_path)]]}
    else:
        config = {"pages": [[]]}
    scenario = tmp_path / "failed.json"
    result = run_recovery(tmp_path, scenario, config, FIRST, "--pause-on-error")
    assert result.returncode == 1
    assert result.stderr.startswith("tj: ")
    assert "argv" not in messages(scenario)[-1]


def _launch(command: str, session_id: str, resume: bool) -> list[str]:
    """The arguments that start `command`, resuming `session_id` in this terminal."""
    if not resume:
        return [command]
    if command == "recover":
        return [command, session_id]
    return [command, "--resume", session_id]


def fake_listener(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A `tj-listener` that records its arguments in the returned file and exits 3."""
    arguments = tmp_path / "arguments"
    listener = tmp_path / "tj-listener"
    listener.write_text(
        f'#!/bin/sh\nprintf "%s\\n" "$@" > "{arguments}"\nexit 3\n', encoding="utf-8"
    )
    listener.chmod(0o755)
    monkeypatch.setattr("tjentic.cli.listener_path", lambda: listener)
    monkeypatch.chdir(tmp_path)
    return arguments


@posix
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("options", "tail"),
    [
        (["--open"], ["--launcher", str(launcher_path()), "--open"]),
        ([], ["--launcher", str(launcher_path())]),
    ],
    ids=["open", "unfinished"],
)
def test_reopening_forms_hand_over_to_the_listener_with_the_installed_launcher(
    options: list[str],
    tail: list[str],
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    arguments = fake_listener(tmp_path, monkeypatch)
    status = main(
        ["recover", *options], codex_command=[sys.executable, str(FAKE), "unused"]
    )
    # The listener's exit status is the command's.
    assert status == 3
    handed = arguments.read_text(encoding="utf-8").splitlines()
    assert handed[2] == "recover"
    assert handed[-len(tail) :] == tail
    assert "--limit" not in handed
    assert "--list" not in handed
    assert "--resume" not in handed


@posix
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("session", [FIRST, "Fix the widget"], ids=["by id", "by name"])
def test_a_session_is_resolved_by_the_listener_before_it_is_resumed(
    session: str, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    arguments = fake_listener(tmp_path, monkeypatch)
    status = main(
        ["recover", session], codex_command=[sys.executable, str(FAKE), "unused"]
    )
    # The listener found no such session, so nothing was resumed or opened.
    assert status == 1
    handed = arguments.read_text(encoding="utf-8").splitlines()
    assert handed[2] == "recover"
    assert handed[-2:] == ["--resolve", session]
    assert "--launcher" not in handed
    assert "--open" not in handed


@posix
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("options", "expected"),
    [
        (["--list"], ["--limit", "20", "--list"]),
        (
            ["--list", "--limit", "5", "--json"],
            ["--limit", "5", "--json", "--list"],
        ),
        (["--search", "phrase"], ["--limit", "20", "--search=phrase"]),
        (["--search=-dash"], ["--limit", "20", "--search=-dash"]),
        (
            ["--search", "phrase", "--json"],
            ["--limit", "20", "--json", "--search=phrase"],
        ),
    ],
    ids=" ".join,
)
def test_listing_and_searching_hand_over_a_listing_and_never_a_reopening(
    options: list[str],
    expected: list[str],
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    arguments = fake_listener(tmp_path, monkeypatch)
    status = main(
        ["recover", *options], codex_command=[sys.executable, str(FAKE), "unused"]
    )
    assert status == 3
    handed = arguments.read_text(encoding="utf-8").splitlines()
    assert "--open" not in handed
    assert "--launcher" not in handed
    assert handed[-len(expected) :] == expected


@pytest.mark.parametrize(
    "options",
    [
        ["--resume", FIRST],
        ["--resume", FIRST, "--pause-on-error"],
        ["--all"],
        ["--project", "."],
        ["--list", "--all"],
        ["--search", "phrase", "--project", "."],
        ["--json"],
        ["--limit", "5"],
        ["--open", "--json"],
        ["--open", "--limit", "5"],
        ["--open", "--search", "assistant phrase"],
        ["--open", FIRST],
        ["--open", "--list"],
        [FIRST, "--list"],
        [FIRST, "--search", "assistant phrase"],
        ["--list", "--search", "assistant phrase"],
        ["--search"],
        ["--list", "--limit", "0"],
        ["--pause-on-error"],
        [FIRST, "--pause-on-error", "--list"],
    ],
    ids=" ".join,
)
def test_recover_accepts_exactly_its_forms(options: list[str]) -> None:
    with pytest.raises(SystemExit, match="2"):
        main(["recover", *options])


@posix
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_failed_start_in_a_tj_tab_waits_for_a_key(tmp_path: Path) -> None:
    scenario = tmp_path / "unknown.json"
    scenario.write_text(json.dumps({"pages": [[]]}), encoding="utf-8")
    # The command a tab runs, resuming a session the host does not know.
    code = (
        "import sys; from tjentic.cli import main; "
        f"sys.exit(main(['recover', {FIRST!r}, '--pause-on-error'], "
        f"codex_command=[{sys.executable!r}, {str(FAKE)!r}, {str(scenario)!r}]))"
    )
    status, written, asked = in_a_tab(code, b"x", tmp_path)
    assert status == 1
    assert written.startswith("tj: ")
    assert asked


@posix
@pytest.mark.parametrize(
    "failure",
    ["state-is-not-a-folder", "listener-prints-garbage"],
)
def test_a_tj_tab_waits_for_a_key_when_its_start_fails_however_it_fails(
    failure: str, tmp_path: Path
) -> None:
    listener = tmp_path / "tj-listener"
    listener.write_text(
        f"#!{sys.executable}\nprint('this is not JSON')\n", encoding="utf-8"
    )
    listener.chmod(0o755)
    state = tmp_path / "state-file"
    state.write_text("", encoding="utf-8")
    setup = (
        f"os.environ['XDG_STATE_HOME'] = {str(state)!r}\n"
        if failure == "state-is-not-a-folder"
        else f"cli.listener_path = lambda: Path({str(listener)!r})\n"
    )
    # The public command, which in the second case fails in a way TJ didn't plan for.
    code = (
        "import os, sys\n"
        "from pathlib import Path\n"
        "import tjentic.cli as cli\n"
        f"{setup}"
        f"sys.exit(cli.main(['recover', {FIRST!r}, '--pause-on-error']))"
    )
    status, written, asked = in_a_tab(code, b"x", tmp_path)
    assert status == 1
    assert asked
    # What failed is shown, and an unexpected failure keeps its traceback.
    if failure == "listener-prints-garbage":
        assert "JSONDecodeError" in written
    else:
        assert written.startswith("tj: ")


@pytest.mark.parametrize(
    "variable", ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE"]
)
def test_tj_forgets_an_inherited_git_location(
    variable: str,
    editorial: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setenv(variable, str(tmp_path / "another-repository"))
    monkeypatch.chdir(editorial)
    assert main(["plugins", "update", "--dry-run", "--host", "claude"]) == 0
    # A command or client that tj starts inherits its environment.
    probe = "import os, sys; sys.exit(sys.argv[1] in os.environ)"
    subprocess.run([sys.executable, "-c", probe, variable], check=True)


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_workflow_status_reuses_the_previous_preview_database(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    worktree = tmp_path / "worktree"
    subprocess.run(["git", "init", "-q", str(worktree)], check=True)
    monkeypatch.chdir(worktree)
    state = tmp_path / "state"
    monkeypatch.setenv("XDG_STATE_HOME", str(state))
    monkeypatch.setenv("LOCALAPPDATA", str(state))
    with database(state / "tjterm") as db:
        bind_worktree(db, "existing item", worktree)

    assert main(["workflow", "status", "existing item"]) == 0
    assert json.loads(capsys.readouterr().out)["name"] == "existing item"
    assert not (state / "tjentic").exists()


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_claude_item_can_be_paused_and_released_without_codex(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = tmp_path / "worktree"
    subprocess.run(["git", "init", "-q", str(tree)], check=True)
    monkeypatch.chdir(tree)
    state = tmp_path / "state"
    monkeypatch.setenv("XDG_STATE_HOME", str(state))
    monkeypatch.setenv("LOCALAPPDATA", str(state))
    with database(state / "tjentic") as db:
        bind_worktree(db, "widget", tree, thread=FIRST, host="claude")
    monkeypatch.setattr("tjentic.hosts.host.shutil.which", lambda _: None)

    assert main(["workflow", "hold", "widget", "awaiting review"]) == 0
    assert json.loads(capsys.readouterr().out)["hold"] == "awaiting review"
    assert main(["workflow", "release", "widget"]) == 0
    assert json.loads(capsys.readouterr().out)["hold"] is None


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_accepted_handoff_can_be_replayed_only_by_its_recipient_without_codex(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    tree = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(tree)], check=True)
    state = tmp_path / "state"
    monkeypatch.setenv("XDG_STATE_HOME", str(state))
    monkeypatch.setenv("LOCALAPPDATA", str(state))
    with database(state / "tjentic") as db, db:
        row = bind_worktree(db, "widget", tree, thread=FIRST, host="claude")
        db.execute(
            "INSERT INTO transfers(id,item,sender,receiver,next_action,state) "
            "VALUES(?,?,'sender',?,'Review the change','accepted')",
            (SECOND, row["id"], FIRST),
        )
    monkeypatch.setenv("PATH", str(tmp_path))
    monkeypatch.setenv("TJ_HOST", "claude")
    monkeypatch.setenv("CLAUDE_CODE_SESSION_ID", FIRST)
    monkeypatch.setenv("TJ_HANDOFF", FIRST)
    arguments = ["handoff", "--accept", SECOND]
    assert main(arguments) == 1
    assert "recipient tab" in capsys.readouterr().err
    monkeypatch.setenv("TJ_HANDOFF", SECOND)
    monkeypatch.setenv("CLAUDE_CODE_SESSION_ID", SECOND)
    assert main(arguments) == 1
    assert "no longer open" in capsys.readouterr().err
    monkeypatch.setenv("CLAUDE_CODE_SESSION_ID", FIRST)
    assert main(arguments) == 0
    assert capsys.readouterr().out == "Accepted widget.\n\nReview the change\n"


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_workflow_uses_the_available_lane_configuration(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    monkeypatch.setenv("APPDATA", str(tmp_path))
    seen: list[Path] = []

    async def capture_configuration(
        args: argparse.Namespace,
        codex_command: Callable[[], Sequence[str]],
        state: Path,
        config: Path,
        *,
        caller: str | None,
        environment: Mapping[str, str],
    ) -> int:
        assert caller is None
        assert environment["XDG_CONFIG_HOME"] == str(tmp_path)
        seen.append(config)
        return 0

    monkeypatch.setattr(runner, "workflow", capture_configuration)
    previous = tmp_path / "tjterm" / "lanes.toml"
    current = tmp_path / "tjentic" / "lanes.toml"
    assert main(["workflow", "status", "some item"]) == 0
    previous.parent.mkdir()
    previous.touch()
    assert main(["workflow", "status", "some item"]) == 0
    current.parent.mkdir()
    current.touch()
    assert main(["workflow", "status", "some item"]) == 0
    assert seen == [current, previous, current]


@pytest.mark.parametrize(
    ("command", "provider"), [("claude", "Claude Code"), ("codex", "Codex")]
)
def test_launcher_finds_its_own_provider(
    command: str,
    provider: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.setenv("PATH", str(tmp_path))
    assert main([command]) == 1
    assert f"Install the native {provider} CLI" in capsys.readouterr().err


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("arguments", "diagnostic"),
    [
        (["watch", "--once"], "inside a managed native session"),
        (
            [
                "handoff",
                "inspect",
                "--title",
                "Inspect",
                "--lane",
                "L4",
                "--reason",
                "Specific scope.",
            ],
            "--host",
        ),
    ],
)
def test_session_command_without_a_host_does_not_start_the_listener(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    arguments: list[str],
    diagnostic: str,
) -> None:
    for variable in (
        "CODEX_THREAD_ID",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDECODE",
        "TJ_HOST",
    ):
        monkeypatch.delenv(variable, raising=False)
    state = tmp_path / "state"
    monkeypatch.setenv("XDG_STATE_HOME", str(state))
    monkeypatch.setenv("LOCALAPPDATA", str(state))
    assert main(arguments) == 1
    assert diagnostic in capsys.readouterr().err
    assert not state.exists()


REFUSAL = (
    "A delegation needs --lane L1..L6 and --reason. "
    "Choose the lane with agent:lanes; TJ sets the model and effort."
)


@pytest.mark.parametrize(
    "arguments",
    [
        ["handoff", "inspect"],
        ["handoff", "inspect", "--title", "Inspect", "--lane", "L4"],
        ["handoff", "inspect", "--reason", "Specific scope."],
        ["handoff", "inspect", "--title", "Inspect", "--lane", "L4", "--reason", "  "],
        ["handoff", "widget", "--next", "Review", "--to", FIRST],
        ["workflow", "run", "widget", "--task", "Fix it", "--check", "true"],
        [
            "workflow",
            "run",
            "widget",
            "--task",
            "Fix it",
            "--lane",
            "L4",
            "--check",
            "true",
        ],
    ],
)
def test_a_command_that_launches_a_session_refuses_a_delegation_with_no_lane(
    arguments: list[str],
    private_state: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    with pytest.raises(SystemExit, match="2"):
        main(arguments)
    assert REFUSAL in capsys.readouterr().err
    assert not (private_state / "xdg_state_home").exists()


def test_a_handoff_cannot_name_a_successor(
    private_state: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    # 3 December 2026: a full context is compacted in its tab, never handed on.
    with pytest.raises(SystemExit, match="2"):
        main(["handoff", "#150", "--successor", *LANE])
    assert "unrecognized arguments: --successor" in capsys.readouterr().err
    assert not (private_state / "xdg_state_home").exists()


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("flag", ["--retry", "--cancel"])
def test_a_saved_transfer_command_reuses_the_recorded_lane(
    flag: str, private_state: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    assert main(["handoff", flag, FIRST]) == 1
    error = capsys.readouterr().err
    assert REFUSAL not in error
    assert "Unknown transfer" in error
    with pytest.raises(SystemExit, match="2"):
        main(["handoff", flag, FIRST, "--lane", "L4", "--reason", "Specific scope."])
    assert "saved transfer ID alone" in capsys.readouterr().err


def test_item_create_reports_a_missing_selection_from_the_current_directory(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
    private_state: Path,
) -> None:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    (project / "src").mkdir()
    monkeypatch.chdir(project / "src")
    assert main(["item", "create", "--title", "Fix the login"]) == 1
    error = capfd.readouterr().err
    assert "this project selects no tracker" in error
    assert ".tjentic" in error
    state = private_state / "xdg_state_home" / "tjentic"
    assert not (state / "workflows.sqlite3").exists()


def test_item_allow_approves_a_server_in_the_users_configuration(
    private_state: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    assert main(["item", "allow", "https://boards.example/tfs/Contoso/"]) == 0
    approved = json.loads(capfd.readouterr().out)
    assert approved["approved"] == "https://boards.example/tfs/Contoso"
    base = "appdata" if os.name == "nt" else "xdg_config_home"
    settings = private_state / base / "tjentic" / "azure.toml"
    assert '"https://boards.example/tfs/Contoso"' in settings.read_text(
        encoding="utf-8"
    )


LANE = ["--lane", "L4", "--reason", "Specific scope."]
CHECKING = [
    ["claude"],
    ["codex"],
    ["recover", FIRST],
    ["recover", FIRST, "--pause-on-error"],
    ["recover", "Fix the widget"],
    ["recover"],
    ["recover", "--open"],
    ["handoff", "inspect", "--title", "Inspect", *LANE],
    ["handoff", "--retry", FIRST],
    [
        "handoff",
        "widget",
        "--title",
        "Widget",
        "--next",
        "Review",
        "--to",
        FIRST,
        *LANE,
    ],
    ["workflow", "start", "widget", "--thread", FIRST, "--check", "true"],
    ["workflow", "run", "widget", "--task", "Fix it", *LANE, "--check", "true"],
    ["workflow", "resume", "widget"],
    ["workflow", "hold", "widget", "paused"],
    ["workflow", "release", "widget"],
    ["workflow", "retry-check", "widget"],
    ["plugins", "update", "--host", "claude"],
]
UNCHECKED = [
    ["handoff", "--accept", FIRST],
    ["handoff", "--cancel", FIRST],
    ["workflow", "status", "widget"],
    ["recover", "--search", "assistant phrase"],
    ["recover", "--list"],
    ["sessions", "list"],
    ["item", "allow", "https://boards.example/tfs/Contoso/"],
    ["watch"],
    ["plugins", "check", "--host", "claude"],
    ["plugins", "update", "--dry-run", "--host", "claude"],
]


@pytest.mark.allow_hosts(["127.0.0.1"])
@posix
@pytest.mark.parametrize("arguments", [*CHECKING, *UNCHECKED], ids=" ".join)
def test_session_commands_check_for_updates(
    arguments: list[str], rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.advance()
    rig.set_uv("fail")

    status = rig.run(*arguments)

    errors = capsys.readouterr().err
    if arguments in CHECKING:
        assert status == 1
        assert "uv exited with status 2" in errors
        assert len(rig.uv_calls()) == 1
    else:
        assert "behind" not in errors
        assert rig.uv_calls() == []


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_workflow_run_passes_the_session_that_runs_it(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    for name in ("CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"):
        monkeypatch.delenv(name, raising=False)
    callers: list[tuple[str, str | None]] = []

    async def capture_caller(
        args: argparse.Namespace,
        codex_command: Callable[[], Sequence[str]],
        state: Path,
        config: Path,
        *,
        caller: str | None,
        environment: Mapping[str, str],
    ) -> int:
        callers.append((args.operation, caller))
        return 0

    monkeypatch.setattr(runner, "workflow", capture_caller)
    run = ["workflow", "run", "item", "--task", "Do it", "--lane", "L1"]
    run += ["--reason", "Consequential.", "--check", "true"]
    assert main(run) == 0
    monkeypatch.setenv("CLAUDE_CODE_SESSION_ID", FIRST)
    assert main(run) == 0
    # Other operations read no session markers, even contradictory ones.
    monkeypatch.setenv("CODEX_THREAD_ID", SECOND)
    assert main(["workflow", "status", "item"]) == 0
    assert callers == [("run", None), ("run", FIRST), ("status", None)]


@posix
def test_ctrl_c_while_tj_recover_open_waits_reaches_the_listener_and_not_tj(
    tmp_path: Path,
) -> None:
    ready = tmp_path / "ready"
    listener = tmp_path / "tj-listener"
    # A listener that takes a moment to put together what it did, as one in the middle
    # of a restore does, and then reports it and exits 130.
    listener.write_text(
        f"#!{sys.executable}\n"
        "import signal, sys, time\n"
        "def interrupted(number, frame):\n"
        "    time.sleep(1)\n"
        "    print('REPORT: what was done', flush=True)\n"
        "    sys.exit(130)\n"
        "signal.signal(signal.SIGINT, interrupted)\n"
        f"open({str(ready)!r}, 'w').close()\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    listener.chmod(0o755)
    code = (
        "import sys\n"
        "from pathlib import Path\n"
        "import tjentic.cli as cli\n"
        f"cli.listener_path = lambda: Path({str(listener)!r})\n"
        f"sys.exit(cli.main(['recover', '--open']))"
    )
    status, shown = interrupted_in_a_terminal(code, ready, tmp_path)
    assert "REPORT: what was done" in shown
    assert status == 130
