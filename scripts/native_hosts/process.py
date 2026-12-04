"""Run CLI commands in a fixture-owned project and profile."""

import subprocess
import tempfile
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path


def run(
    cwd: Path, env: dict[str, str], *command: str, check: bool = True
) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(
        command,
        cwd=cwd,
        env=env,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        stdin=subprocess.DEVNULL,
        timeout=90,
    )
    if check and result.returncode:
        raise RuntimeError(f"{command!r} failed: {result.stderr} {result.stdout}")
    return result


def write(path: Path, body: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body, encoding="utf-8")


@contextmanager
def scratch(prefix: str) -> Iterator[Path]:
    """Yield a scratch folder, removed once every process run in it has ended.

    A session starts a detached `tj-listener runtime` in its state folder, which
    outlives the session and would keep writing there while the folder is removed.
    """
    with tempfile.TemporaryDirectory(prefix=prefix) as directory:
        try:
            yield Path(directory)
        finally:
            # Each process started for this folder names it on its command line.
            subprocess.run(
                ["pkill", "--signal", "KILL", "--full", "--", directory], check=False
            )
