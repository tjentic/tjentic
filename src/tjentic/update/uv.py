"""Rebuild and reinstall this `tj` from its source with `uv tool upgrade`."""

import subprocess
from collections.abc import Mapping
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.update.installation import Installation


class BuildError(TjenticError):
    """uv could not rebuild and reinstall `tj`."""


def upgrade(
    installation: Installation, environment: Mapping[str, str], cwd: Path
) -> None:
    """Rebuild `tjentic` from its source and install it over `installation`.

    uv runs from `cwd`, so a `uv.toml` in the caller's checkout can't change the
    build, and its build folders go under `cwd` too. Its output goes to the terminal.
    """
    build = cwd / "build"
    scratch = build / "tmp"
    try:
        scratch.mkdir(mode=0o700, parents=True, exist_ok=True)
    except OSError as error:
        raise BuildError(f"can't create {scratch}: {error}") from error
    child = {
        **environment,
        "UV_TOOL_DIR": str(installation.venv.parent),
        "TMPDIR": str(scratch),
        "CARGO_TARGET_DIR": str(build / "target"),
    }
    try:
        with subprocess.Popen(
            ["uv", "tool", "upgrade", "--reinstall-package", "tjentic", "tjentic"],
            cwd=cwd,
            env=child,
        ) as process:
            status = process.wait()
    except OSError as error:
        raise BuildError(f"uv can't run: {error}") from error
    if status:
        raise BuildError(f"uv exited with status {status}; its output is above")
