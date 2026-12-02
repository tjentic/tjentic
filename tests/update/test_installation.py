import os
from collections.abc import Callable
from datetime import UTC, datetime
from pathlib import Path
from typing import NoReturn

import pytest

from tjentic.update import Installation, Origin, require_current

COMMIT = "a" * 40
NOW = datetime(2026, 12, 1, 14, 30, 5, tzinfo=UTC)


@pytest.mark.parametrize(
    ("record", "origin", "notice"),
    [
        (
            {"url": "file:///work/tjentic", "dir_info": {"editable": True}},
            Origin.EDITABLE,
            None,
        ),
        (
            {"url": "file:///work/tjentic", "dir_info": {}},
            Origin.FOLDER,
            "installed from /work/tjentic, so it isn't kept up to date",
        ),
        (
            {"url": "file:///dist/tjentic.whl", "archive_info": {"hash": "sha256=0"}},
            Origin.FOLDER,
            "installed from /dist/tjentic.whl, so it isn't kept up to date",
        ),
        (
            {
                "url": "https://github.com/tjentic/tjentic.git",
                "vcs_info": {
                    "vcs": "git",
                    "requested_revision": COMMIT,
                    "commit_id": COMMIT,
                },
            },
            Origin.PINNED,
            "this build is pinned to aaaaaaa, so it isn't updated",
        ),
        (None, Origin.UNRECORDED, "has no install record, so it isn't kept up to date"),
    ],
)
def test_untracked_installs_start(
    record: dict[str, object] | None,
    origin: Origin,
    notice: str | None,
    make_installation: Callable[[dict[str, object] | None], Installation],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    installation = make_installation(record)
    # Without Git or uv on PATH, a command that reached either would fail.
    monkeypatch.setenv("PATH", "")

    def never(program: str, argv: list[str]) -> NoReturn:
        pytest.fail(f"replaced the process with {program}")

    require_current(installation, ["claude"], os.environ, Path.cwd(), NOW, never)

    assert installation.origin is origin
    errors = capsys.readouterr().err
    if notice is None:
        assert errors == ""
    else:
        assert notice in errors
