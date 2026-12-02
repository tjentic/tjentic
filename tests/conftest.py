import json
import subprocess
from collections.abc import Callable
from pathlib import Path

import pytest
from fake_install import Rig, build_rig, install_at

from tjentic.update import Installation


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
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(root / "claude"))
    monkeypatch.setenv("CODEX_HOME", str(root / "codex"))
    return root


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
