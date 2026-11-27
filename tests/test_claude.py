import json
import sys
from pathlib import Path
from uuid import UUID

import pytest

from tjterm.sessions.claude import launch


@pytest.mark.parametrize(
    "session_id", [None, UUID("019a0000-0000-7000-8000-000000000001")]
)
def test_launch_keeps_the_project_and_forwards_native_resume(
    session_id: UUID | None,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(tmp_path)
    script = (
        "import json, os, sys; print(json.dumps([os.getcwd(), sys.argv[1:]])); "
        "sys.exit(23)"
    )
    assert launch([sys.executable, "-c", script], session_id) == 23
    expected_args = ["--resume", str(session_id)] if session_id else []
    assert json.loads(capfd.readouterr().out) == [str(tmp_path), expected_args]
