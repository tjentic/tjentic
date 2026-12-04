import argparse
import json
import logging
import os
import signal
import sqlite3
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import TextIO, TypedDict, Unpack
from unittest.mock import MagicMock
from uuid import uuid4

import psutil
import pytest
from fake_install import Rig, posix

from tjentic import standards
from tjentic.cli import main
from tjentic.errors import TjenticError
from tjentic.hosts.codex.plugins import launch_options
from tjentic.sessions import codex
from tjentic.watch.native import ListenerTimeoutError, Watch
from tjentic.workflows import runner
from tjentic.workflows.runner import bind_worktree
from tjentic.workflows.store import database

FIRST = "019a0000-0000-7000-8000-000000000001"
SECOND = "019a0000-0000-7000-8000-000000000002"
FAKE = Path(__file__).parent / "fixtures" / "codex.py"


class CallOptions(TypedDict, total=False):
    """What `Watch.call` takes besides its arguments."""

    capture: bool
    detached: bool
    timeout: float | None
    stop: threading.Event | None


# Windows has no hangup signal, and its type stubs say so.
SIGHUP = getattr(signal, "SIGHUP", signal.SIGTERM)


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
        timeout=60,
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


def test_default_listing_never_resumes_and_cleans_terminal_text(tmp_path: Path) -> None:
    scenario = tmp_path / "lines.json"
    record = thread(FIRST, tmp_path / "old-worktree")
    record["name"] = "Review\x1b[31m\nwidgets"
    result = run_recovery(tmp_path, scenario, {"pages": [[record]]}, "--all")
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
        "--resume",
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


def launches(private: Path) -> list[tuple[str | None, str | None]]:
    with sqlite3.connect(workflow_state(private) / "workflows.sqlite3") as db:
        return db.execute(
            "SELECT s.native_id, l.end_reason FROM launches l"
            " LEFT JOIN sessions s ON s.id=l.session ORDER BY l.id"
        ).fetchall()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("first_roles", "second_roles", "second_fork", "expected_index"),
    [
        (["user"], [], False, None),
        (["user"], ["developer", "developer"], False, 1),
        (["developer"], ["developer"], False, 1),
        (["developer"], ["developer"], True, 0),
    ],
    ids=[
        "idle-with-native-quote",
        "one-attested-thread",
        "oldest-of-several",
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
            # Codex lists the newest first, so the second is the older thread.
            "createdAt": 4_102_444_800 + age,
            "path": str(tmp_path / identity),
        }
        for age, identity in zip((1, 0), sessions, strict=True)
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


def running_codex_scenario(
    tmp_path: Path, project: Path, *sessions: str, **timing: object
) -> Path:
    """A new launch whose threads' rollouts appear `delay` seconds into the run.

    The first of `sessions` is the oldest, and Codex lists the newest first. `timing`
    and `list_failures` are the fake Codex's own settings.
    """
    rows = [
        {
            **thread(identity, project),
            "createdAt": 4_102_444_800 + age,
            "path": str(tmp_path / identity),
        }
        for age, identity in enumerate(sessions)
    ]
    scenario = tmp_path / "running.json"
    scenario.write_text(
        json.dumps(
            {
                "created_pages": [rows[::-1]],
                "rollouts": {
                    str(tmp_path / identity): ["developer"] for identity in sessions
                },
                **timing,
            }
        ),
        encoding="utf-8",
    )
    return scenario


def project_folder(tmp_path: Path) -> Path:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    return project


def wait_until_bound(private: Path, session_id: str) -> None:
    """Wait up to about 20 seconds for the one launch to hold its session, running."""
    for _ in range(400):
        try:
            if launches(private) == [(session_id, None)]:
                return
        except sqlite3.OperationalError:
            # The launcher hasn't created the database yet.
            pass
        time.sleep(0.05)
    raise AssertionError("the thread was never bound")


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
def test_new_codex_thread_is_bound_while_codex_runs(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0.5, linger=60
    )
    launcher = (
        "import sys; import tjentic.sessions.codex as codex; "
        "from tjentic.cli import main; codex._BIND_INTERVAL = 0.1; "
        "sys.exit(main(['codex'], codex_command=[sys.executable, *sys.argv[1:]]))"
    )
    with subprocess.Popen(
        [sys.executable, "-c", launcher, str(FAKE), str(scenario)], cwd=project
    ) as process:
        try:
            wait_until_bound(private_state, session_id)
            process.send_signal(signal.SIGTERM)
            process.wait(timeout=60)
        finally:
            process.kill()
    assert launches(private_state) == [(session_id, "terminated")]


