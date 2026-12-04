import argparse
import asyncio
import json
import shutil
import subprocess
import sys
from collections.abc import Callable, Iterator, Mapping
from datetime import UTC, datetime
from pathlib import Path
from typing import NamedTuple
from unittest.mock import AsyncMock, MagicMock
from uuid import UUID

import pytest
from fake_install import Rig, build_rig, install_at

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.references import is_reference
from tjentic.sessions.codex import (
    Codex,
    ModelSettings,
    OpenedSession,
    Session,
    TerminalLaunch,
)
from tjentic.terminal import Kitty
from tjentic.update import Installation
from tjentic.workflows.handoff import handoff
from tjentic.workflows.lanes import Lane

SENDER = "019a0000-0000-7000-8000-000000000001"
RECEIVER = UUID("019a0000-0000-7000-8000-000000000002")
# Found before any test narrows PATH.
PKILL = shutil.which("pkill") or "pkill"
POWERSHELL = shutil.which("powershell") or "powershell"


@pytest.fixture(autouse=True)
def private_state(
    tmp_path_factory: pytest.TempPathFactory, monkeypatch: pytest.MonkeyPatch
) -> Iterator[Path]:
    """Keep every test away from the developer's TJ state, runtime and native profiles.

    The native component migrates the workflow database it opens, so a test that
    reached the real state directory would upgrade live data. A session start runs a
    detached runtime, whose socket goes in the private runtime folder and which ends
    with the test. Yields the root that holds `xdg_state_home` and the `claude` and
    `codex` profiles.
    """
    root = tmp_path_factory.mktemp("private")
    for name in (
        "XDG_STATE_HOME",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "APPDATA",
        "XDG_CACHE_HOME",
        "UV_TOOL_DIR",
        "UV_TOOL_BIN_DIR",
    ):
        monkeypatch.setenv(name, str(root / name.lower()))
    # A session start opens the dashboard's tab in the Kitty this names.
    monkeypatch.delenv("KITTY_LISTEN_ON", raising=False)
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(root / "claude"))
    monkeypatch.setenv("CODEX_HOME", str(root / "codex"))
    run = root / "run"
    run.mkdir(mode=0o700)
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(run))
    yield root
    if next(root.rglob("runtime.log"), None) is not None:
        end_processes_naming(root)


def end_processes_naming(folder: Path) -> None:
    """End every process whose command line names `folder`."""
    if sys.platform == "win32":
        # This PowerShell leaves itself out: its own command line names the folder.
        command = [
            POWERSHELL,
            "-NoProfile",
            "-Command",
            "Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and "
            f"$_.CommandLine -like '*{folder}*' }} | "
            "Invoke-CimMethod -MethodName Terminate | Out-Null",
        ]
    else:
        command = [PKILL, "--signal", "KILL", "--full", "--", str(folder)]
    subprocess.run(command, check=False)


@pytest.fixture
def stale_branch(tmp_path: Path) -> Path:
    """A worktree cut before its repository moved to the `tjentic` marketplace.

    The main worktree is its sibling `project`, and Codex trusts it.
    """
    project, branch = tmp_path / "project", tmp_path / "stale"

    def git(*args: str) -> None:
        subprocess.run(
            [
                "git",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgsign=false",
                *args,
            ],
            cwd=project,
            check=True,
            capture_output=True,
        )

    def select(plugin: str) -> None:
        market = plugin.partition("@")[2]
        (project / ".codex/config.toml").write_text(
            f'[marketplaces.{market}]\nsource_type = "git"\n'
            f'source = "https://example.org/{market}.git"\n'
            f'[plugins."{plugin}"]\nenabled = true\n',
            encoding="utf-8",
        )
        git("add", ".")
        git("commit", "-qm", f"Select {plugin}")

    (project / ".codex").mkdir(parents=True)
    git("init", "-q", "--initial-branch=trunk")
    select("rust@tjentic-project")
    git("tag", "before-move")
    select("rust@tjentic")
    git("worktree", "add", "-q", "-b", "work", str(branch), "before-move")
    profile = tmp_path / "codex-profile"
    profile.mkdir()
    (profile / "config.toml").write_text(
        f'[projects.{json.dumps(str(project))}]\ntrust_level = "trusted"\n',
        encoding="utf-8",
    )
    return branch


@pytest.fixture
def editorial(tmp_path: Path) -> Path:
    project = tmp_path / "project"
    subprocess.run(
        ["git", "init", "-q", "--initial-branch=trunk", str(project)], check=True
    )
    for folder in (".claude", ".codex"):
        (project / folder).mkdir()
    selected = {f"{name}@editorial": True for name in ("captions", "voice")}
    (project / ".claude/settings.json").write_text(
        json.dumps({"enabledPlugins": selected}), encoding="utf-8"
    )
    (project / ".codex/config.toml").write_text(
        "".join(f'[plugins."{key}"]\nenabled = true\n' for key in selected),
        encoding="utf-8",
    )
    return project


@pytest.fixture
def make_installation(
    tmp_path: Path,
) -> Callable[[dict[str, object] | None], Installation]:
    """Lay out an install holding the given `direct_url.json`, or none."""
    return lambda record: install_at(tmp_path / "plain", record)


@pytest.fixture
def rig(tmp_path: Path, private_state: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    """An install at the first commit of a local repository whose `main` can move on."""
    return build_rig(tmp_path, private_state, monkeypatch)


class SessionHandoff(NamedTuple):
    """A repository and TJ's state, with `tj handoff` as run from session `sender`."""

    repo: Path
    state: Path
    sender: str
    run: Callable[..., int]
    arguments: Callable[..., argparse.Namespace]


@pytest.fixture
def session_handoff(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> SessionHandoff:
    """The handoff of a session whose recipient tab fails to open, so a run ends at
    that boundary. Only the client connection and Kitty are mocked.

    `run(arguments, caller=sender, environment=None)` runs the handoff, and
    `arguments(name, next_=None)` builds a handoff's arguments,
    whose next action is the name unless `next_` says otherwise.
    """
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

    def arguments(name: str, *, next_: str | None = None) -> argparse.Namespace:
        return argparse.Namespace(
            item=name,
            next=next_ or name,
            accept=None,
            retry=None,
            cancel=None,
            to=None,
            lane=Lane.L1,
            reason="Consequential design.",
            title=None if is_reference(name) else "Task tab",
        )

    return SessionHandoff(repo, state, SENDER, run, arguments)
