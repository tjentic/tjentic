"""Update this `tj` to its source's latest commit before it starts a session."""

import os
import shutil
import subprocess
import sys
from collections.abc import Callable, Mapping, Sequence
from contextlib import ExitStack
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import NoReturn

from tjentic import folders
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import request_handover
from tjentic.locking import wait
from tjentic.update.git import SourceError, head
from tjentic.update.installation import (
    Installation,
    InstallationError,
    short_commit,
)
from tjentic.update.uv import BuildError, upgrade
from tjentic.workflows.store import preserve

_LOCK = "tjentic-update.lock"
_UPGRADE = "uv tool upgrade --reinstall-package tjentic tjentic"


class UpdateError(TjenticError):
    """`tj` can't check or update this build, so it starts nothing."""


@dataclass(frozen=True, slots=True)
class _Refusals:
    """The refusals of one command, ended for whoever ran it."""

    command: str
    environment: Mapping[str, str]

    @property
    def at_plain_shell(self) -> bool:
        return Host.current(self.environment) is None

    def error(self, message: str) -> UpdateError:
        if self.at_plain_shell:
            ending = "claude and codex still run on their own."
        else:
            ending = (
                "Report this to the user. "
                "Don't start claude or codex directly or reinstall tj to get round it."
            )
        return UpdateError(f"{message} {ending}")


def require_current(
    installation: Installation,
    arguments: Sequence[str],
    environment: Mapping[str, str],
    state: Path,
    now: datetime,
    replace: Callable[[str, list[str]], NoReturn],
) -> None:
    """Return when this build may start `arguments`, or start a newer build instead.

    A build that isn't kept current starts with its notice. A tracking build is compared
    with its source's branch. If it is behind, `tj` copies the workflow database in
    `state`, has uv rebuild it, and starts the new build with the same arguments through
    `replace`. Anything that stops that raises `UpdateError`, and nothing has started.
    """
    notice = installation.notice()
    if notice is not None:
        print(f"tj: {notice}", file=sys.stderr)
    source = installation.source
    if not installation.origin.checked or source is None:
        return
    refusals = _Refusals(f"tj {arguments[0]}", environment)
    folder = folders.cache(environment) / "tjentic"
    try:
        folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    except OSError as error:
        raise refusals.error(
            f"can't create {folder}: {error}. Nothing started."
        ) from error
    quiet = _non_interactive(environment, folder)
    try:
        latest = head(source, quiet, folder)
    except SourceError as error:
        if error.revision_missing:
            raise refusals.error(
                f"{error}, which this build follows. Nothing started. "
                "Install tj again from a branch that exists."
            ) from error
        raise refusals.error(
            f"can't tell whether this build ({installation.short}) is current: "
            f"git ls-remote {source.url} failed: {error}. Nothing started, because "
            "an old build must not run. Check the network, then run "
            f"{refusals.command} again."
        ) from error
    if installation.is_current(latest):
        return
    old, new = installation.short, short_commit(latest)
    if os.name == "nt":
        raise refusals.error(
            f"this build ({old}) is behind {new}, and Windows can't replace tj while "
            "it runs. Nothing started. Close every tj and tj-listener, then run: "
            f"{_UPGRADE}"
        )
    if not installation.has_receipt:
        raise refusals.error(
            f"this build ({old}) is behind {new}, but uv tool didn't install it, so tj "
            "can't update it. Nothing started. Install it with: uv tool install "
            f"{source.requirement()}"
        )
    if shutil.which("uv", path=environment.get("PATH")) is None:
        raise refusals.error(
            f"can't update this build ({old}) to {new}: uv isn't on PATH. "
            "Nothing started."
        )
    print(
        f"tj: this build ({old}) is behind {source.revision} at {source.url} ({new}). "
        f"Updating before {refusals.command} starts; this usually takes about 30 "
        "seconds, up to 3 minutes for a first build.",
        file=sys.stderr,
    )
    lock = installation.venv / _LOCK
    with ExitStack() as stack:
        try:
            stack.enter_context(wait(lock, on_wait=_say_waiting))
        except OSError as error:
            raise refusals.error(
                f"can't take the update lock {lock}: {error}. Nothing started."
            ) from error
        installed = _reread(installation, refusals, "Nothing started.")
        if installed.commit == installation.commit:
            installed = _update(
                installation, latest, quiet, folder, state, now, refusals
            )
        print(
            f"tj: updated to {installed.short}. Starting {refusals.command}.",
            file=sys.stderr,
        )
        try:
            request_handover(state)
        except OSError as error:
            # The new build is installed, so a rerun would not ask again: go on.
            print(
                f"tj: warning: can't ask the PR listener to hand over: {error}. It "
                "keeps the old build until its waits end. To restart it now, stop it "
                "with pkill -f 'tj-liste[n]er.*serve'; the next tj starts a new one.",
                file=sys.stderr,
            )
    launcher = str(installed.launcher)
    sys.stderr.flush()
    try:
        replace(launcher, [launcher, *arguments])
    except OSError as error:
        raise refusals.error(
            f"the update finished, but tj can't start {launcher}: {error}. Nothing "
            f"started. Run {refusals.command} again."
        ) from error