def run_new_codex(
    scenario: Path,
    project: Path,
    monkeypatch: pytest.MonkeyPatch,
    *,
    interval: float,
    refusal: TjenticError | None = None,
) -> list[bool]:
    """Run a new launch in this process, with whether Codex had exited at each bind.

    Codex runs until the first bind is tried, and a bind tried while it runs fails with
    `refusal`.
    """
    monkeypatch.setattr(codex, "_BIND_INTERVAL", interval)
    exited: list[bool] = []
    call = Watch.call

    def spy(self: Watch, *args: str, **options: Unpack[CallOptions]) -> str:
        if args[:2] != ("sessions", "bind"):
            return call(self, *args, **options)
        exited.append(scenario.with_suffix(".exited").exists())
        scenario.with_suffix(".release").touch()
        if refusal is not None and not exited[-1]:
            raise refusal
        return call(self, *args, **options)

    monkeypatch.setattr(Watch, "call", spy)
    monkeypatch.chdir(project)
    assert (
        main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)]) == 0
    )
    return exited


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("timing", "interval", "exited"),
    [({"linger": 60}, 0.1, False), ({}, 60, True)],
    ids=["bound-while-running", "bound-after-exit"],
)
def test_new_codex_thread_is_bound_once(
    timing: dict[str, float],
    interval: float,
    exited: bool,
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, **timing)
    assert run_new_codex(scenario, project, monkeypatch, interval=interval) == [exited]
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize(
    ("timing", "interval", "exited"),
    [({"linger": 60}, 0.1, False), ({}, 60, True)],
    ids=["found-while-running", "found-after-exit"],
)
def test_a_launch_of_several_threads_binds_the_first_and_names_the_rest(
    timing: dict[str, float],
    interval: float,
    exited: bool,
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    later, last = str(uuid4()), str(uuid4())
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, last, **timing
    )
    assert run_new_codex(scenario, project, monkeypatch, interval=interval) == [exited]
    assert launches(private_state) == [(session_id, "quit")]
    warning = capsys.readouterr().err
    assert f"{later}, {last}" in warning
    assert session_id not in warning
    assert "tj recover --resume <id>" in warning


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("failure", ["error", "die"])
def test_a_failed_look_is_tried_again_on_a_new_server_and_forgotten_once_it_works(
    failure: str,
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    caplog: pytest.LogCaptureFixture,
) -> None:
    caplog.set_level(logging.DEBUG)
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=60, list_failures=[failure, failure]
    )
    assert run_new_codex(scenario, project, monkeypatch, interval=0.05) == [False]
    assert launches(private_state) == [(session_id, "quit")]
    said = [
        row.levelno for row in caplog.records if "look for the new" in row.getMessage()
    ]
    # Each failure is only debug, and the queued warning is dropped, for a later look
    # recorded the thread.
    assert said == [logging.DEBUG, logging.DEBUG]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_retry_that_never_recorded_the_thread_is_still_warned_of(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    session_id: str,
    caplog: pytest.LogCaptureFixture,
) -> None:
    project = project_folder(tmp_path)
    # Codex runs for a second, and every listing fails.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=1, list_failures=["error"] * 50
    )
    run_new_codex(scenario, project, monkeypatch, interval=0.05)
    assert launches(private_state) == [(None, "quit")]
    assert "couldn't look for the new Codex thread" in caplog.text
    assert "could not record the new Codex thread" in caplog.text


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_working_listing_clears_a_queued_retry_even_when_nothing_was_recorded(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    session_id: str,
    caplog: pytest.LogCaptureFixture,
) -> None:
    project = project_folder(tmp_path)
    # The first listing fails and the rest work, but Codex never writes its thread.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=1, list_failures=["error"]
    )
    scenario.write_text(
        json.dumps({**json.loads(scenario.read_text()), "rollouts": {}}),
        encoding="utf-8",
    )
    run_new_codex(scenario, project, monkeypatch, interval=0.05)
    assert launches(private_state) == [(None, "quit")]
    assert "couldn't look for the new Codex thread" not in caplog.text


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_bind_that_fails_in_the_last_look_still_names_the_other_threads(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    capsys: pytest.CaptureFixture[str],
    caplog: pytest.LogCaptureFixture,
) -> None:
    later, last = str(uuid4()), str(uuid4())
    project = project_folder(tmp_path)
    # Codex writes all three threads and exits before any look can bind.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, last, delay=0
    )
    call = Watch.call

    def busy(self: Watch, *args: str, **options: Unpack[CallOptions]) -> str:
        if args[:2] == ("sessions", "bind"):
            raise TjenticError("the store is busy")
        return call(self, *args, **options)

    monkeypatch.setattr(Watch, "call", busy)
    monkeypatch.setattr(codex, "_BIND_INTERVAL", 60)
    monkeypatch.chdir(project)
    code = main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)])
    assert code == 0
    assert launches(private_state) == [(None, "quit")]
    assert f"couldn't record thread {session_id}: the store is busy" in caplog.text
    error = capsys.readouterr().err
    # The bind that failed recorded none, so TJ says it tracks none and names all.
    assert "didn't record any thread" in error
    assert f"{session_id}, {later}, {last}" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
def test_a_real_failure_survives_a_deadline_that_falls_in_the_servers_teardown(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # The bind is refused at once, and the server ignores its closed input, so its
    # teardown takes two seconds.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, server_exit_delay=60
    )
    binding = tmp_path / "binding"
    with start_launcher(
        scenario,
        project,
        interval=60,
        bind_marker=binding,
        bind_fails=True,
        signal_look=0.5,
    ) as process:
        try:
            # The teardown has begun: a hangup now has a deadline half a second away,
            # which falls inside it.
            wait_for_file(scenario.with_suffix(".closed"), empty=True)
            process.send_signal(SIGHUP)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert f"couldn't record thread {session_id}: the store is busy" in error
    assert "took more than" not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGINT to a child is POSIX's")
