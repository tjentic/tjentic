import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from tjentic import standards
from tjentic.cli import main
from tjentic.hosts.claude import plugins as claude
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Catalog
from tjentic.plugins.startup import Installation
from tjentic.sessions.claude import conventions_file


@pytest.mark.parametrize(
    ("environment", "expected"),
    [
        ({"CLAUDECODE": "1"}, Host.CLAUDE),
        ({"CLAUDECODE": "0"}, None),
        ({"CLAUDECODE": "false"}, None),
        ({"CLAUDECODE": "0", "CODEX_THREAD_ID": "thread"}, Host.CODEX),
        ({"CLAUDECODE": "0", "CLAUDE_CODE_SESSION_ID": "session"}, Host.CLAUDE),
    ],
)
def test_current_host_uses_claudes_native_marker_value(
    environment: dict[str, str], expected: Host | None
) -> None:
    assert Host.current(environment) is expected


@pytest.mark.parametrize("host", list(Host))
def test_managed_launcher_selects_its_host_over_inherited_session_ids(
    host: Host,
) -> None:
    environment = {other.session_variable: "inherited" for other in Host}
    assert Host.current({**environment, "TJ_HOST": host.value}) is host


def test_check_refuses_conventions_a_claude_launch_would_refuse(
    editorial: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(editorial)
    (editorial / ".claude/settings.json").write_text(
        json.dumps({"enabledPlugins": {"voice@editorial": True}}), encoding="utf-8"
    )
    skill = tmp_path / "voice" / "skills" / "conventions" / "bad name" / "SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text("A rule", encoding="utf-8")
    installs = {"voice@editorial": Installation(tmp_path / "voice", "0" * 40)}
    # Installing and checking the plugin is the adapter's own test.
    monkeypatch.setattr(claude, "resolve", lambda catalog, *_, **__: catalog)
    monkeypatch.setattr(claude, "check_startup", lambda *_: installs)

    assert main(["plugins", "check", "--host", "claude"]) == 1

    output = capsys.readouterr()
    assert "bad name" in output.err
    assert "Verified" not in output.out


def test_each_host_uses_its_enabled_publisher_from_the_checkout(
    editorial: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(editorial)
    (editorial / ".claude/settings.json").write_text(
        json.dumps({"enabledPlugins": {"voice@editorial": True}}), encoding="utf-8"
    )
    (editorial / ".codex/config.toml").write_text(
        '[plugins."captions@editorial"]\nenabled = true\n', encoding="utf-8"
    )
    for host, name in [("claude", "voice"), ("codex", "captions")]:
        monkeypatch.setenv("TJ_HOST", host)
        for provider in Host:
            monkeypatch.setenv(provider.session_variable, "session")
        assert main(["plugins", "update", "--dry-run"]) == 0
        assert capsys.readouterr().out.splitlines() == [
            f"{name}@editorial from marketplace editorial"
        ]


def test_native_selection_from_linked_checkout_preserves_instruction_files(
    editorial: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    primary = editorial
    notes = b"# Team notes\n"
    (primary / "AGENTS.md").write_bytes(notes)
    subprocess.run(["git", "add", "."], cwd=primary, check=True)
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "Adopt plugins",
        ],
        cwd=primary,
        check=True,
    )
    for directory in (primary / ".worktrees" / "nested", tmp_path / "sibling"):
        subprocess.run(
            ["git", "worktree", "add", "-q", "--detach", str(directory)],
            cwd=primary,
            check=True,
        )
        child = directory / "listener"
        child.mkdir()
        instructions = directory / "AGENTS.md"
        original = instructions.read_bytes()
        monkeypatch.chdir(child)
        for host in ("codex", "claude"):
            assert main(["plugins", "update", "--dry-run", "--host", host]) == 0
            output = capsys.readouterr().out.splitlines()
            assert [row.split()[0] for row in output] == [
                "captions@editorial",
                "voice@editorial",
            ]
        assert instructions.read_bytes() == original
        instructions.write_bytes(
            original + b"<!-- tjentic:standards:start -->\nold rules\n"
            b"<!-- tjentic:standards:end -->\n"
        )
        assert main(["plugins", "check", "--host", "codex"]) == 1
        assert "marked standards block" in capsys.readouterr().err


def test_old_selection_reports_migration_without_rewriting_notes(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    (tmp_path / ".tjentic").mkdir()
    (tmp_path / ".tjentic/standards.toml").write_text(
        "standards = []", encoding="utf-8"
    )
    monkeypatch.chdir(tmp_path)
    assert main(["plugins", "update", "--host", "codex"]) == 1
    assert "Migrate" in capsys.readouterr().err
    assert not (tmp_path / "AGENTS.md").exists()


@pytest.mark.parametrize("action", ["update", "check"])
def test_plugins_require_a_host_before_touching_a_profile_outside_a_session(
    editorial: Path, monkeypatch: pytest.MonkeyPatch, action: str
) -> None:
    launcher = shutil.which("tj", path=str(Path(sys.executable).parent))
    assert launcher is not None
    profiles = editorial.parent / "profiles"
    for host in Host:
        monkeypatch.delenv(host.session_variable, raising=False)
        monkeypatch.setenv(host.profile_variable, str(profiles / host.value))
    monkeypatch.delenv("CLAUDECODE", raising=False)

    def invoke() -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [launcher, "plugins", action],
            cwd=editorial,
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )

    for marker in ("", "codex", "claude"):
        monkeypatch.setenv("TJ_HOST", marker)
        result = invoke()
        assert result.returncode == 1
        assert "--host" in result.stderr
        assert not profiles.exists()
    monkeypatch.delenv("TJ_HOST")
    for host in Host:
        monkeypatch.setenv(host.session_variable, "inherited")
    result = invoke()
    assert result.returncode == 1
    assert "Both Claude and Codex" in result.stderr
    assert not profiles.exists()


@pytest.mark.parametrize("personal", [True, False])
def test_a_claude_session_takes_the_conventions_of_the_clones_personal_plugins(
    editorial: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    personal: bool,
) -> None:
    if personal:
        layer = editorial / ".git" / "tjentic"
        layer.mkdir()
        (layer / "config.toml").write_text(
            'plugins = ["notes@journal"]\n', encoding="utf-8"
        )
    for name in ("captions", "voice", "notes"):
        skill = tmp_path / name / "skills" / "conventions" / "pace" / "SKILL.md"
        skill.parent.mkdir(parents=True)
        skill.write_text(f"# {name}\n", encoding="utf-8")

    def check_startup(
        catalog: Catalog, directory: Path, plugins: list[str], environment: object
    ) -> dict[str, Installation]:
        # Installing and checking each plugin is the adapter's own test.
        return {
            identity: Installation(tmp_path / identity.partition("@")[0], "0" * 40)
            for identity in plugins
        }

    monkeypatch.setattr(claude, "resolve", lambda catalog, *_, **__: catalog)
    monkeypatch.setattr(claude, "check_startup", check_startup)
    environment = {"XDG_STATE_HOME": str(tmp_path / "state")}

    conventions = conventions_file(editorial, environment)

    assert conventions is not None
    names = ["captions:pace", "voice:pace", *(["notes:pace"] if personal else [])]
    text = conventions.read_text(encoding="utf-8")
    assert sorted(
        line.partition('"')[2].partition('"')[0]
        for line in text.splitlines()
        if line.startswith("<convention ")
    ) == sorted(names)
    # A review checks a change against the project's selection alone.
    assert sorted(standards.verified(Host.CLAUDE, editorial, environment)) == [
        "captions@editorial",
        "voice@editorial",
    ]


def test_plugins_commands_include_personal_plugins_for_claude_alone(
    editorial: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(editorial)
    layer = editorial / ".git" / "tjentic"
    layer.mkdir()
    (layer / "config.toml").write_text('plugins = ["notes@journal"]\n', "utf-8")

    assert main(["plugins", "update", "--dry-run", "--host", "claude"]) == 0
    assert "notes@journal from marketplace journal" in capsys.readouterr().out
    assert main(["plugins", "update", "--dry-run", "--host", "codex"]) == 0
    output = capsys.readouterr()
    assert "notes@journal" not in output.out
    assert "Codex doesn't load the plugins this clone selects personally" in (
        output.err
    )


def test_a_personal_layer_tj_cannot_read_stops_claude_but_not_codex(
    editorial: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(editorial)
    layer = editorial / ".git" / "tjentic"
    layer.mkdir()
    (layer / "config.toml").write_text('plugins = "notes@journal"\n', "utf-8")

    assert main(["plugins", "update", "--dry-run", "--host", "claude"]) != 0
    assert "config.toml" in capsys.readouterr().err
    assert main(["plugins", "update", "--dry-run", "--host", "codex"]) == 0
    assert "Codex doesn't load" not in capsys.readouterr().err


def test_a_personal_plugin_alone_leaves_an_unselected_projects_notes_alone(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    (tmp_path / "AGENTS.md").write_text(
        "<!-- tjentic:standards:start -->\nold rules\n", encoding="utf-8"
    )
    (tmp_path / ".git" / "tjentic").mkdir()
    (tmp_path / ".git" / "tjentic" / "config.toml").write_text(
        'plugins = ["notes@journal"]\n', encoding="utf-8"
    )
    monkeypatch.setattr(claude, "resolve", lambda catalog, *_, **__: catalog)
    monkeypatch.setattr(claude, "check_startup", lambda *_: {})

    assert standards.verified(Host.CLAUDE, tmp_path, {}, personal=True) == {}
