import asyncio
import json
import os
import signal
import sqlite3
import subprocess
import sys
import threading
import time
import tomllib
from collections.abc import Callable
from contextlib import suppress
from datetime import UTC, datetime
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import psutil
import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.codex.plugins import launch_options
from tjentic.hosts.codex.terminal import recipient
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.sessions import codex
from tjentic.sessions.codex import (
    Codex,
    Model,
    ModelSettings,
    Session,
    TerminalLaunch,
    receipt,
)
from tjentic.watch.native import ListenerTimeoutError, Watch


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_create_resolves_current_release_in_each_family(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    client = Codex(MagicMock(), MagicMock(), {})
    families = [
        (Model.SOL, "gpt-6.10-sol"),
        (Model.ASTRA, "gpt-6.10-astra"),
        (Model.TERRA, "gpt-6.2-terra"),
        (Model.LUNA, "gpt-6-luna"),
    ]
    root = tmp_path.resolve()
    thread = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(root),
        "updatedAt": 1,
    }
    request = AsyncMock(
        side_effect=[
            {
                "data": [{"model": "gpt-6.9-sol"}, {"model": "gpt-6.1-terra"}],
                "nextCursor": "next",
            },
            {
                "data": [
                    {"model": "gpt-6.10-sol"},
                    {"model": "gpt-6.10-astra"},
                    {"model": "gpt-6.2-terra"},
                    {"model": "gpt-6-luna"},
                    {"model": "gpt-9"},
                ],
            },
            *(
                {"model": slug, "reasoningEffort": "high", "thread": thread}
                for _, slug in families
            ),
        ],
    )
    monkeypatch.setattr(client, "request", request)

    async def lookup() -> None:
        for family, slug in families:
            opened = await client.create(root, family, effort="high")
            assert opened.settings.model == slug

    asyncio.run(lookup())
    calls = [call.args for call in request.await_args_list]
    assert [method for method, _ in calls] == ["model/list"] * 2 + ["thread/start"] * 4
    assert [params["model"] for _, params in calls[2:]] == [
        slug for _, slug in families
    ]


