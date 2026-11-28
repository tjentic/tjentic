"""Run CLI commands in a fixture-owned project and profile."""

import subprocess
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