def refusal(
    message: str, arguments: Sequence[str], environment: Mapping[str, str]
) -> UpdateError:
    """`message` as a refusal of `tj` run with `arguments`, ended for whoever ran it."""
    return _Refusals(f"tj {arguments[0]}", environment).error(message)


def _say_waiting() -> None:
    print(
        "tj: another tj is updating this install. Waiting for it to finish.",
        file=sys.stderr,
    )


def _reread(
    installation: Installation, refusals: _Refusals, consequence: str
) -> Installation:
    try:
        return installation.reread()
    except InstallationError as error:
        raise refusals.error(
            f"can't read how tj is installed: {error}. {consequence}"
        ) from error


def _update(
    installation: Installation,
    latest: str,
    environment: Mapping[str, str],
    folder: Path,
    state: Path,
    now: datetime,
    refusals: _Refusals,
) -> Installation:
    """Copy the database, run uv and return the install it produced."""
    old, new = installation.short, short_commit(latest)
    try:
        preserve(state, installation.commit, now)
    except TjenticError as error:
        raise refusals.error(
            f"can't copy the workflow database before updating: {error}. Nothing "
            "started, and the database is as this build left it."
        ) from error
    try:
        upgrade(installation, environment, folder)
    except BuildError as error:
        pin = ""
        if refusals.at_plain_shell and installation.source is not None:
            requirement = installation.source.requirement(installation.commit)
            pin = f", or keep this build with: uv tool install --force '{requirement}'"
        raise refusals.error(
            f"the update from {old} to {new} failed: {error}. {old} is still "
            f"installed, and nothing started. Run {refusals.command} again once the "
            f"cause is fixed{pin}."
        ) from error
    except KeyboardInterrupt:
        print(
            f"tj: the update from {old} to {new} was stopped. Nothing started; "
            f"{refusals.command} tries again.",
            file=sys.stderr,
        )
        raise
    updated = _reread(
        installation,
        refusals,
        "The update ran, but its result can't be checked. Nothing started.",
    )
    if updated.commit == installation.commit:
        raise refusals.error(
            f"uv finished, but tj is still at {old} instead of {new}. Nothing started."
        )
    return updated


def _non_interactive(environment: Mapping[str, str], cwd: Path) -> dict[str, str]:
    """The environment in which Git, and uv's Git, fail instead of asking to log in."""
    quiet = {**environment, "GIT_TERMINAL_PROMPT": "0"}
    if not (
        quiet.get("GIT_SSH_COMMAND")
        or quiet.get("GIT_SSH")
        or _ssh_command_configured(quiet, cwd)
    ):
        quiet["GIT_SSH_COMMAND"] = "ssh -o BatchMode=yes"
    return quiet


def _ssh_command_configured(environment: Mapping[str, str], cwd: Path) -> bool:
    try:
        result = subprocess.run(
            ["git", "config", "--get", "core.sshCommand"],
            cwd=cwd,
            env=dict(environment),
            capture_output=True,
            check=False,
        )
    except OSError:
        return False
    return result.returncode == 0
