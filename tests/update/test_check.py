import os
import shutil
import subprocess
import sys
import time
from datetime import UTC, datetime
from pathlib import Path
from uuid import uuid4

import pytest
from fake_install import Rig, posix, write_database

from tjentic.cli import main

NOW = datetime(2026, 12, 1, 14, 30, 5, tzinfo=UTC)


@posix
def test_behind_install_updates_before_the_session(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    latest = rig.advance()

    assert rig.run("claude") is None

    (call,) = rig.uv_calls()
    assert call["argv"] == [
        "tool",
        "upgrade",
        "--reinstall-package",
        "tjentic",
        "tjentic",
    ]
    assert call["cwd"] == str(rig.cache / "tjentic")
    assert call["environment"]["TMPDIR"].startswith(str(rig.cache))
    assert call["environment"]["CARGO_TARGET_DIR"].startswith(str(rig.cache))
    assert call["environment"]["UV_TOOL_DIR"] == str(rig.installation.venv.parent)
    launcher = str(rig.installation.launcher)
    assert rig.replacements == [(launcher, [launcher, "claude"])]
    assert rig.client_starts() == []
    errors = capsys.readouterr().err
    assert (
        f"this build ({rig.first[:7]}) is behind main at {rig.source.as_uri()}"
        in errors
    )
    assert f"tj: updated to {latest[:7]}. Starting tj claude." in errors


@posix
def test_current_install_starts_without_updating(
    rig: Rig, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    project = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    monkeypatch.chdir(project)
    rig.install(rig.advance())

    assert rig.run("claude") == 0

    assert rig.uv_calls() == []
    assert rig.replacements == []
    assert len(rig.client_starts()) == 1


@posix
def test_unreachable_source_refuses(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    shutil.rmtree(rig.source)

    assert rig.run("claude") == 1

    errors = capsys.readouterr().err
    assert f"tj: can't tell whether this build ({rig.first[:7]}) is current" in errors
    assert "Nothing started, because an old build must not run." in errors
    assert rig.uv_calls() == []
    assert rig.client_starts() == []


@posix
def test_failed_build_refuses(rig: Rig, capsys: pytest.CaptureFixture[str]) -> None:
    latest = rig.advance()
    rig.set_uv("fail")

    assert rig.run("claude") == 1

    errors = capsys.readouterr().err
    assert f"the update from {rig.first[:7]} to {latest[:7]} failed" in errors
    assert "uv exited with status 2" in errors
    assert f"uv tool install --force 'git+{rig.source.as_uri()}@{rig.first}'" in errors
    assert rig.installation.commit == rig.first
    assert rig.replacements == []
    assert rig.client_starts() == []


@posix
def test_unchanged_install_refuses(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    latest = rig.advance()
    rig.set_uv("unchanged")

    assert rig.run("claude") == 1

    assert (
        f"uv finished, but tj is still at {rig.first[:7]} instead of {latest[:7]}"
        in capsys.readouterr().err
    )
    assert rig.replacements == []


@posix
@pytest.mark.skipif(
    sys.platform == "win32" or os.geteuid() == 0,
    reason="root can write to a read-only folder",
)
def test_failed_copy_refuses(rig: Rig, capsys: pytest.CaptureFixture[str]) -> None:
    rig.advance()
    write_database(rig.state, rows=2)
    rig.state.chmod(0o500)
    try:
        assert rig.run("claude") == 1
    finally:
        rig.state.chmod(0o700)

    assert "can't copy the workflow database before updating" in capsys.readouterr().err
    assert rig.uv_calls() == []


@posix
def test_concurrent_launches_build_once(rig: Rig) -> None:
    rig.advance()
    rig.set_uv("hold")
    first = rig.spawn("first", "claude")
    wait_for(rig.root / "uv-started")
    second = rig.spawn("second", "claude")
    wait_for(rig.root / "second.err", "Waiting for it to finish.")
    (rig.root / "uv-release").write_text("", encoding="utf-8")

    assert first.wait(timeout=30) == 0
    assert second.wait(timeout=30) == 0

    assert len(rig.uv_calls()) == 1
    assert (rig.root / "first.replaced").exists()
    assert (rig.root / "second.replaced").exists()


def wait_for(path: Path, text: str = "") -> None:
    for _ in range(1000):
        if path.exists() and text in path.read_text(encoding="utf-8"):
            return
        time.sleep(0.02)
    pytest.fail(f"{path} never held {text!r}")


@posix
def test_install_without_receipt_refuses(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.advance()
    (rig.installation.venv / "uv-receipt.toml").unlink()

    assert rig.run("claude") == 1

    assert (
        f"Install it with: uv tool install git+{rig.source.as_uri()}@main"
        in capsys.readouterr().err
    )
    assert rig.uv_calls() == []


@pytest.mark.skipif(os.name != "nt", reason="the other platforms update themselves")
def test_windows_refuses_with_the_command(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.advance()

    assert rig.run("claude") == 1

    assert (
        "run: uv tool upgrade --reinstall-package tjentic tjentic"
        in capsys.readouterr().err
    )
    assert rig.uv_calls() == []


@posix
def test_update_asks_the_listener_to_hand_over(rig: Rig) -> None:
    rig.advance()

    rig.require(NOW)

    assert (rig.state / "pr-listener.handover").exists()
    assert not (rig.state / "pr-listener.lock").exists()


@posix
def test_update_goes_on_when_the_hand_over_request_fails(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.advance()
    # A directory where the request file goes makes writing it fail.
    (rig.state / "pr-listener.handover").mkdir(parents=True)

    assert rig.run("claude") is None

    assert "It keeps the old build until its waits end" in capsys.readouterr().err
    assert len(rig.replacements) == 1


@posix
@pytest.mark.parametrize(
    "damage",
    [
        b'{"vcs_info": {"vcs": "git"}}',
        b"{not json",
        b'{"url": "\xff\xfe"}',
    ],
    ids=["missing url", "invalid JSON", "not UTF-8"],
)
def test_unreadable_record_refuses_without_starting(
    damage: bytes, rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.advance()
    # The install was read before its record was damaged, as when another tj wrote it.
    (rig.dist_info / "direct_url.json").write_bytes(damage)

    assert main(["claude"], installation=rig.base, replace=rig.replace) == 1

    errors = capsys.readouterr().err
    assert "\ntj: can't read how tj is installed: " in errors
    assert errors.endswith("claude and codex still run on their own.\n")
    assert rig.uv_calls() == []
    assert rig.replacements == []
    assert rig.client_starts() == []


@posix
def test_refusal_in_a_session_names_no_workaround(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setenv("CLAUDE_CODE_SESSION_ID", str(uuid4()))
    rig.advance()
    rig.set_uv("fail")

    assert rig.run("claude") == 1

    errors = capsys.readouterr().err
    assert "Report this to the user." in errors
    assert "uv tool install" not in errors
    assert "still run on their own" not in errors
