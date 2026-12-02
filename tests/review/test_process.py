import subprocess
import sys
from pathlib import Path

import pytest

from tjentic.review.findings import ReviewIncompleteError
from tjentic.review.process import environment, run


def test_environment_drops_session_identity_and_moves_tj_state(tmp_path: Path) -> None:
    child = environment(
        {
            "CLAUDE_CODE_SESSION_ID": "s",
            "CODEX_THREAD_ID": "t",
            "TJ_HOST": "claude",
            "HOME": "h",
        },
        tmp_path,
    )

    assert "CLAUDE_CODE_SESSION_ID" not in child
    assert "CODEX_THREAD_ID" not in child
    assert "TJ_HOST" not in child
    assert child["HOME"] == "h"
    assert str(tmp_path) in child.values()


def test_run_returns_output_and_writes_standard_input(tmp_path: Path) -> None:
    code = "import sys; print(sys.stdin.read().upper())"

    assert run([sys.executable, "-c", code], tmp_path, {}, 30, stdin="hi") == "HI\n"


def test_run_fails_closed_on_a_non_zero_exit(tmp_path: Path) -> None:
    code = "import sys; print('broken', file=sys.stderr); sys.exit(3)"

    with pytest.raises(ReviewIncompleteError, match="exited with 3: broken"):
        run([sys.executable, "-c", code], tmp_path, {}, 30)


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX process groups")
def test_run_stops_the_whole_pass_at_its_deadline(tmp_path: Path) -> None:
    marker = tmp_path / "survived"
    child = (
        f"import time, pathlib; time.sleep(3); pathlib.Path({str(marker)!r}).touch()"
    )
    code = (
        "import subprocess, sys, time; "
        f"subprocess.Popen([sys.executable, '-c', {child!r}]); time.sleep(30)"
    )

    with pytest.raises(ReviewIncompleteError, match="within 1 seconds"):
        run([sys.executable, "-c", code], tmp_path, {}, 1)

    run([sys.executable, "-c", "import time; time.sleep(4)"], tmp_path, {}, 30)
    assert not marker.exists()


def test_run_reports_standard_output_when_standard_error_is_empty(
    tmp_path: Path,
) -> None:
    code = 'import sys; print(\'{"result": "Invalid API key"}\'); sys.exit(1)'

    with pytest.raises(ReviewIncompleteError, match="Invalid API key"):
        run([sys.executable, "-c", code], tmp_path, {}, 30)


def test_run_stops_the_pass_when_interrupted(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    started: list[subprocess.Popen[str]] = []
    communicate = subprocess.Popen.communicate

    def interrupted(
        process: subprocess.Popen[str],
        stdin: str | None = None,
        timeout: float | None = None,
    ) -> tuple[str, str]:
        if not started:
            started.append(process)
            raise KeyboardInterrupt("Ctrl-C")
        return communicate(process, stdin, timeout)

    monkeypatch.setattr(subprocess.Popen, "communicate", interrupted)

    with pytest.raises(KeyboardInterrupt, match="Ctrl-C"):
        run([sys.executable, "-c", "import time; time.sleep(30)"], tmp_path, {}, 60)

    assert started[0].poll() is not None
