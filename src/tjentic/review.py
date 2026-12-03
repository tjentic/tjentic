"""`tj review`: a pass-through to `tj-listener review`, which does the review."""

from __future__ import annotations

import argparse
import signal
import subprocess
from collections.abc import Callable, Mapping
from pathlib import Path

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.plugins.startup import Installation

# Signals that stop the launcher, which the listener gets instead.
FORWARDED = [
    getattr(signal, name) for name in ("SIGTERM", "SIGHUP") if hasattr(signal, name)
]

type Verified = Callable[[Host, Path, Mapping[str, str]], Mapping[str, Installation]]


def add_command(commands: argparse._SubParsersAction[argparse.ArgumentParser]) -> None:
    review = commands.add_parser(
        "review",
        help="review a pull request's head and set its review status",
        description=(
            "Review the whole pull request, from its merge base to its head, in a new "
            "detached checkout, post the findings as a comment and set the head's "
            "review status. Run it from a clone of the pull request's repository."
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
        name = identity.partition("@")[0]
        command += ["--plugin", f"{name}={install.revision}={install.root}"]
    # The listener stops the reviewer on Ctrl-C and sets `error`, so it must outlive
    # it, and it gets a stop this launcher is sent.
    started: list[subprocess.Popen[bytes]] = []
    # A stop that comes as the listener starts, before it is recorded here.
    early: list[int] = []

    def forward(number: int, _frame: object) -> None:
        if started:
            started[0].send_signal(number)
        else:
            early.append(number)

    previous = {signal.SIGINT: signal.signal(signal.SIGINT, signal.SIG_IGN)}
    try:
        for number in FORWARDED:
            previous[number] = signal.signal(number, forward)
        started.append(subprocess.Popen(command, cwd=directory, env=environment))
        for number in early:
            started[0].send_signal(number)
        code = started[0].wait()
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)
    # A listener killed by a signal didn't finish the review.
    return code if code in (0, 1) else 2
