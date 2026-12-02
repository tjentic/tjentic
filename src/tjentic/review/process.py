"""Run one reviewer pass under its deadline, apart from your session and TJ state."""

import os
import signal
import subprocess
from collections.abc import Mapping, Sequence
from contextlib import suppress
from pathlib import Path

from tjentic.hosts.host import Host
from tjentic.review.findings import ReviewIncompleteError


def environment(inherited: Mapping[str, str], state: Path) -> dict[str, str]:
    """The caller's environment without a session's identity, with its own TJ state.

    A `tj` the reviewer runs then finds an empty state folder, never your database.
    """
    identities = {host.session_variable for host in Host} | {"CLAUDECODE", "TJ_HOST"}
    child = {name: value for name, value in inherited.items() if name not in identities}
    child["LOCALAPPDATA" if os.name == "nt" else "XDG_STATE_HOME"] = str(state)
    return child


def run(
    command: Sequence[str],
    directory: Path,
    environment: Mapping[str, str],
    timeout: float,
    *,
    stdin: str | None = None,
) -> str:
    """The pass's standard output. Standard input is closed once `stdin` is written."""
    name = Path(command[0]).name
    try:
        process = subprocess.Popen(
            command,
            cwd=directory,
            env=environment,
            stdin=subprocess.PIPE if stdin is not None else subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            # Its own process group, so a deadline stops everything it started.
            start_new_session=os.name != "nt",
        )
    except OSError as error:
        raise ReviewIncompleteError(f"Could not start {name}: {error}") from error
    try:
        output, errors = process.communicate(stdin, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        _stop(process)
        raise ReviewIncompleteError(
            f"{name} did not finish within {timeout:.0f} seconds."
        ) from error
    if process.returncode:
        detail = errors.strip().splitlines()[-1:] or ["no message"]
        raise ReviewIncompleteError(
            f"{name} exited with {process.returncode}: {detail[0]}"
        )
    return output


def _stop(process: subprocess.Popen[str]) -> None:
    if os.name == "nt":
        process.kill()
    else:
        with suppress(ProcessLookupError):  # It ended on its own.
            os.killpg(process.pid, signal.SIGKILL)
    process.communicate()