def test_ctrl_c_during_the_last_look_still_says_what_was_found(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, later, delay=0)
    binding = tmp_path / "binding"
    with start_launcher(
        scenario, project, interval=60, bind_marker=binding, bind_delay=3
    ) as process:
        try:
            # The last look has listed both threads and its bind is under way.
            wait_for_file(binding)
            process.send_signal(signal.SIGINT)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert f"{session_id}, {later}" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the stand-in listing is POSIX's")
def test_a_look_that_hangs_without_a_signal_is_cut_off_at_its_limit(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, list_failures=["stall"]
    )
    with start_launcher(scenario, project, interval=60, look_limit=1) as process:
        try:
            # Without the limit the listing would hold the launcher for a minute.
            _, error = process.communicate(timeout=45)
        finally:
            process.kill()
    assert process.returncode == 0
    assert launches(private_state) == [(None, "quit")]
    assert "could not record the new Codex thread: it ran out of time" in error


def hanging_listener(tmp_path: Path) -> tuple[Path, Path, Path]:
    """A stand-in listener that never answers, and the child it starts. Returns it,
    the file that says it was called and the file with the process IDs of both.
    """
    listener, called, pids = (
        tmp_path / "listener",
        tmp_path / "called",
        tmp_path / "pids",
    )
    listener.write_text(
        f"#!{sys.executable}\n"
        "import os, subprocess, sys, time\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        f"open({str(called)!r}, 'w').write('called')\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    listener.chmod(0o755)
    return listener, called, pids


def is_running(pid: int) -> bool:
    """Whether `pid` runs, not counting a zombie that only its parent's reaping ends. A
    process can end between asking whether it exists and asking its status.
    """
    try:
        return psutil.Process(pid).status() != psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:
        return False


def wait_until_gone(pids: Path) -> bool:
    """Whether every process in `pids` ends within about five seconds."""
    for _ in range(100):
        if not any(map(is_running, map(int, pids.read_text(encoding="utf-8").split()))):
            return True
        time.sleep(0.05)
    return False


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the stand-in listener is a script")
def test_a_bind_that_hangs_is_killed_with_its_children_within_its_timeout(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    listener, _, pids = hanging_listener(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    # No signal comes: only the bind's own timeout can end the wait.
    with start_launcher(
        scenario, project, interval=60, bind_listener=listener, bind_timeout=1
    ) as process:
        try:
            _, error = process.communicate(timeout=45)
        finally:
            process.kill()
    assert process.returncode == 0
    assert f"couldn't confirm whether thread {session_id} was recorded" in error
    assert wait_until_gone(pids)


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_bind_that_succeeds_after_the_look_limit_is_not_called_a_timeout(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    binding = tmp_path / "binding"
    # The look's limit is six seconds, and its bind takes ten and then works.
    with start_launcher(
        scenario,
        project,
        interval=60,
        bind_marker=binding,
        bind_delay=10,
        look_limit=6,
    ) as process:
        try:
            _, error = process.communicate(timeout=45)
        finally:
            process.kill()
    assert process.returncode == 0
    assert launches(private_state) == [(session_id, "quit")]
    assert "ran out of time" not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
def test_a_signal_while_a_bind_outlasts_the_look_limit_waits_for_the_bind(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # Codex exits at once, so the last look has begun, and with it its limit, before
    # its bind starts.
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    binding = tmp_path / "binding"
    # The look's limit is two seconds, the bind takes fourteen, and a signal that came
    # after the limit would give an unprotected bind one second.
    with start_launcher(
        scenario,
        project,
        interval=60,
        bind_marker=binding,
        bind_delay=14,
        look_limit=2,
        signal_look=1,
    ) as process:
        try:
            wait_for_file(binding, empty=True)
            # Six seconds on, the limit has expired and the look waits for the bind.
            time.sleep(6)
            process.send_signal(signal.SIGTERM)
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + signal.SIGTERM
    # The bind was waited for, so it recorded the thread. Codex had exited on its own
    # before the signal, so the ending is the exit's, not the signal's.
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
def test_a_terminate_signal_while_codex_runs_waits_for_a_bind_and_ends_terminated(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0, linger=60)
    binding = tmp_path / "binding"
    # The running look's bind takes eight seconds, and the signal's deadline would give
    # an unprotected bind one.
    with start_launcher(
        scenario,
        project,
        interval=0.05,
        bind_marker=binding,
        bind_delay=8,
        signal_look=1,
    ) as process:
        try:
            wait_for_file(binding, empty=True)
            process.send_signal(signal.SIGTERM)
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + signal.SIGTERM
    assert launches(private_state) == [(session_id, "terminated")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGINT to a child is POSIX's")
def test_ctrl_c_while_the_last_look_is_listing_says_the_thread_was_not_recorded(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, list_failures=["stall"]
    )
    with start_launcher(scenario, project, interval=60) as process:
        try:
            # The server has the listing, which it never answers, so nothing is found.
            wait_for_file(scenario.with_suffix(".lists"), empty=True)
            process.send_signal(signal.SIGINT)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert "could not record the new Codex thread: it was interrupted" in error
    # The look was cancelled, which killed its server.
    assert wait_until_gone(scenario.with_suffix(".pids"))


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGINT to a child is POSIX's")
def test_ctrl_c_while_the_running_look_stops_says_the_thread_was_not_recorded(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # Nothing was found while Codex ran, and Codex exits at once.
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    stopping = tmp_path / "stopping"
    with start_launcher(scenario, project, interval=60, slow_stop=stopping) as process:
        try:
            wait_for_file(stopping)
            process.send_signal(signal.SIGINT)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert "could not record the new Codex thread: it was interrupted" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the launcher stand-in is POSIX's")
def test_a_bind_that_fails_after_the_look_limit_reports_its_own_error(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    binding = tmp_path / "binding"
    # The look's limit is six seconds, and its bind is refused after ten.
    with start_launcher(
        scenario,
        project,
        interval=60,
        bind_marker=binding,
        bind_fails=True,
        bind_fail_delay=10,
        look_limit=6,
    ) as process:
        try:
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert f"couldn't record thread {session_id}: the store is busy" in error
    assert "ran out of time" not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_running_listing_that_hangs_is_cut_off_at_the_look_limit(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    monkeypatch.setattr(codex, "_LOOK_LIMIT", 8)
    project = project_folder(tmp_path)
    # The first listing never answers. Without the limit the running look would wait a
    # minute for it, and Codex, which exits after 45 seconds, would be gone first.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=45, list_failures=["stall"]
    )
    assert run_new_codex(scenario, project, monkeypatch, interval=0.05) == [False]
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the launcher stand-in is POSIX's")
def test_a_refusal_survives_a_cancel_that_lands_in_the_servers_teardown(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # The server ignores its closed input, so its teardown takes two seconds, and every
    # listing after the release fails.
    scenario = running_codex_scenario(
        tmp_path,
        project,
        session_id,
        delay=0,
        linger=60,
        after_release="error",
        server_exit_delay=60,
    )
    binding = tmp_path / "binding"
    with start_launcher(
        scenario,
        project,
        interval=0.05,
        bind_marker=binding,
        bind_fails=True,
        bind_fail_delay=2,
    ) as process:
        try:
            wait_for_file(binding)
            # Codex exits while the bind is under way, and the bind is then refused.
            scenario.with_suffix(".release").touch()
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert f"couldn't record thread {session_id}: the store is busy" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGINT to a child is POSIX's")
def test_ctrl_c_while_waiting_for_a_bind_kills_the_bind_before_the_ending(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    listener, called, pids = hanging_listener(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0, linger=60)
    alive = tmp_path / "alive"
    with start_launcher(
        scenario,
        project,
        interval=0.05,
        bind_listener=listener,
        bind_timeout=60,
        end_check=(pids, alive),
    ) as process:
        try:
            wait_for_file(called)
            # Codex exits while the bind hangs, and the launcher waits for the bind.
            scenario.with_suffix(".release").touch()
            wait_for_file(scenario.with_suffix(".exited"), empty=True)
            process.send_signal(signal.SIGINT)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    # When the ending was recorded the bind's listener and its child were gone.
    assert alive.exists(), error
    assert alive.read_text(encoding="utf-8") == "[]", error


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_thread_whose_bind_ended_unknown_has_one_line_not_also_a_refusal(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    caplog: pytest.LogCaptureFixture,
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, linger=60)
    call = Watch.call

    def refused_then_timed_out(
        self: Watch, *args: str, **options: Unpack[CallOptions]
    ) -> str:
        if args[:2] != ("sessions", "bind"):
            return call(self, *args, **options)
        exited = scenario.with_suffix(".exited").exists()
        scenario.with_suffix(".release").touch()
        if exited:
            raise ListenerTimeoutError("TJ listener did not answer in time.")
        raise TjenticError("the store is busy")

    monkeypatch.setattr(Watch, "call", refused_then_timed_out)
    monkeypatch.setattr(codex, "_BIND_INTERVAL", 0.05)
    monkeypatch.chdir(project)
    code = main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)])
    assert code == 0
    unconfirmed = f"couldn't confirm whether thread {session_id} was recorded"
    assert caplog.text.count(unconfirmed) == 1
    assert "couldn't record thread" not in caplog.text


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_server_that_hangs_on_initialize_is_cut_off_at_the_look_limit(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    monkeypatch.setattr(codex, "_LOOK_LIMIT", 8)
    project = project_folder(tmp_path)
    # The first look's server never answers `initialize`. Without the limit over the
    # whole look the running look would wait a minute for it, and Codex, which exits
    # after 45 seconds, would be gone first.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=45, stall_initialize=[1]
    )
    assert run_new_codex(scenario, project, monkeypatch, interval=0.05) == [False]
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_bind_the_listener_timed_out_on_is_reported_as_unconfirmed(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    caplog: pytest.LogCaptureFixture,
    capsys: pytest.CaptureFixture[str],
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    # The first bind times out, and every listing after it fails.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, linger=60, after_release="error"
    )
    run_new_codex(
        scenario,
        project,
        monkeypatch,
        interval=0.05,
        refusal=ListenerTimeoutError("TJ listener did not answer in time."),
    )
    assert launches(private_state) == [(None, "quit")]
    # One line, naming the thread: the timed-out bind isn't also called refused.
    unconfirmed = f"couldn't confirm whether thread {session_id} was recorded"
    assert caplog.text.count(unconfirmed) == 1
    assert "couldn't record" not in caplog.text
    assert "could not record" not in caplog.text
    error = capsys.readouterr().err
    # The bind may have recorded the oldest, so TJ doesn't say it recorded none.
    assert "may include it" in error
    assert "didn't record any thread" not in error
    assert f"{session_id}, {later}" in error


def refusing_binds(monkeypatch: pytest.MonkeyPatch, scenario: Path) -> None:
    """Make every bind fail as a busy store does, after letting Codex exit."""
    call = Watch.call

    def busy(self: Watch, *args: str, **options: Unpack[CallOptions]) -> str:
        if args[:2] == ("sessions", "bind"):
            scenario.with_suffix(".release").touch()
            raise TjenticError("the store is busy")
        return call(self, *args, **options)

    monkeypatch.setattr(Watch, "call", busy)


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_failed_last_look_still_names_the_threads_the_running_look_saw(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    # The running look lists both threads and its bind is refused. Then every listing
    # fails, the last look's included.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, linger=60, after_release="error"
    )
    refusing_binds(monkeypatch, scenario)
    monkeypatch.setattr(codex, "_BIND_INTERVAL", 0.05)
    monkeypatch.chdir(project)
    code = main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)])
    assert code == 0
    assert launches(private_state) == [(None, "quit")]
    error = capsys.readouterr().err
    assert "didn't record any thread" in error
    assert f"{session_id}, {later}" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_refused_bind_is_reported_as_that_and_not_as_a_failed_look(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    caplog: pytest.LogCaptureFixture,
) -> None:
    project = project_folder(tmp_path)
    # Every listing works, and every bind is refused.
    scenario = running_codex_scenario(tmp_path, project, session_id, linger=60)
    refusing_binds(monkeypatch, scenario)
    monkeypatch.setattr(codex, "_BIND_INTERVAL", 0.05)
    monkeypatch.chdir(project)
    code = main(["codex"], codex_command=[sys.executable, str(FAKE), str(scenario)])
    assert code == 0
    assert launches(private_state) == [(None, "quit")]
    # Both the running look's bind and the last look's were refused: one line.
    assert caplog.text.count(f"couldn't record thread {session_id}") == 1
    assert "could not record the new Codex thread" not in caplog.text
    assert "couldn't look for the new Codex thread" not in caplog.text


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_failed_running_bind_is_followed_by_the_bind_after_exit(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, linger=60)
    exited = run_new_codex(
        scenario,
        project,
        monkeypatch,
        interval=0.05,
        refusal=TjenticError("the store is busy"),
    )
    assert exited[0] is False
    assert exited[-1] is True
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_failed_last_look_after_a_bind_says_only_that_other_threads_went_unchecked(
    session_id: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    private_state: Path,
    caplog: pytest.LogCaptureFixture,
) -> None:
    project = project_folder(tmp_path)
    # Every listing after the first bind fails, however soon the rollout appeared.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, linger=60, after_release="error"
    )
    assert run_new_codex(scenario, project, monkeypatch, interval=0.05) == [False]
    assert launches(private_state) == [(session_id, "quit")]
    assert "could not check for other threads" in caplog.text
    assert "could not record" not in caplog.text


def start_launcher(
    scenario: Path,
    project: Path,
    *,
    interval: float,
    bind_marker: Path | None = None,
    bind_delay: float = 1.5,
    bind_fails: bool = False,
    bind_fail_delay: float = 0,
    slow_stop: Path | None = None,
    look_limit: float | None = None,
    signal_look: float = 30,
    bind_listener: Path | None = None,
    bind_timeout: float | None = None,
    end_check: tuple[Path, Path] | None = None,
    group: bool = False,
    stderr: TextIO | int = subprocess.PIPE,
) -> subprocess.Popen[str]:
    """A `tj codex` launcher in its own process. `bind_marker` slows its bind by
    `bind_delay` seconds, or makes it fail with `bind_fails` after `bind_fail_delay`
    seconds. `slow_stop` makes the look that runs while Codex does take three seconds
    to stop, and says so by writing that file. `look_limit` sets how long a look may
    run without a signal, and `signal_look` how long a look has after a signal, which
    is generous unless a test is about the deadline. `bind_listener` is a stand-in
    listener that its binds run, and `bind_timeout` how long they may take.
    `end_check`, a file of process IDs and a file to write, records which of them still
    run when the ending is recorded. `group` puts it in a session of its own, so a
    signal to its group misses the test. `stderr` is where its stderr, which its Codex
    shares, goes.
    """
    slow = (
        "from pathlib import Path; from tjentic.watch.native import Watch\n"
        "from tjentic.errors import TjenticError\n"
        "call = Watch.call\n"
        "def hold(self, *args, **options):\n"
        "    if args[:2] == ('sessions', 'bind'):\n"
        f"        Path({str(bind_marker)!r}).open('a').write('bind\\n')\n"
        f"        if {bind_fails}:\n"
        f"            time.sleep({bind_fail_delay})\n"
        "            raise TjenticError('the store is busy')\n"
        f"        time.sleep({bind_delay})\n"
        "    return call(self, *args, **options)\n"
        "Watch.call = hold\n"
        if bind_marker
        else ""
    )
    checked = [str(path) for path in end_check] if end_check else None
    if bind_listener:
        slow = (
            "import dataclasses; from pathlib import Path\n"
            "from tjentic.watch.native import Watch\n"
            "call = Watch.call\n"
            "def stand_in(self, *args, **options):\n"
            f"    check = {checked!r}\n"
            "    if check and args[:2] == ('sessions', 'end'):\n"
            "        import psutil\n"
            "        def running(pid):\n"
            "            try:\n"
            "                zombie = psutil.STATUS_ZOMBIE\n"
            "                return psutil.Process(pid).status() != zombie\n"
            "            except psutil.NoSuchProcess:\n"
            "                return False\n"
            "        ids = [int(i) for i in Path(check[0]).read_text().split()]\n"
            "        Path(check[1]).write_text(repr([i for i in ids if running(i)]))\n"
            "    if args[:2] == ('sessions', 'bind'):\n"
            f"        stand_in_listener = Path({str(bind_listener)!r})\n"
            "        self = dataclasses.replace(self, listener=stand_in_listener)\n"
            "    return call(self, *args, **options)\n"
            "Watch.call = stand_in\n"
        )
    if slow_stop:
        slow = (
            "import asyncio; from pathlib import Path\n"
            "async def slow(self):\n"
            "    try:\n"
            "        await asyncio.sleep(3600)\n"
            "    except asyncio.CancelledError:\n"
            f"        Path({str(slow_stop)!r}).write_text('stopping')\n"
            "        await asyncio.sleep(3)\n"
            "        raise\n"
            "codex._Lookup.bind_while_running = slow\n"
        )
    launcher = (
        "import sys, time; import tjentic.sessions.codex as codex\n"
        "from tjentic.cli import main\n"
        f"codex._BIND_INTERVAL = {interval}\n"
        f"codex._SIGNAL_LOOK = {signal_look}\n"
        f"{f'codex._LOOK_LIMIT = {look_limit}' + chr(10) if look_limit else ''}"
        f"{f'codex._BIND_TIMEOUT = {bind_timeout}' + chr(10) if bind_timeout else ''}"
        f"{slow}"
        "sys.exit(main(['codex'], codex_command=[sys.executable, *sys.argv[1:]]))"
    )
    return subprocess.Popen(
        [sys.executable, "-c", launcher, str(FAKE), str(scenario)],
        cwd=project,
        stderr=stderr,
        text=True,
        start_new_session=group,
    )


def wait_for_terminal(scenario: Path) -> None:
    """Wait up to about 20 seconds for the fake Codex's terminal to have started."""
    log = scenario.with_suffix(".log")
    for _ in range(400):
        if log.exists() and '"argv"' in log.read_text(encoding="utf-8"):
            return
        time.sleep(0.05)
    raise AssertionError("the terminal never started")


def wait_for_file(path: Path, *, empty: bool = False) -> None:
    """Wait up to about 20 seconds for `path` to exist, and to hold something unless
    `empty` allows a marker.
    """
    for _ in range(400):
        if path.exists() and (empty or path.stat().st_size):
            return
        time.sleep(0.05)
    raise AssertionError(f"{path.name} never appeared")


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
@pytest.mark.parametrize(
    "hangup", [SIGHUP, signal.SIGTERM], ids=["hangup", "terminate"]
)
def test_a_signal_binds_the_thread_and_names_the_others_before_the_launcher_exits(
    hangup: signal.Signals, session_id: str, tmp_path: Path, private_state: Path
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, delay=0, linger=60
    )
    # The first look is a minute off: only the look on the signal can bind.
    with start_launcher(scenario, project, interval=60) as process:
        try:
            wait_for_file(tmp_path / later)
            process.send_signal(hangup)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + hangup
    ending = "hangup" if hangup == SIGHUP else "terminated"
    assert launches(private_state) == [(session_id, ending)]
    assert later in error
    assert session_id not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
def test_a_hangup_during_a_bind_does_not_cut_the_bind_off(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # Every listing after the release fails, so the last look can't bind the thread
    # again: only the bind that was under way when the hangup came can record it.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, linger=60, after_release="error"
    )
    binding = tmp_path / "binding"
    with start_launcher(
        scenario, project, interval=0.05, bind_marker=binding
    ) as process:
        try:
            wait_for_file(tmp_path / session_id)
            wait_for_file(binding, empty=True)
            process.send_signal(SIGHUP)
            scenario.with_suffix(".release").touch()
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + SIGHUP
    assert launches(private_state) == [(session_id, "hangup")]
    assert "Task exception was never retrieved" not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
def test_a_hangup_during_the_last_look_after_codex_quit_keeps_the_ending_quit(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # Codex writes its thread and exits at once, so only the last look can bind it.
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0)
    binding = tmp_path / "binding"
    with start_launcher(scenario, project, interval=60, bind_marker=binding) as process:
        try:
            wait_for_file(binding, empty=True)
            process.send_signal(SIGHUP)
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + SIGHUP
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
def test_a_listing_that_stalls_past_the_deadline_is_cut_off_and_the_ending_recorded(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, list_failures=["stall"]
    )
    with start_launcher(scenario, project, interval=60, signal_look=1) as process:
        try:
            # The server has the listing, which it never answers.
            wait_for_file(scenario.with_suffix(".lists"), empty=True)
            process.send_signal(SIGHUP)
            # It would otherwise wait a minute for the listing: the deadline is one
            # second, and the rest is slack for a loaded machine.
            _, error = process.communicate(timeout=45)
        finally:
            process.kill()
    assert process.returncode == 128 + SIGHUP
    # Codex had quit on its own before the signal.
    assert launches(private_state) == [(None, "quit")]
    assert "could not record the new Codex thread" in error


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_server_slow_to_exit_after_its_listing_loses_neither_bind_nor_warning(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    # The server ignores its closed input, so its teardown takes two seconds.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, delay=0, server_exit_delay=60
    )
    with start_launcher(scenario, project, interval=60) as process:
        try:
            wait_for_file(scenario.with_suffix(".closed"), empty=True)
            # The teardown has begun, so the bind must already be recorded.
            assert launches(private_state) == [(session_id, None)]
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert launches(private_state) == [(session_id, "quit")]
    assert later in error
    assert session_id not in error
    assert "could not" not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGHUP is POSIX's")
def test_a_bind_that_outlasts_the_signals_deadline_still_finishes(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    later, last = str(uuid4()), str(uuid4())
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, last, delay=0
    )
    binding = tmp_path / "binding"
    # The deadline is one second and the bind takes four: a signal never cancels a
    # bind that has started, so it finishes and records the thread.
    with start_launcher(
        scenario, project, interval=60, bind_marker=binding, bind_delay=4, signal_look=1
    ) as process:
        try:
            wait_for_file(binding, empty=True)
            process.send_signal(SIGHUP)
            _, error = process.communicate(timeout=60)
        finally:
            process.kill()
    assert launches(private_state) == [(session_id, "quit")]
    assert f"{later}, {last}" in error
    assert session_id not in error


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="process groups are POSIX's")
def test_a_hangup_sent_to_the_launchers_group_does_not_kill_its_server(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # The server answers after 1.5 seconds, and the hangup comes while it thinks.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, list_failures=["slow"]
    )
    with start_launcher(scenario, project, interval=60, group=True) as process:
        try:
            wait_for_file(scenario.with_suffix(".lists"), empty=True)
            if sys.platform != "win32":
                os.killpg(process.pid, SIGHUP)
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 128 + SIGHUP
    assert launches(private_state) == [(session_id, "quit")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
def test_a_terminate_signal_as_a_resumed_codex_exits_ends_terminated(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    recorded = tmp_path / "recorded"
    recorded.mkdir()
    # The fake Codex signals the launcher, then exits with status 0.
    config: dict[str, object] = {
        "pages": [[thread(session_id, recorded)]],
        "signal_parent": signal.SIGTERM,
    }
    result = run_recovery(
        tmp_path, tmp_path / "resumed.json", config, "--resume", session_id
    )
    assert result.returncode == 128 + signal.SIGTERM, result.stderr
    assert launches(private_state) == [(session_id, "terminated")]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
def test_what_the_looks_found_is_said_only_after_codex_has_stopped(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    later = str(uuid4())
    project = project_folder(tmp_path)
    # Codex is still running when the hangup comes, and says when TJ stops it.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, later, delay=0, linger=60, announce_stop=True
    )
    error_file = tmp_path / "launcher.err"
    with (
        error_file.open("w", encoding="utf-8") as stream,
        start_launcher(scenario, project, interval=60, stderr=stream) as process,
    ):
        try:
            wait_for_file(tmp_path / later)
            process.send_signal(SIGHUP)
            process.wait(timeout=45)
        finally:
            process.kill()
    said = error_file.read_text(encoding="utf-8")
    assert launches(private_state) == [(session_id, "hangup")]
    assert said.index("codex stopped") < said.index(later)


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the launcher's marker is POSIX's")
def test_codex_exiting_during_the_running_bind_waits_for_it_and_binds_once(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    scenario = running_codex_scenario(tmp_path, project, session_id, delay=0, linger=60)
    binding = tmp_path / "binding"
    with start_launcher(
        scenario, project, interval=0.05, bind_marker=binding
    ) as process:
        try:
            wait_for_file(binding)
            # Codex exits while the bind is under way.
            scenario.with_suffix(".release").touch()
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert process.returncode == 0
    assert launches(private_state) == [(session_id, "quit")]
    assert binding.read_text(encoding="utf-8").splitlines() == ["bind"]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="SIGTERM is POSIX's")
@pytest.mark.parametrize("resumed", [False, True], ids=["new", "resumed"])
@pytest.mark.parametrize(
    "sent", [signal.SIGTERM, signal.SIGINT], ids=["terminate", "interrupt"]
)
def test_a_signal_while_the_launch_is_set_up_stops_it_before_codex_starts(
    resumed: bool,
    sent: signal.Signals,
    session_id: str,
    tmp_path: Path,
    private_state: Path,
) -> None:
    recorded = tmp_path / "recorded"
    recorded.mkdir()
    project = project_folder(tmp_path)
    scenario = tmp_path / "setup.json"
    scenario.write_text(
        json.dumps({"pages": [[thread(session_id, recorded)]]}), encoding="utf-8"
    )
    command = ["codex", "--resume", session_id] if resumed else ["codex"]
    # The signal comes while the terminal's arguments are made, after the launcher
    # began taking signals as events. A real SIGINT meets `asyncio.run`'s own handler,
    # which the launcher chains to.
    launcher = (
        "import os, signal, sys; import tjentic.sessions.codex as codex\n"
        "from tjentic.cli import main\n"
        "options = codex.interactive_options\n"
        "def signalled(*args):\n"
        f"    os.kill(os.getpid(), {int(sent)})\n"
        "    return options(*args)\n"
        "codex.interactive_options = signalled\n"
        "sys.exit(main(sys.argv[3:], codex_command=[sys.executable, *sys.argv[1:3]]))"
    )
    result = subprocess.run(
        [sys.executable, "-c", launcher, str(FAKE), str(scenario), *command],
        cwd=recorded if resumed else project,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    # An uncaught Ctrl+C ends the interpreter by the signal itself.
    ended = {128 + sent, -sent} if sent == signal.SIGINT else {128 + sent}
    assert result.returncode in ended, result.stderr
    assert launches(private_state) == [(session_id if resumed else None, "not-started")]
    # Codex's terminal never ran.
    assert not [row for row in messages(scenario) if "argv" in row]


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="process groups are POSIX's")
def test_a_ctrl_c_while_codex_runs_ends_terminated_even_if_codex_exits_of_it_first(
    session_id: str, tmp_path: Path, private_state: Path
) -> None:
    project = project_folder(tmp_path)
    # A Ctrl+C reaches the whole terminal: Codex exits of it at once, with status 0.
    scenario = running_codex_scenario(
        tmp_path, project, session_id, delay=0, linger=60, exit_on_sigint=True
    )
    stopping = tmp_path / "stopping"
    # The running look is slow to stop, so Codex has long exited when TJ polls it.
    with start_launcher(
        scenario, project, interval=60, group=True, slow_stop=stopping
    ) as process:
        try:
            wait_for_terminal(scenario)
            # The terminal's whole group gets a real SIGINT, as at the keyboard.
            if sys.platform != "win32":
                os.killpg(process.pid, signal.SIGINT)
            process.communicate(timeout=60)
        finally:
            process.kill()
    assert launches(private_state) == [(None, "terminated")]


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
        result = run_recovery(tmp_path, scenario, config, "--resume", session_id)
        assert result.returncode == 1
        assert "Codex already has session" in result.stderr
        assert "codex app-server daemon stop" in result.stderr
    assert not [row for row in messages(scenario) if "argv" in row]
    assert launches(private_state) == [(session_id, "not-started")] * 2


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
        "--resume",
        session_id,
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
        "--resume",
        session_id,
    )
    assert second.returncode == 1, second.stderr
    assert "Codex already has session" in second.stderr
    assert len([row for row in messages(scenario) if "argv" in row]) == 1
    # Once the native writer is released, this same UUID can resume normally.
    released = run_recovery(
        tmp_path, scenario, {"pages": [[later]]}, "--resume", session_id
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
            [command, *(["--resume", session_id] if resume else [])],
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
            [command, *(["--resume", session_id] if resume else [])],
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
    result = run_recovery(tmp_path, scenario, config, "--resume", FIRST)
    assert result.returncode == 1
    assert result.stderr.startswith("tj: ")
    assert "argv" not in messages(scenario)[-1]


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


def test_invalid_uuid_is_refused_before_contacting_codex() -> None:
    with pytest.raises(SystemExit, match="2"):
        main(["recover", "--resume", "--last"])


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


def test_watch_fails_when_the_runtime_cannot_be_reached(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    for variable in ("CLAUDE_CODE_SESSION_ID", "CLAUDECODE", "TJ_HOST"):
        monkeypatch.delenv(variable, raising=False)
    monkeypatch.setenv("CODEX_THREAD_ID", str(uuid4()))
    for variable in ("XDG_STATE_HOME", "LOCALAPPDATA", "CODEX_HOME"):
        monkeypatch.setenv(variable, str(tmp_path / variable))
    calls: list[str] = []

    def call(watch: Watch, command: str, *arguments: object, **options: object) -> str:
        calls.append(command)
        raise TjenticError("the runtime folder is open to other users")

    monkeypatch.setattr(Watch, "call", call)

    assert main(["watch", "--once"]) == 1
    assert "open to other users" in capsys.readouterr().err
    assert calls == ["ensure"]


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
    ["recover", "--resume", FIRST],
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
    ["recover", "assistant phrase"],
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