def settings(options: list[str]) -> dict[str, object]:
    """The configuration Codex reads from `-c` pairs."""
    assert options[::2] == ["-c"] * (len(options) // 2)
    return tomllib.loads("\n".join(options[1::2]))


def profile(checkout: Path) -> dict[str, str]:
    return {"CODEX_HOME": str(checkout.parent / "codex-profile")}


STALE_SELECTION = {
    "marketplaces": {
        "tjentic": {"source_type": "git", "source": "https://example.org/tjentic.git"}
    },
    "plugins": {
        "rust@tjentic": {"enabled": True},
        "rust@tjentic-project": {"enabled": False},
    },
}


def test_launch_options_load_the_current_selection_in_a_stale_branch(
    stale_branch: Path,
) -> None:
    options = launch_options(stale_branch, profile(stale_branch))
    assert settings(options) == STALE_SELECTION


@pytest.mark.parametrize(
    ("levels", "loads"),
    [
        ({}, False),
        ({"project": "trusted"}, True),
        ({"project": "untrusted"}, False),
        ({"stale": "trusted"}, True),
        ({"project": "trusted", "stale": "untrusted"}, False),
        ({"project": "untrusted", "stale": "trusted"}, True),
    ],
)
def test_launch_options_keep_codex_project_trust(
    stale_branch: Path, levels: dict[str, str], loads: bool
) -> None:
    environment = profile(stale_branch)
    (Path(environment["CODEX_HOME"]) / "config.toml").write_text(
        "".join(
            f"[projects.{json.dumps(str(stale_branch.parent / name))}]\n"
            f'trust_level = "{level}"\n'
            for name, level in levels.items()
        ),
        encoding="utf-8",
    )
    assert bool(launch_options(stale_branch, environment)) is loads


def test_launch_options_keep_dotted_names_local_sources_and_refs(
    stale_branch: Path,
) -> None:
    (stale_branch / ".codex/config.toml").write_text(
        '[marketplaces.workshop]\nsource_type = "local"\nsource = "tools"\n'
        'ref = "candidate"\n[plugins."draft.two@workshop"]\nenabled = true\n',
        encoding="utf-8",
    )
    loaded = settings(launch_options(stale_branch, profile(stale_branch)))
    assert loaded["plugins"] == {
        "draft.two@workshop": {"enabled": True},
        "rust@tjentic": {"enabled": True},
    }
    assert isinstance(loaded["marketplaces"], dict)
    assert loaded["marketplaces"]["workshop"] == {
        "source_type": "local",
        "source": str(stale_branch / "tools"),
        "ref": "candidate",
    }


def test_launch_options_are_empty_for_a_missing_directory(tmp_path: Path) -> None:
    assert launch_options(tmp_path / "gone", {}) == []


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_server_that_only_reads_threads_skips_the_selection(
    stale_branch: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (stale_branch / ".codex/config.toml").write_text("not [valid", encoding="utf-8")
    monkeypatch.chdir(stale_branch)
    scenario = tmp_path / "read.json"
    scenario.write_text("{}", encoding="utf-8")
    fake = Path(__file__).parent / "fixtures/codex.py"
    command = [sys.executable, str(fake), str(scenario)]

    async def read_only() -> None:
        async with codex.connect(command, environment=profile(stale_branch)):
            pass

    asyncio.run(read_only())
    started = scenario.with_suffix(".servers").read_text(encoding="utf-8")
    assert json.loads(started) == ["app-server"]


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_a_cancel_while_a_server_shuts_down_still_stops_it(tmp_path: Path) -> None:
    pidfile = tmp_path / "server.pid"
    # It answers `initialize`, then ignores the closing of its input.
    server = (
        "import os, sys, time\n"
        f"open({str(pidfile)!r}, 'w').write(str(os.getpid()))\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "time.sleep(60)\n"
    )

    async def cancelled() -> None:
        async def use() -> None:
            async with codex.connect(
                [sys.executable, "-c", server],
                environment=profile(tmp_path / "project"),
            ):
                pass

        task = asyncio.create_task(use())
        while not (pidfile.exists() and pidfile.read_text()):
            await asyncio.sleep(0.05)
        # The server has answered and the close is waiting for it to exit.
        await asyncio.sleep(0.5)
        task.cancel()
        await asyncio.wait([task])
        assert task.cancelled()

    asyncio.run(cancelled())
    pid = int(pidfile.read_text())
    try:
        # Windows takes a moment to end a process it was told to kill.
        for _ in range(100):
            if gone(pid):
                break
            time.sleep(0.05)
        assert gone(pid)
    finally:
        with suppress(psutil.NoSuchProcess):
            psutil.Process(pid).kill()


def gone(pid: int) -> bool:
    """Whether `pid` is dead, or a zombie that only its parent's reaping removes."""
    try:
        return psutil.Process(pid).status() == psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:
        return True


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("cancel", [True, False], ids=["cancelled", "timed-out"])
def test_a_detached_server_is_killed_with_the_children_it_started(
    cancel: bool, tmp_path: Path
) -> None:
    pids = tmp_path / "pids"
    # A wrapper, as an npm launcher is, with a child that never ends. It answers
    # `initialize`, then ignores the closing of its input.
    server = (
        "import os, subprocess, sys, time\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "time.sleep(60)\n"
    )

    async def use() -> None:
        async def connected() -> None:
            async with codex.connect(
                [sys.executable, "-c", server],
                environment=profile(tmp_path / "project"),
                detach=True,
            ):
                pass

        task = asyncio.create_task(connected())
        while not (pids.exists() and pids.read_text()):
            await asyncio.sleep(0.05)
        if cancel:
            # The close is waiting for a server that won't exit.
            await asyncio.sleep(0.5)
            task.cancel()
        await asyncio.wait([task])
        assert task.cancelled() is cancel

    asyncio.run(use())
    server_pid, child_pid = (int(pid) for pid in pids.read_text().split())
    try:
        for _ in range(100):
            if gone(server_pid) and gone(child_pid):
                break
            time.sleep(0.05)
        assert gone(server_pid)
        assert gone(child_pid)
    finally:
        for pid in (server_pid, child_pid):
            with suppress(psutil.NoSuchProcess):
                psutil.Process(pid).kill()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="Windows has no process groups")
def test_a_detached_servers_group_is_killed_after_its_leader_exits(
    tmp_path: Path,
) -> None:
    pids = tmp_path / "pids"
    # A wrapper that exits once its input closes, and leaves a child that never ends.
    server = (
        "import os, subprocess, sys\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "sys.stdin.read()\n"
    )

    async def use() -> None:
        async with codex.connect(
            [sys.executable, "-c", server],
            environment=profile(tmp_path / "project"),
            detach=True,
        ):
            pass

    asyncio.run(use())
    server_pid, child_pid = (int(pid) for pid in pids.read_text().split())
    try:
        for _ in range(100):
            if gone(child_pid):
                break
            time.sleep(0.05)
        assert gone(server_pid)
        assert gone(child_pid)
    finally:
        with suppress(psutil.NoSuchProcess):
            psutil.Process(child_pid).kill()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="the stand-in is the POSIX path")
