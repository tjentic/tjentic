import argparse
import sys
from pathlib import Path

import pytest

from tjentic import dashboard


def recording_listener(tmp_path: Path) -> tuple[Path, Path]:
    """A stand-in `tj-listener` that writes its arguments, one per line, to a file."""
    record = tmp_path / "arguments"
    listener = tmp_path / "tj-listener"
    listener.write_text(
        f"#!{sys.executable}\n"
        "import sys\n"
        f"open({str(record)!r}, 'w').write('\\n'.join(sys.argv[1:]))\n"
    )
    listener.chmod(0o755)
    return listener, record


@pytest.mark.skipif(sys.platform == "win32", reason="the stand-in is a script")
def test_tj_dashboard_hands_its_flags_to_the_listener(tmp_path: Path) -> None:
    listener, record = recording_listener(tmp_path)
    args = argparse.Namespace(here=True, scope=tmp_path)

    assert dashboard.run(args, listener=listener) == 0
    assert record.read_text().splitlines() == [
        "dashboard",
        "--here",
        "--scope",
        str(tmp_path),
    ]


@pytest.mark.skipif(sys.platform == "win32", reason="the stand-in is a script")
def test_a_session_start_in_kitty_opens_the_dashboard_for_every_project(
    tmp_path: Path,
) -> None:
    listener, record = recording_listener(tmp_path)

    dashboard.ensure({"KITTY_LISTEN_ON": "unix:/nowhere"}, listener=listener)

    assert record.read_text().splitlines() == [
        "dashboard",
        "--ensure",
        "--scope",
        str(Path.home()),
    ]


def test_a_session_start_outside_kitty_opens_nothing(tmp_path: Path) -> None:
    listener, record = recording_listener(tmp_path)

    dashboard.ensure({}, listener=listener)

    assert not record.exists()


def test_a_dashboard_that_cannot_start_never_stops_a_session(tmp_path: Path) -> None:
    dashboard.ensure(
        {"KITTY_LISTEN_ON": "unix:/nowhere"}, listener=tmp_path / "missing"
    )
