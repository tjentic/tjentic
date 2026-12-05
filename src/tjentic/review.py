"""`tj review`: a pass-through to `tj-listener review`, which does the review."""

from __future__ import annotations

import argparse
import signal
import subprocess
import sys
from collections.abc import Callable, Mapping
from pathlib import Path
from types import FrameType

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.plugins.startup import Installation

# Signals that stop the launcher, which the listener gets instead.
FORWARDED = [
    getattr(signal, name)
    for name in ("SIGINT", "SIGTERM", "SIGHUP", "SIGBREAK")
    if hasattr(signal, name)
]
# On Windows the listener runs in its own console process group, so the console's Ctrl-C
# reaches only this launcher, which hands every stop on as a Ctrl-Break: the one event a
# process group can be sent and the listener can handle. Elsewhere it gets the signal
# itself.
if sys.platform == "win32":
    ISOLATED = subprocess.CREATE_NEW_PROCESS_GROUP
else:
    ISOLATED = 0

CODEX_REFUSED = (
    "tj review can't review with Codex yet: its read-only sandbox can read every file "
    "on this machine, your credentials included. Pass --host claude."
)

type Verified = Callable[[Host, Path, Mapping[str, str]], Mapping[str, Installation]]
type Handler = Callable[[int, FrameType | None], object] | int | signal.Handlers | None


def add_command(commands: argparse._SubParsersAction[argparse.ArgumentParser]) -> None:
    review = commands.add_parser(
        "review",
        help="review a pull request's head and set its review status",
        description=(
            "The first review reads the whole pull request, from its merge base to its "
            "head, in a new detached checkout. A later one reads only what changed "
            "since the last review, and the whole pull request again after a rebase, a "
            "retarget or a conflicted merge. It posts the findings as a comment, which "
            "tracks them by ID until they're fixed, waived or filed, and sets the "
            "head's review status. Run it from a clone of the pull request's "
            "repository."
        ),
    )
    review.add_argument(
        "pull_request", metavar="PR", help="a number, #N, OWNER/REPO#N or URL"
    )
    review.add_argument(
        "--host",
        type=Host,
        choices=list(Host),
        help="the client to review with (required outside a session)",
    )


def run(
    args: argparse.Namespace,
    directory: Path,
    environment: Mapping[str, str],
    *,
    state: Path,
    config: Path,
    listener: Path | None = None,
    verified: Verified = standards.verified,
) -> int:
    """Run `tj-listener review` and return its exit code: 0, 1 or 2 by the status
    set, and 2 when it was killed.

    Until core step 2h, when the Rust core reads its own plugin trees, this passes it
    each plugin the launcher checks for a session in `directory`. `state` holds TJ's
    item requests, through which the listener files findings outside the change, and
    `config` the approved Azure DevOps servers.
    """
    host = args.host or Host.current(environment)
    if host is None:
        raise TjenticError("Outside a host session, pass --host claude.")
    # Before the plugin check, which for Codex starts an app server for nothing.
    if host is Host.CODEX:
        raise TjenticError(CODEX_REFUSED)
    command = [
        str(listener or listener_path()),
        "--state",
        str(state),
        "review",
        args.pull_request,
        "--host",
        host.value,
        "--config",
        str(config),
    ]
    for identity, install in sorted(verified(host, directory, environment).items()):
        command += ["--plugin", f"{identity}={install.revision}={install.root}"]
    # The listener stops the reviewer on Ctrl-C and sets `error`, so it must outlive
    # it, and it gets a stop this launcher is sent.
    started: list[subprocess.Popen[bytes]] = []
    # A stop that comes as the listener starts, before it is recorded here.
    early: list[int] = []

    def forward(number: int, _frame: FrameType | None) -> None:
        if started:
            _stop(started[0], number)
        else:
            early.append(number)

    previous: dict[int, Handler] = {}
    try:
        for number in FORWARDED:
            previous[number] = signal.signal(number, forward)
        started.append(
            subprocess.Popen(
                command, cwd=directory, env=environment, creationflags=ISOLATED
            )
        )
        for number in early:
            _stop(started[0], number)
        # On Windows an untimed wait holds off the handler until the listener exits, so
        # the wait comes in slices that let a Ctrl-C through.
        while True:
            try:
                code = started[0].wait(timeout=0.1)
            except subprocess.TimeoutExpired:
                continue
            break
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)
    # A listener killed by a signal didn't finish the review.
    return code if code in (0, 1) else 2


def _stop(listener: subprocess.Popen[bytes], number: int) -> None:
    """Hand the stop `number` to `listener`. A terminal's Ctrl-C reaches both, and the
    listener's handler only sets a flag, so a second SIGINT stops nothing twice."""
    if sys.platform == "win32":
        try:
            listener.send_signal(signal.CTRL_BREAK_EVENT)
        except OSError:
            # No console to send it through: stop the listener outright.
            listener.terminate()
    else:
        listener.send_signal(number)
