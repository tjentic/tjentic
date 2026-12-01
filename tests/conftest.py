import json
import subprocess
from pathlib import Path

import pytest


@pytest.fixture(autouse=True)
def private_state(
    tmp_path_factory: pytest.TempPathFactory, monkeypatch: pytest.MonkeyPatch
) -> Path:
    """Keep every test away from the developer's TJ state and native profiles.

    The native component migrates the workflow database it opens, so a test that
    reached the real state directory would upgrade live data. Returns the root that
    holds `xdg_state_home` and the `claude` and `codex` profiles.
    """
    root = tmp_path_factory.mktemp("private")
    for name in ("XDG_STATE_HOME", "LOCALAPPDATA", "XDG_CONFIG_HOME", "APPDATA"):
        monkeypatch.setenv(name, str(root / name.lower()))
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(root / "claude"))
    monkeypatch.setenv("CODEX_HOME", str(root / "codex"))
    return root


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
