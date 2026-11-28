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
def editorial(tmp_path: Path) -> Path:
    project = tmp_path / "project"
    subprocess.run(
        ["git", "init", "-q", "--initial-branch=trunk", str(project)], check=True
    )
    for folder in (".claude-plugin", ".claude", ".codex"):
        (project / folder).mkdir()
    pins = {"captions": "1" * 40, "voice": "2" * 40, "archived": "3" * 40}
    plugins = [
        {
            "name": name,
            "source": {
                "source": "url",
                "url": f"https://example.org/{name}",
                "sha": pin,
            },
        }
        for name, pin in pins.items()
    ]
    (project / ".claude-plugin/marketplace.json").write_text(
        json.dumps({"name": "editorial", "plugins": plugins}), encoding="utf-8"
    )
    selected = {f"{name}@editorial": True for name in ("captions", "voice")}
    (project / ".claude/settings.json").write_text(
        json.dumps({"enabledPlugins": selected}), encoding="utf-8"
    )
    (project / ".codex/config.toml").write_text(
        "".join(f'[plugins."{key}"]\nenabled = true\n' for key in selected),
        encoding="utf-8",
    )
    return project