def test_a_wrapper_that_exits_leaves_no_child_the_windows_sweep_listed(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    pids = tmp_path / "pids"
    # A wrapper that exits once its input closes and leaves a child that never ends.
    server = (
        "import os, subprocess, sys\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "sys.stdin.read()\n"
    )

    async def use() -> None:
        async with codex.connect(
            [sys.executable, "-c", server],
            environment=profile(tmp_path / "project"),
            detach=True,
        ):
            pass

    # Windows has no process group to kill, so only what was listed while the wrapper
    # lived can be swept once it has exited. This runs that path.
    monkeypatch.setattr(sys, "platform", "win32")
    asyncio.run(use())
    monkeypatch.undo()
    _, child_pid = (int(pid) for pid in pids.read_text().split())
    try:
        for _ in range(100):
            if gone(child_pid):
                break
            time.sleep(0.05)
        assert gone(child_pid)
    finally:
        with suppress(psutil.NoSuchProcess):
            psutil.Process(child_pid).kill()


@pytest.mark.skipif(sys.platform == "win32", reason="the listener stand-in is a script")
@pytest.mark.parametrize("detached", [False, True])
def test_only_a_detached_listener_call_leaves_the_callers_session(
    detached: bool, tmp_path: Path
) -> None:
    if sys.platform != "win32":
        listener = tmp_path / "listener"
        listener.write_text(
            f"#!{sys.executable}\nimport os\nprint(os.getsid(0))\n", encoding="utf-8"
        )
        listener.chmod(0o755)
        watch = Watch(
            Host.CODEX,
            tmp_path / "state",
            tmp_path / "profile",
            listener,
            tmp_path / "config",
        )
        session = int(watch.call("sessions", capture=True, detached=detached))
        assert (session != os.getsid(0)) is detached


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform != "win32", reason="consoles are Windows's")
def test_a_detached_server_does_not_share_the_callers_console(tmp_path: Path) -> None:
    listed = tmp_path / "console"
    # The server writes the processes attached to its console, then answers
    # `initialize` and waits for its input to close.
    server = (
        "import ctypes, json, sys\n"
        "pids = (ctypes.c_uint * 64)()\n"
        "count = ctypes.windll.kernel32.GetConsoleProcessList(pids, 64)\n"
        f"open({str(listed)!r}, 'w').write(json.dumps(list(pids)[:count]))\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "sys.stdin.read()\n"
    )

    async def console_sharers() -> list[int]:
        async with codex.connect(
            [sys.executable, "-c", server],
            environment=profile(tmp_path / "project"),
            detach=True,
        ):
            return list(json.loads(listed.read_text()))

    assert os.getpid() not in asyncio.run(console_sharers())


def after_pids(pids: Path, action: Callable[[], object]) -> None:
    """Run `action` once `pids` holds something, waiting up to about 20 seconds."""
    for _ in range(400):
        if pids.exists() and pids.read_text(encoding="utf-8"):
            break
        time.sleep(0.05)
    action()


@pytest.mark.skipif(sys.platform == "win32", reason="the listener stand-in is a script")
@pytest.mark.parametrize("how", ["timeout", "stop"])
def test_a_listener_call_that_times_out_or_is_stopped_is_killed_with_its_children(
    how: str, tmp_path: Path
) -> None:
    pids = tmp_path / "pids"
    listener = tmp_path / "listener"
    # A listener that starts a child and then never answers.
    listener.write_text(
        f"#!{sys.executable}\n"
        "import os, subprocess, sys, time\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    listener.chmod(0o755)
    watch = Watch(
        Host.CODEX,
        tmp_path / "state",
        tmp_path / "profile",
        listener,
        tmp_path / "config",
    )
    stop = threading.Event()
    # Once the listener has started its child: only then does killing it prove that
    # the child goes too. The timeout is long enough for a loaded machine.
    waiter = threading.Thread(target=after_pids, args=(pids, stop.set))
    if how == "stop":
        waiter.start()
    with pytest.raises(ListenerTimeoutError, match=r"in time|stopped waiting"):
        watch.call(
            "sessions",
            detached=True,
            timeout=3 if how == "timeout" else None,
            stop=stop if how == "stop" else None,
        )
    stop.set()
    if how == "stop":
        waiter.join()
    listener_pid, child_pid = (int(pid) for pid in pids.read_text().split())
    try:
        for _ in range(100):
            if gone(listener_pid) and gone(child_pid):
                break
            time.sleep(0.05)
        assert gone(listener_pid)
        assert gone(child_pid)
    finally:
        for pid in (listener_pid, child_pid):
            with suppress(psutil.NoSuchProcess):
                psutil.Process(pid).kill()


@pytest.mark.skipif(sys.platform == "win32", reason="the listener stand-in is a script")
def test_a_listener_call_that_a_ctrl_c_interrupts_is_killed_with_its_children(
    tmp_path: Path,
) -> None:
    pids = tmp_path / "pids"
    listener = tmp_path / "listener"
    listener.write_text(
        f"#!{sys.executable}\n"
        "import os, subprocess, sys, time\n"
        "sleeper = [sys.executable, '-c', 'import time; time.sleep(60)']\n"
        "child = subprocess.Popen(sleeper)\n"
        f"open({str(pids)!r}, 'w').write(f'{{os.getpid()}} {{child.pid}}')\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    listener.chmod(0o755)
    watch = Watch(
        Host.CODEX,
        tmp_path / "state",
        tmp_path / "profile",
        listener,
        tmp_path / "config",
    )
    # The Ctrl+C reaches the launcher while it waits for the listener, once the
    # listener has started its child.
    waiter = threading.Thread(
        target=after_pids, args=(pids, lambda: os.kill(os.getpid(), signal.SIGINT))
    )
    waiter.start()
    interrupted = False
    try:
        watch.call("sessions", detached=True)
    except KeyboardInterrupt:
        interrupted = True
    waiter.join()
    assert interrupted
    listener_pid, child_pid = (int(pid) for pid in pids.read_text().split())
    try:
        for _ in range(100):
            if gone(listener_pid) and gone(child_pid):
                break
            time.sleep(0.05)
        assert gone(listener_pid)
        assert gone(child_pid)
    finally:
        for pid in (listener_pid, child_pid):
            with suppress(psutil.NoSuchProcess):
                psutil.Process(pid).kill()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.skipif(sys.platform == "win32", reason="Windows has no sessions")
@pytest.mark.parametrize("detach", [False, True])
def test_only_a_detached_server_leaves_the_callers_session(
    detach: bool, tmp_path: Path
) -> None:
    pidfile = tmp_path / "server.pid"
    server = (
        "import os, sys\n"
        f"open({str(pidfile)!r}, 'w').write(str(os.getpid()))\n"
        "sys.stdin.readline()\n"
        'print(\'{"id": 1, "result": {}}\', flush=True)\n'
        "sys.stdin.read()\n"
    )

    async def leaves_session() -> bool:
        async with codex.connect(
            [sys.executable, "-c", server],
            environment=profile(tmp_path / "project"),
            detach=detach,
        ):
            # Windows has no sessions to compare.
            leaves = detach
            if sys.platform != "win32":
                leaves = os.getsid(int(pidfile.read_text())) != os.getsid(0)
            return leaves

    assert asyncio.run(leaves_session()) is detach


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_recipient_in_a_subdirectory_loads_that_directorys_selection(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "repo"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    nested = root / "captions"
    nested.mkdir()
    identity = UUID("019a0000-0000-7000-8000-000000000002")
    client = AsyncMock(spec=Codex)
    updated = datetime(2026, 1, 1, tzinfo=UTC)
    client.find.return_value = Session(identity, nested, "", updated)
    client.terminal_launch.return_value = TerminalLaunch(
        ("resume", str(identity)), ModelSettings("gpt-6-luna", "low")
    )
    connection = MagicMock()
    connection.return_value.__aenter__.return_value = client
    monkeypatch.setattr(codex, "connect", connection)
    opened = asyncio.run(
        recipient(
            ["codex"],
            root,
            "Check the captions",
            ModelSettings("gpt-6-luna", "low"),
            "Assignment",
            None,
            str(identity),
            {},
            Watch(Host.CODEX, tmp_path, tmp_path, tmp_path, tmp_path),
        )
    )
    assert opened.directory == nested
    served = [call.kwargs.get("directory") for call in connection.call_args_list]
    assert served == [None, nested]
    client.acquire.assert_awaited_once_with(identity, nested)


@pytest.mark.parametrize("value", [10**40, True, "yesterday"])
def test_invalid_history_dates_are_reported(tmp_path: Path, value: object) -> None:
    metadata = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(tmp_path),
        "updatedAt": value,
    }
    with pytest.raises(TjenticError, match="timestamp"):
        Session.from_thread(metadata)


def test_delivery_requires_matching_user_turn_and_completed_reply() -> None:
    user = {"type": "userMessage", "content": [{"type": "text", "text": "check A"}]}
    reply = {"type": "agentMessage", "text": "check B"}
    items = [user, reply]
    assert receipt([{"status": "completed", "items": items}], "check A") == "check B"
    assert receipt([{"status": "completed", "items": items}], "check B") is None
    with pytest.raises(TjenticError, match="interrupted"):
        receipt([{"status": "interrupted", "items": items}], "check A")


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_missing_codex_terminal_after_successful_preflight_ends_as_not_started(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, private_state: Path
) -> None:
    monkeypatch.chdir(tmp_path)
    server = MagicMock()
    client = server.return_value.__aenter__.return_value
    client.request = AsyncMock(return_value={"config": {}})
    monkeypatch.setattr(codex, "connect", server)
    watch = Watch(
        Host.CODEX,
        tmp_path / "state",
        private_state / "codex",
        listener_path(),
        tmp_path / "config",
    )
    with pytest.raises(FileNotFoundError, match=r".+"):
        asyncio.run(
            codex.terminal([str(tmp_path / "missing-codex")], None, {}, watch=watch)
        )
    client.request.assert_awaited_once_with("config/read", {"cwd": str(tmp_path)})
    with sqlite3.connect(watch.state / "workflows.sqlite3") as db:
        assert db.execute("SELECT end_reason FROM launches").fetchall() == [
            ("not-started",)
        ]


def test_launch_options_read_no_selection_in_an_untrusted_folder(
    stale_branch: Path,
) -> None:
    environment = profile(stale_branch)
    (Path(environment["CODEX_HOME"]) / "config.toml").write_text(
        f'[projects.{json.dumps(str(stale_branch))}]\ntrust_level = "untrusted"\n',
        encoding="utf-8",
    )
    (stale_branch / ".codex/config.toml").write_text("not [valid", encoding="utf-8")
    assert launch_options(stale_branch, environment) == []
